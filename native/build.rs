fn main() {
    println!("cargo:rustc-check-cfg=cfg(native_ui)");
    println!("cargo:rustc-cfg=native_ui");
}
