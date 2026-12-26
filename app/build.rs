fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=../assets/icon.ico");
    println!("cargo:rerun-if-changed=../ui/index.html");
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app_res.o");
    let tool = if cfg!(windows) { "windres" } else { "x86_64-w64-mingw32-windres" };
    let ok = std::process::Command::new(tool).args(["app.rc", "-O", "coff", "-o"]).arg(&out).status().map(|s| s.success()).unwrap_or(false);
    assert!(ok, "windres failed");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
