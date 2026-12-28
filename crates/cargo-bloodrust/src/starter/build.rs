use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=kernels/hot_kernel.c");
    if env::var_os("CARGO_FEATURE_BLOOD_KERNELS").is_none() {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let object = out.join("hot_kernel.o");
    assert!(Command::new("cc")
        .args(["-O3", "-c", "kernels/hot_kernel.c", "-o"])
        .arg(&object)
        .status()
        .expect("install cc")
        .success());
    assert!(Command::new("ar")
        .arg("crs")
        .arg(out.join("libhot.a"))
        .arg(object)
        .status()
        .expect("install ar")
        .success());
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=hot");
}
