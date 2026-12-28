#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p .blood
work=$(mktemp -d "$PWD/.blood/m3.XXXXXX")
trap 'rm -rf "$work"' EXIT
blood build -o "$work/blood-llvm"
cd "$work"
# Rust 1.81 emits LLVM 18 IR, including intrinsic declarations llc-18 accepts.
cat > main.c <<'C'
#include <stdio.h>
#include <limits.h>
extern long kernel(long, unsigned char *, const unsigned char *);
int main(void) {
    unsigned char src[32], dst[32] = {0};
    long cases[] = {LONG_MIN, -31, -1, 0, 1, 3, 17, 100, LONG_MAX-17, LONG_MAX};
    for (int i=0; i<10; i++) {
        for (int j=0; j<32; j++) src[j]=i*7+j;
        printf("%ld ",kernel(cases[i],dst,src));
        for (int j=0; j<32; j++) printf("%02x",dst[j]);
        puts("");
    }
}
C
verify() {
    local name=$1 checks=$2
    cat > "$name.rs" <<RS
#[no_mangle]
pub extern "C" fn kernel(x:i64, _dst:&mut [u8;32], _src:&[u8;32]) -> i64 {
    $3
}
RS
    rustc +1.81.0 --crate-type lib -C opt-level=0 -C panic=abort -C overflow-checks="$checks" --emit=llvm-ir "$name.rs"
    ./blood-llvm "$name.ll" -o blood.o --stats
    llc-18 -O0 -filetype=obj "$name.ll" -o ref.o
    for target in ref blood; do
        clang-18 -no-pie main.c "$target.o" -o "$target"
        status=0
        "./$target" > "$target.out" || status=$?
        echo "$status" > "$target.status"
    done
    diff -u ref.status blood.status
    test "$(cat ref.status)" = 0
    diff -u ref.out blood.out
    echo "$name: stdout and exit match"
}
verify arithmetic off '(x*31+17)^x'
verify branch off 'if x < 0 { -x } else { x+7 }'
verify widths off '(x as i16) as i64'
verify copy off '*_dst = *_src; x'
verify fill off '*_dst = [42;32]; x'
verify checked on 'let (v,o)=x.overflowing_add(17); if o { 0 } else { v }'
echo "6/6 Rust kernels (100% parity)"
