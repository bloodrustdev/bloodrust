#!/usr/bin/env bash
# Run with the candidate cargo-bloodrust first on PATH and a shared CARGO_TARGET_DIR.
# Argument 1 is Carnage's examples directory at cf810145.
set -euo pipefail
src=$(realpath "${1:?pass the Carnage examples directory}")
scratch=$(mktemp -d "${CARGO_TARGET_DIR:?}/oracle.XXXXXXXX")
cd "$scratch"
export CARGO_TARGET_DIR="$scratch/target" CARGO_NET_OFFLINE=true
unset RUSTC_WRAPPER
mkdir -p suite/src
printf '[workspace]\nresolver="3"\nmembers=["sample-*","suite"]\n' > Cargo.toml
printf '[package]\nname="suite"\nversion="0.1.0"\nedition="2024"\n[dependencies]\n' > suite/Cargo.toml
for file in "$src"/blood/*.blood; do
    name=$(basename "$file" .blood)
    mod=${name//-/_}
    if [[ $name == examples ]]; then mod=effects_and_simd; fi
    dir=sample-$name
    mkdir -p "$dir/src"
    printf '[package]\nname="%s"\nversion="0.1.0"\nedition="2024"\n' "$dir" > "$dir/Cargo.toml"
    if [[ $name == derive-json ]]; then
        sed -n '/^\[dependencies\]/p; /^serde/p' "$src/Cargo.toml" >> "$dir/Cargo.toml"
    fi
    if [[ $name == orbit ]]; then
        cp "$src/src/derive_cli.rs" "$dir/src/"
        echo 'pub mod derive_cli;' > "$dir/src/lib.rs"
    fi
    cp "$src/src/$mod.rs" "$dir/src/"
    echo "pub mod $mod;" >> "$dir/src/lib.rs"
    echo "$dir={path=\"../$dir\"}" >> suite/Cargo.toml
    echo "pub use ${dir//-/_};" >> suite/src/lib.rs
done
cp suite/src/lib.rs base
run_check() {
    local output=$1 status=0
    shift
    "$@" check --workspace --quiet --message-format "$format" > "$output.out" 2> "$output.err" || status=$?
    [[ $status == "$expected" ]]
    # Retain entire JSON diagnostic lines, excluding artifact and build events.
    sed -n '/^{"reason":"compiler-message",/p' "$output.out" > "$output.messages"
}
for format in human json; do
    for body in '1' 'let unused = 1; 2' 'false' '2'; do
        expected=0
        if [[ $body == false ]]; then expected=101; fi
        cat base > suite/src/lib.rs
        echo "pub fn value() -> usize { $body }" >> suite/src/lib.rs
        run_check edited cargo bloodrust
        run_check reference cargo
        run_check warm cargo bloodrust
        for output in edited warm; do
            cmp reference.err "$output.err"
            cmp reference.messages "$output.messages"
        done
        if [[ $body == false && $format == json ]]; then test -s reference.messages; fi
        echo "$format [$body] matched on edit and replay"
    done
done
