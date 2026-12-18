//! Build script for the Tauri v2 desktop shell.

fn main() {
    for path in [
        "ui/index.html",
        "ui/styles.css",
        "ui/app.js",
        "ui/vendor/gsap.min.js",
        "tauri.conf.json",
        "icons/icon.ico",
        "icons/32x32.png",
        "icons/128x128.png",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    tauri_build::build();
}
