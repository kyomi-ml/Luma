fn main() {
    // Windows resources live outside this crate and must invalidate cached RC output.
    for name in ["icon.ico", "icon.png", "tray.png"] {
        println!("cargo:rerun-if-changed=../public/{name}");
    }
    tauri_build::build()
}
