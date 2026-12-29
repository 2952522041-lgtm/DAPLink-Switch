// The Git checkout has no binaries. A distribution archive may also include
// a matching x64 Windows release binary for one-step installation in WSL.
fn main() {
    println!("cargo:rustc-check-cfg=cfg(bundled_windows)");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && std::env::var_os("CARGO_FEATURE_WSL_BRIDGE").is_some()
    {
        println!("cargo:rerun-if-changed=bridge/dap.exe");
        if std::path::Path::new("bridge/dap.exe").is_file() {
            println!("cargo:rustc-cfg=bundled_windows");
        }
    }
}
