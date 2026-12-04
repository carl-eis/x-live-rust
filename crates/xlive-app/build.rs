//! Compiles the Slint UI (`ui/app.slint`). With the MSVC toolchain it also embeds the application
//! manifest (per-monitor DPI, long paths, `asInvoker`), the app icon (`res/app.ico`, made from
//! `res/app.svg`) and the version information shown in Explorer's Properties dialog.

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("the Slint UI should compile");

    println!("cargo:rerun-if-changed=res/app.manifest");
    println!("cargo:rerun-if-changed=res/app.ico");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}/res/app.manifest");

        let mut res = winresource::WindowsResource::new();
        res.set_icon("res/app.ico");
        res.set("FileDescription", "X-Live Rust");
        res.set("ProductName", "X-Live Rust");
        res.set("OriginalFilename", "xlive-rust.exe");
        res.set("InternalName", "xlive-rust");
        res.set(
            "LegalCopyright",
            "GPL-3.0-or-later, X-Live Rust contributors",
        );
        res.compile().expect("could not embed version information");
    }
}
