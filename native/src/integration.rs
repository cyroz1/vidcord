//! Per-user registration is explicit. Never change the default player.
#[cfg(windows)]
pub fn register() -> std::io::Result<()> {
    use std::{io, os::windows::process::CommandExt, process::Command};
    let exe = std::env::current_exe()?;
    let root = std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
    let registry = std::path::PathBuf::from(root).join("System32/reg.exe");
    let add = |key: &str, name: Option<&str>, value: &str| -> io::Result<()> {
        let mut cmd = Command::new(&registry);
        cmd.creation_flags(0x08000000)
            .arg("ADD")
            .arg(format!(r"HKCU\Software\Classes\{key}"));
        if let Some(name) = name {
            cmd.args(["/v", name]);
        } else {
            cmd.arg("/ve");
        }
        let out = cmd.args(["/t", "REG_SZ", "/d", value, "/f"]).output()?;
        if !out.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&out.stderr)));
        }
        Ok(())
    };
    let cmd = format!(r#""{}" "%1""#, exe.display());
    add(r"vidcord.Native.Video", None, "vidcord native")?;
    add(r"vidcord.Native.Video\shell\open\command", None, &cmd)?;
    for ext in crate::media::VIDEO {
        add(
            &format!(r".{ext}\OpenWithProgids"),
            Some("vidcord.Native.Video"),
            "",
        )?;
    }
    add(
        r"Directory\shell\vidcord.Native",
        None,
        "Open with vidcord native",
    )?;
    add(r"Directory\shell\vidcord.Native\command", None, &cmd)?;
    // Refresh Explorer's Open With cache without changing default associations.
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    // SAFETY: association changes take no item pointers.
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn register() -> std::io::Result<()> {
    use std::io::{self, Write};
    let folder = dirs::data_local_dir()
        .ok_or(io::ErrorKind::NotFound)?
        .join("applications");
    std::fs::create_dir_all(&folder)?;
    let path = folder.join("com.cyroz1.vidcord-native.desktop");
    let exe = std::env::var_os("APPIMAGE")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file())
        .map_or_else(std::env::current_exe, Ok)?;
    let exe = exe
        .to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or(io::ErrorKind::InvalidInput)?;
    let escaped = exe
        .replace('%', "%%")
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace(char::from(96), "\\\x60")
        .replace('\\', "\\\\");
    let mut file = tempfile::NamedTempFile::new_in(&folder)?;
    writeln!(file,"[Desktop Entry]\nType=Application\nName=vidcord native\nExec=\"{escaped}\" %F\nIcon=video-x-generic\nTerminal=false\nCategories=AudioVideo;Video;\nMimeType=inode/directory;video/mp4;video/x-msvideo;video/quicktime;video/x-matroska;video/x-flv;video/x-ms-wmv;video/webm;\nX-Vidcord-Native=true")?;
    if std::fs::read_to_string(&path).is_ok_and(|s| s.contains("X-Vidcord-Native=true")) {
        file.persist(path)?;
    } else {
        file.persist_noclobber(path)?;
    }
    let _ = std::process::Command::new("update-desktop-database")
        .arg(folder)
        .output();
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn serve_clipboard() -> Result<(), arboard::Error> {
    use arboard::SetExtLinux;
    let paths = std::env::args_os()
        .skip(2)
        .map(std::path::PathBuf::from)
        .collect::<Vec<_>>();
    if !paths.is_empty() && paths.iter().all(|p| p.is_absolute() && p.is_file()) {
        arboard::Clipboard::new()?.set().wait().file_list(&paths)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn copy_files(paths: &[std::path::PathBuf]) -> std::io::Result<()> {
    use std::process::{Command, Stdio};
    let mut owner = Command::new(std::env::current_exe()?)
        .arg("--clipboard-owner")
        .args(paths)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = owner.wait();
    });
    Ok(())
}
