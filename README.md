# vidcord

**A free, open-source video compressor for Discord.** Trim a recording, choose an upload limit and paste the result into chat. Your video stays on your device. No account required.

[**Download for Windows, macOS or Linux**](https://vidcord.app/) · [**Open the browser editor**](https://vidcord.app/#web-editor) · [What’s new in 8.0](CHANGELOG.md#v80)

<picture>
  <source media="(prefers-color-scheme: light)" srcset="site/marketing-assets/window-light-574.webp">
  <img src="site/marketing-assets/window.png" width="574" alt="vidcord’s Compress tab with a 20 MB target, video preview and trim handles">
</picture>

## Open With → vidcord

Right-click a video in **Windows File Explorer**, **macOS Finder** or your **Linux file manager** and choose **Open With → vidcord**. The clip opens in the editor, even if vidcord is already running. Your default video player stays the same.

To import a folder and its subfolders, choose **Import folder in vidcord** on Windows or **Open With → vidcord** on macOS and Linux. Two or more videos open in **Batch** mode. [Enable Open With for AppImage](docs/LINUX_INSTALL.md#open-videos-and-folders-from-a-linux-file-manager).

<details>
<summary>See the menus on Windows, macOS and Linux</summary>

| Windows File Explorer | macOS Finder | Linux Dolphin |
| :---: | :---: | :---: |
| ![Open with in File Explorer](site/marketing-assets/context.png) | ![Open With in Finder](site/marketing-assets/finder.png) | ![Open With in Dolphin](site/marketing-assets/linux-open-with.png) |

</details>

## Your first clip

1. Drop a video into the editor. On desktop, you can also paste with **Ctrl+V** or **⌘V**, or choose **Latest Recording**.
2. Click the timeline and press **Space** to preview. Press **I** where the clip should start and **O** where it should end.
3. Pick a target and click **Compress**. Desktop saves a new file in Downloads and copies it to the clipboard by default. Paste it into Discord. The browser downloads the result.

## Choose an export mode

| Mode | What you can do |
| --- | --- |
| **Compress** | Target **20, 50, 100 or 500 MB** or **1 GB**. Keep the source frame rate or cap it at 24, 30 or 60 fps. vidcord measures the result and retries if needed. |
| **Advanced** | Set a custom size, resolution and frame rate. Leave size blank to use the source bitrate. Pick an encoder on desktop. |
| **Lossless Trim** | Copy the original video without re-encoding. Cuts snap outward to keyframes. Keep or remove audio. |
| **GIF** | Make an animated GIF or WebP at 15, 30 or 50 fps with a 5, 10 or 20 MB target. |
| **Batch** | Open multiple videos, reorder the queue and retry failed items. Desktop can trim every clip by the same offsets and encode two at once. |

**Picture and sound.** Zoom and pan the timeline, snap cuts into place, loop a selection, step through frames or undo a trim. Crop to landscape, square or portrait and save a full-resolution PNG. Choose audio tracks, keep them separate or mix them, normalize peaks, or mute the export.

## Desktop or browser?

**Desktop** runs offline. Version 8.0 brings a native Rust interface, cached previews for faster scrubbing, and HDR tone mapping with [compatible FFmpeg builds](docs/FFMPEG_SETUP.md).

- **Import** MP4, MOV, MKV, AVI, WebM, FLV or WMV files, or drop in a whole folder.
- **Encode** H.264 or HEVC on the CPU or use NVIDIA NVENC, AMD AMF, Intel Quick Sync, VAAPI or VideoToolbox.
- **Reuse** settings and destinations with named presets. Track progress and ETA, cancel a job or get a desktop notification. Choose whether to copy or reveal the result and whether to close after export.

**Browser** runs FFmpeg locally through WebAssembly on phones, tablets and computers. Encode H.264 without installing anything. Batch accepts up to 12 full clips, 512 MB each. Use desktop for larger files or AV1 re-encoding.

## Install vidcord 8.0

Desktop needs FFmpeg and FFprobe. The [setup guide](docs/FFMPEG_SETUP.md) covers first launch and manual installation.

| Platform | Download |
| --- | --- |
| Windows 10 or 11 | [x64 installer](https://github.com/cyroz1/vidcord/releases/download/v8.0/vidcord_8.0.0_x64-setup.exe) · [ARM64 installer](https://github.com/cyroz1/vidcord/releases/download/v8.0/vidcord_8.0.0_arm64-setup.exe) |
| macOS 11 or later | [Universal DMG for Intel and Apple silicon](https://github.com/cyroz1/vidcord/releases/download/v8.0/vidcord_8.0.0_universal.dmg) |
| Linux x86_64 or ARM64 | [APT, DNF, pacman and AppImage](docs/LINUX_INSTALL.md) |

[Editor guide and shortcuts](docs/EDITOR.md) · [Upgrade from 7.9](docs/UPGRADING.md) · [Benchmarks](native/BENCHMARKS.md) · [Troubleshooting](docs/EDITOR.md#troubleshooting)

[Report a bug](https://vidcord.app/#feedback) · [Contribute](CONTRIBUTING.md) · [Security and privacy](SECURITY.md) · [Sponsor vidcord](https://github.com/sponsors/cyroz1) · [MIT license](LICENSE) · [Third-party notices](docs/THIRD_PARTY_NOTICES.md)
