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
    add(r"vidcord.Native.Video", None, "vidcord")?;
    add(r"vidcord.Native.Video\shell\open\command", None, &cmd)?;
    for ext in crate::media::VIDEO {
        add(
            &format!(r".{ext}\OpenWithProgids"),
            Some("vidcord.Native.Video"),
            "",
        )?;
    }
    add(r"Directory\shell\vidcord", None, "Import folder in vidcord")?;
    add(r"Directory\shell\vidcord\command", None, &cmd)?;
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
    let path = folder.join("com.cyroz1.vidcord.desktop");
    let exe = std::env::var_os("APPIMAGE")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file())
        .map_or_else(std::env::current_exe, Ok)?;
    let exe = exe
        .to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .ok_or(io::ErrorKind::InvalidInput)?;
    // Reuse a 7.9 AppImage registration instead of adding a second menu item.
    if refresh_launcher(&folder, exe)? {
        return Ok(());
    }
    // System packages already install the launcher and file associations.
    if exe == "/usr/bin/vidcord"
        && std::path::Path::new("/usr/share/applications/vidcord.desktop").is_file()
    {
        return Ok(());
    }
    let escaped = escape_path(exe);
    let mut file = tempfile::NamedTempFile::new_in(&folder)?;
    writeln!(file,"[Desktop Entry]\nType=Application\nName=vidcord\nExec=\"{escaped}\" %F\nIcon=video-x-generic\nTerminal=false\nCategories=AudioVideo;Video;\nMimeType=inode/directory;video/mp4;video/x-msvideo;video/quicktime;video/x-matroska;video/x-flv;video/x-ms-wmv;video/webm;\nX-Vidcord-Native=true")?;
    file.persist_noclobber(path)?;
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
        // The editor may already have exited when clipboard ownership fails.
        arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.set().wait().file_list(&paths))
            .inspect_err(|_| crate::desktop::reveal(&paths))?;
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

#[cfg(target_os = "linux")]
fn escape_path(exe: &str) -> String {
    exe.replace('%', "%%")
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace(char::from(96), "\\\x60")
        .replace('\\', "\\\\")
}

#[cfg(target_os = "linux")]
pub fn refresh_appimage() {
    let Some(exe) = std::env::var_os("APPIMAGE").map(std::path::PathBuf::from) else {
        return;
    };
    if exe.is_absolute() && exe.is_file() {
        std::thread::spawn(move || {
            if let (Some(dir), Some(exe)) = (dirs::data_local_dir(), exe.to_str()) {
                let _ = refresh_launcher(&dir.join("applications"), exe);
            }
        });
    }
}

// Keep the desktop ID selected by the file manager. Do not create an
// association at startup or touch desktop entries managed by another app.
#[cfg(target_os = "linux")]
fn refresh_launcher(folder: &std::path::Path, exe: &str) -> std::io::Result<bool> {
    use std::io::Write;
    if exe.chars().any(char::is_control) {
        return Ok(false);
    }
    let mut owned = false;
    for (name, marker) in [
        (
            "com.cyroz1.vidcord.desktop",
            "X-Vidcord-AppImage-Integration=true",
        ),
        ("com.cyroz1.vidcord-native.desktop", "X-Vidcord-Native=true"),
    ] {
        let path = folder.join(name);
        if !path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 65536)
        {
            continue;
        }
        let text = std::fs::read_to_string(&path)?;
        if !text
            .lines()
            .any(|s| s == marker || s == "X-Vidcord-Native=true")
        {
            continue;
        }
        let Some(old) = text.lines().find(|s| s.starts_with("Exec=")) else {
            continue;
        };
        if owned {
            // Both the 7.9 registration and a prototype shortcut exist.
            std::fs::remove_file(path)?;
            continue;
        }
        owned = true;
        let command = format!("Exec=\"{}\" %F", escape_path(exe));
        if old != command || !text.lines().any(|s| s == "Name=vidcord") {
            let mut file = tempfile::NamedTempFile::new_in(folder)?;
            for line in text.lines() {
                writeln!(
                    file,
                    "{}",
                    if line == old {
                        &command
                    } else if line.starts_with("Name=") {
                        "Name=vidcord"
                    } else {
                        line
                    }
                )?;
            }
            file.persist(path)?;
        }
    }
    Ok(owned)
}

#[cfg(target_os = "linux")]
#[test]
fn appimage_upgrade_preserves_desktop_id_and_unowned_entries() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("com.cyroz1.vidcord.desktop");
    let exe = "/tmp/new clip 100%.AppImage";
    refresh_launcher(root.path(), exe).unwrap();
    assert_eq!(root.path().read_dir().unwrap().count(), 0);
    for marker in [
        "# X-Vidcord-AppImage-Integration=true",
        "X-Vidcord-AppImage-Integration=true",
    ] {
        let content = format!("[Desktop Entry]\nExec=old %U\n{marker}\n");
        std::fs::write(&path, &content).unwrap();
        assert_eq!(
            refresh_launcher(root.path(), exe).unwrap(),
            !marker.starts_with('#')
        );
        let result = std::fs::read_to_string(&path).unwrap();
        if marker.starts_with('#') {
            assert_eq!(result, content)
        } else {
            assert!(result.contains("new clip 100%%.AppImage\" %F"))
        }
    }
    let duplicate = root.path().join("com.cyroz1.vidcord-native.desktop");
    std::fs::write(
        &duplicate,
        "[Desktop Entry]\nName=Vidcord Rust\nExec=old\nX-Vidcord-Native=true\n",
    )
    .unwrap();
    assert!(refresh_launcher(root.path(), exe).unwrap());
    assert!(path.exists());
    assert!(!duplicate.exists());
}
