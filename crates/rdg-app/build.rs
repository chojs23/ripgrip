//! Gives the Windows program its icon and the details that the Explorer and the Task
//! Manager show. The other systems keep these next to the program, see `packaging/`.

fn main() {
    const ICON: &str = "../../packaging/windows/icon.ico";
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=build.rs");
    // `cfg!(windows)` would be about the computer that builds the app.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .set("ProductName", "ripdatagrip")
            .set("FileDescription", "ripdatagrip")
            .set("OriginalFilename", "ripdatagrip.exe")
            .compile()
            .expect("the resource compiler works");
    }
}
