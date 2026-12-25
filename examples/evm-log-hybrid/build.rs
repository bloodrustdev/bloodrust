fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_BLOOD_KERNELS").is_none() {
        return;
    }
    if let Err(err) = bloodrust::blood_ffi::build::StaticKernel::new("kernels", "evm_log").compile() {
        panic!("{err}");
    }
}
