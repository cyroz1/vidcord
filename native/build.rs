fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=../src-tauri/icons/icon.ico");
        tauri_winres::WindowsResource::new()
            .set_icon("../src-tauri/icons/icon.ico")
            .set("ProductName", "vidcord")
            .set("FileDescription", "vidcord video compressor")
            .set("OriginalFilename", "vidcord.exe")
            .compile()
            .expect("embed vidcord Windows resources");
    }
    println!("cargo:rustc-check-cfg=cfg(native_ui)");
    println!("cargo:rustc-cfg=native_ui");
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
