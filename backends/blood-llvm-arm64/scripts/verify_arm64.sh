#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
blood build -o "$work/encode"
cd "$work"
./encode
llvm-mc-18 -triple=aarch64 -show-encoding "$root/scripts/oracle.s" > encoding
# LLVM prints little-endian bytes in -show-encoding and words in -d.
sed -nE 's/.*encoding: \[0x(..),0x(..),0x(..),0x(..)\].*/\4\3\2\1/p' encoding > expected
count=$(wc -l < expected)
test "$count" -gt 0
test "$count" -eq "$(wc -l < "$root/scripts/oracle.s")"
readelf -aW arm.elf.o > elf.info 2>diagnostics
if [[ -s diagnostics ]]; then cat diagnostics >&2; exit 1; fi
grep -Eq 'Type: +REL ' elf.info
grep -Eq 'Machine: +AArch64' elf.info
grep -Eq 'FUNC +GLOBAL +DEFAULT +1 entry$' elf.info
llvm-objdump-18 --macho --private-headers arm.macho.o > macho.info
grep -Eq 'MH_MAGIC_64 +ARM64 +ALL .*OBJECT' macho.info
for format in elf macho; do
    file=arm.$format.o
    llvm-objdump-18 -d --triple=aarch64 "$file" > disassembly
    awk '/^[ ]*[0-9a-f]+:/ {print $2}' disassembly > actual
    diff -u expected actual
    echo "$format: $count/$count instruction words match llvm-mc (100%)"
    llvm-objdump-18 -r "$file" | awk '/R_AARCH64_|ARM64_RELOC_/ {print $1, $2, $3}' > actual
    # The reference frame is followed by six fixup test words.
    page=$((4 * (count - 11)))
    if [[ $format == elf ]]; then
        printf '%016x R_AARCH64_ADR_PREL_PG_HI21 data\n' "$page"
        printf '%016x R_AARCH64_ADD_ABS_LO12_NC data\n' "$((page+4))"
        printf '%016x R_AARCH64_CALL26 callee\n' "$((page+8))"
    else
        printf '%016x ARM64_RELOC_BRANCH26 _callee\n' "$((page+8))"
        printf '%016x ARM64_RELOC_PAGEOFF12 _data\n' "$((page+4))"
        printf '%016x ARM64_RELOC_PAGE21 _data\n' "$page"
    fi > relocations
    diff -u relocations actual
    llvm-objdump-18 -t "$file" > symbols
    grep -Eq 'F .*text.* _?entry$' symbols
    echo "$format: header, entry symbol and 3/3 relocations verified"
done
