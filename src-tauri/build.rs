fn main() {
    println!("cargo:rustc-check-cfg=cfg(native_ui)");
    tauri_build::build()
}
