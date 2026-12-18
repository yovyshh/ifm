//! Build script for the Tauri v2 desktop shell.

fn main() {
    for path in [
        "ui/index.html",
        "ui/styles.css",
        "ui/app.js",
        "ui/vendor/gsap.min.js",
        "tauri.conf.json",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    tauri_build::build();
}
