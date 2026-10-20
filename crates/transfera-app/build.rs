//! Embeds the application icon and version information into the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=../../packaging/icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../packaging/icons/icon.ico")
            .set("ProductName", "Transfera")
            .set("FileDescription", "Transfera file transfer client");
        if let Err(e) = res.compile() {
            // A missing resource compiler must not break the build; the window icon is still
            // set at runtime.
            println!("cargo:warning=could not embed the Windows icon: {e}");
        }
    }
}
