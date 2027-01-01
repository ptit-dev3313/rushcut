//! Gives the .exe its icon in Explorer and the taskbar.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "RushCut")
            .set("FileDescription", "RushCut")
            .compile()
            .expect("the Windows SDK resource compiler is needed to embed the icon");
    }
}
