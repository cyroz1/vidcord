fn main() {
    println!("cargo:rerun-if-changed=../public/icon.png");
    let icon = image::open("../public/icon.png")
        .expect("read app icon")
        .thumbnail(64, 64)
        .into_rgba8();
    assert_eq!(icon.dimensions(), (64, 64));
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("icon.rgba"), icon.as_raw()).expect("write window icon");
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=icons/icon.ico");
        tauri_winres::WindowsResource::new()
            .set_icon("icons/icon.ico")
            .set("ProductName", "vidcord")
            .set("FileDescription", "vidcord video compressor")
            .set("OriginalFilename", "vidcord.exe")
            .compile()
            .expect("embed vidcord Windows resources");
    }
    // Reuse the public anti-spam header from the web and desktop clients.
    println!("cargo:rerun-if-changed=../src/feedback.ts");
    let header = include_str!("../src/feedback.ts")
        .lines()
        .find_map(|line| line.strip_prefix("const FEEDBACK_TOKEN = \""))
        .and_then(|s| s.split('"').next())
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .expect("feedback client header");
    println!("cargo:rustc-env=VIDCORD_FEEDBACK_HEADER={header}");
}
