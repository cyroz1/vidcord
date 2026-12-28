# FFmpeg Setup for the Native Desktop App

This guide is for the native desktop app. The browser editor at
[vidcord.app](https://vidcord.app/) does not require a system FFmpeg install: the
editor renders first and warms its fixed FFmpeg WebAssembly encoder after
video metadata is ready. Export work and Lossless Trim keyframe discovery also
load the encoder when needed. Selected files stay in the browser, and finished exports download
through the browser. It is the quick no-install fallback for a phone, tablet, or
desktop browser when you need an export in a pinch. Browser inputs must be
readable by the browser and are limited to 512 MB per file; performance depends
on the browser, device, available memory, and source format. The browser encoder
is fixed to `libx264`, Browser Batch uses one full-duration Compress profile for
up to 12 files, and the browser controls the download location. See the
[README browser capability matrix](../README.md#browser-and-desktop-capability-matrix)
for the complete browser/desktop boundary.

If you are [upgrading from 7.9](UPGRADING.md), keep your working FFmpeg installation.
The native editor uses FFmpeg and FFprobe for media information, preview and export.
Click the version in the footer, choose **FFmpeg setup** and select **Check again**.
Install both tools on PATH or choose a trusted installation folder on Windows.
On Linux, the DEB, RPM and Arch packages declare FFmpeg as a dependency.
The portable AppImage uses the host tools.

If FFmpeg is missing, the desktop app can help install it without bundling
FFmpeg binaries:

- Windows: the installer and first launch can run `winget install Gyan.FFmpeg`
- macOS: runs `brew install ffmpeg-full`
- Linux: can run distro install commands with privilege confirmation

---

## Windows

### Package-manager setup

The vidcord installer and first-launch setup offer to install FFmpeg with
`winget` if `ffmpeg` and `ffprobe` are not already on PATH. If you skipped that
step or the automatic install failed, open **PowerShell** or **Command Prompt**
and run:

```powershell
winget install Gyan.FFmpeg
```

When the command finishes, return to vidcord and use **Check again**. vidcord also
checks WinGet's FFmpeg installation directory directly, so a Windows restart
should not be necessary. Manual installs outside WinGet are handled as
described under ARM64 below: vidcord does not search drive-root folders on
its own, so point it at the folder with **Choose trusted FFmpeg folder…** or add the folder
to PATH.

> `winget` is built into Windows 10 (1809+) and Windows 11. If it's not available, [download winget here](https://aka.ms/getwinget).

### ARM64 (Surface Pro X, Snapdragon PCs)

vidcord tries `winget` first. If that package is unavailable for your ARM64 PC,
download the community build manually:

1. Go to [github.com/tordona/ffmpeg-win-arm64/releases](https://github.com/tordona/ffmpeg-win-arm64/releases) and download the latest `ffmpeg-*-essentials-static-win-arm64.7z`
2. Extract the archive (use [7-Zip](https://www.7-zip.org/) if needed)
3. Copy `ffmpeg.exe` and `ffprobe.exe` to a permanent folder, e.g. `C:\ffmpeg\`
4. Add that folder to your PATH:
   - Open **Start** → search **"Edit the system environment variables"**
   - Click **Environment Variables** → under _System variables_, select **Path** → **Edit**
   - Click **New** and enter `C:\ffmpeg`
   - Click **OK** on all dialogs, then restart your PC

If you completed step 4, returning to vidcord and choosing **Check again** is
all you need. To skip the PATH edit and the restart, instead tell vidcord
where the binaries live: open **FFmpeg setup**, then choose
**Choose trusted FFmpeg folder…** and select the folder (for example `C:\ffmpeg`, or the
extracted folder that contains the `bin` folder). vidcord remembers the
folder and checks it directly on **Check again** and on later launches. vidcord
deliberately does not search `C:\ffmpeg` or other drive-root folders by
itself: those locations can be written by any local account, and checking
them means running whatever binaries are found there.

---

## macOS

Install [Homebrew](https://brew.sh) if you don't have it, then run:

```sh
brew install ffmpeg-full
```

Animated WebP requires `libwebp_anim`. On macOS, vidcord checks the standard
Homebrew `ffmpeg-full` locations before PATH. If you already have the standard
formula, you can keep it installed. Restart vidcord after installing the full build.

---

## Linux

**Ubuntu / Debian:**

```sh
sudo apt install ffmpeg
```

**Fedora:** (the app's Fedora setup uses RPM Fusion for the full FFmpeg package)

```sh
sudo dnf install -y https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm
sudo dnf install -y ffmpeg
```

**Arch / Manjaro:**

```sh
sudo pacman -Syu --needed ffmpeg
```

Arch Linux does not support partial upgrades. vidcord's guided setup syncs the
system repositories and installs FFmpeg in the same pacman operation; this can
upgrade other packages already on the system. The app explains this before it
asks for elevated privileges.

When Linux setup is started from vidcord, it asks before running the package
manager. It tries passwordless `sudo`, then a graphical `pkexec` prompt, then
an interactive terminal for a password. If those options are unavailable or
installation fails, use the command for your distribution above.

---

## Verify the installation

Open a new terminal after installation and confirm that both required tools are
available:

```sh
ffmpeg -version
ffprobe -version
```

The desktop app requires both commands. If either one is missing, restart your
shell or computer after the package manager updates `PATH`, then try again. On
Windows, vidcord can also detect a standard `Gyan.FFmpeg` WinGet installation
before that PATH update reaches other running programs. Once both commands
work, launch the desktop app normally and it will detect FFmpeg automatically.

If you only want the browser editor, return to
[vidcord.app](https://vidcord.app/); do not install system FFmpeg just for the
web workflow.
