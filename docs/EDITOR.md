# Editing a clip in vidcord

[Desktop downloads](https://vidcord.app/) · [Browser editor](https://vidcord.app/#web-editor) · [Shortcuts](#keyboard-shortcuts) · [Troubleshooting](#troubleshooting)

## Open a recording

On desktop, drop files or folders into the window, choose **Browse File** or **Add Folder**, or use **Open With**. Use **Add Folder** to select multiple folders at once. Overlapping selections import each file once. Passing file paths on the command line also works while the app is open. **Latest Recording** searches your system video folder and its subfolders. Scans report skipped items and stop at 100,000 entries.

Paste a copied file with **Ctrl+V** or **⌘V**. If the clipboard holds raw video data, desktop accepts up to 512 MiB and uses Downloads for the **Clip folder** destination.

## Choose the cut

Drag either handle to trim. Zoom up to 100×, pan with the wheel, set a snap interval or type a timestamp. Loop the selection to check both ends. The desktop preview caches frames for eligible HD recordings, steps through variable-rate video by timestamp and can tone-map HDR with compatible FFmpeg filters.

- **For a precise cut**, use Compress or Advanced. Re-encoding lets you start between keyframes.
- **For the original quality**, use Lossless Trim. The selection expands to surrounding keyframes, so check the preview for extra footage. Desktop prefers MP4 and can keep the source container when needed. You can remove audio without re-encoding the video.
- **For a still**, right-click the preview and copy or save a PNG. Snapshots use the source frame and selected crop. Desktop supports PNGs up to 128 MiB.

## Fit an upload limit

| Compress target | Resolution cap |
| --- | --- |
| 20 MB | 480p |
| 50 MB | 720p |
| 100 MB | 1080p |
| 500 MB or 1 GB | Source resolution |

Choose the limit your destination allows. A shorter selection leaves more bits for each second. If the clip already fits, desktop may offer Lossless Trim. For a custom limit, use Advanced. On desktop, click **Encoder** to browse available encoders or type to filter by FFmpeg name. Press Tab to accept the inline completion, or press → with the cursor at the end. To choose another suggestion, click it or use ↑ and ↓ followed by Enter. Matches marked **(FFmpeg)** come from your FFmpeg build and may not work with every export. You can also type a custom name or open **Encoders** for details. See [GPU export](../native/README.md#gpu-export) for supported hardware and CPU fallback.

Compress, Advanced and GIF support 16:9, 1:1, 9:16, 4:3, 3:4, 4:5 and 5:4 crops. The editor hides the ratio you already have. For a detailed animation, try 15 fps first. At the same size limit, higher frame rates leave less room for each frame.

## Manage sound

Preview audio is independent of export audio. Desktop starts with **Automatic**. It keeps the first audio track unless the largest track scores at least 20% higher. The score is bitrate in kbps times track duration in seconds, or channel count times 1,000 when either value is unavailable.

In Advanced, open the audio mixer to see the active selection. Use **Select all tracks** to keep game sound and microphone audio together, **Deselect all tracks** for silent output, or **Automatic** to reset the selection. Keep them separate for later editing or mix them into one track for sharing. Preview plays the first selected track when supported. Peak normalization adjusts each track before mixing. Mixing averages the tracks to reduce clipping. Remove audio to leave more space for video. GIF and WebP are silent.

## Save and repeat

Desktop adds `-vidcord` to the filename and numbers collisions. Save to Downloads, the source folder, a custom folder or **Ask when done**. Copy the finished file, reveal it in your file manager or leave it in place. Closing after a successful export is a separate setting. Save a named preset in the footer to reuse the export settings, destination and completion preferences. Autosave keeps subsequent adjustments separate.

Open multiple files for Batch. Reorder or remove queued items, apply a shared Compress profile and follow progress and ETA. The desktop queue shows live counts for completed, failed and cancelled jobs. On desktop, shared trim offsets remove time from each end. Two jobs can run together, with a fallback to one if the encoder runs out of resources. **Ask when done** lets you pick one folder for all successes. Cancel to stop outstanding work, then retry unsuccessful items individually or together. Completed files stay put.

Desktop shows up to five recent notifications. Click × to dismiss one before it expires.

## Desktop and browser comparison

| | Desktop | Browser |
| --- | --- | --- |
| Input | MP4, MOV, MKV, AVI, WebM, FLV and WMV with system FFmpeg | Depends on playback and WebAssembly decoder support. Check **Input codec compatibility**. |
| Encoding | CPU or GPU, H.264 and HEVC | Local x264, multithreaded when supported |
| Batch | Folder scans, shared trim offsets, parallel exports | Up to 12 full clips, 512 MB per file |
| Audio | Select tracks with FFprobe metadata | Track choices depend on browser APIs or a supported MP4 index |
| Output | Native save dialogs, clipboard, notifications and taskbar or Dock progress | Downloads. Small Advanced, Lossless Trim and animation exports also try clipboard copy where supported. |
| Preferences | Autosave and named presets | Current settings in browser storage |

## Keyboard shortcuts

| Key                        | Action                                   |
| -------------------------- | ---------------------------------------- |
| `Space`                    | Play / pause preview at the playhead    |
| `,` / `.` or `←` / `→`     | Step to the previous / next video frame  |
| `L`                        | Play from the current position           |
| `Shift` + `←` / `→`        | Nudge the active trim handle by 20 ms |
| `J` / `K`                  | Jump playhead to trim start / end        |
| `[` / `]`                  | Extend the start / end by 100 ms   |
| `I` / `O`                  | Set trim in / out to current playhead    |
| `R` / `U`                  | Reset trim to full clip                  |
| `Cmd/Ctrl` + `Z`           | Undo trim                                |
| `Cmd/Ctrl` + `Shift` + `Z` | Redo trim                                |
| `Cmd/Ctrl` + `Shift` + `S` | Save a PNG snapshot of the current frame |

In the browser editor, press `?` to open trim options and select Keyboard shortcuts.
Play preview audio controls monitoring independently of the exported audio.
Editing shortcuts apply while the timeline has focus.

## Screenshots

| Compress | Advanced |
| :---: | :---: |
| <picture><source media="(prefers-color-scheme: light)" srcset="../site/marketing-assets/window-light-574.webp"><img src="../site/marketing-assets/window.png" alt="vidcord 8.0 Compress with a 20 MB target, video preview and trim handles"></picture> | <picture><source media="(prefers-color-scheme: light)" srcset="../site/marketing-assets/advancedmode-light-574.webp"><img src="../site/marketing-assets/advancedmode.png" alt="vidcord 8.0 Advanced with custom size, resolution and encoder settings"></picture> |

| Lossless Trim | GIF | Batch |
| :---: | :---: | :---: |
| <picture><source media="(prefers-color-scheme: light)" srcset="../site/marketing-assets/losslesstrim-light-574.webp"><img src="../site/marketing-assets/losslesstrim.png" alt="vidcord 8.0 Lossless Trim with a keyframe-aligned selection and the Keep audio control"></picture> | <picture><source media="(prefers-color-scheme: light)" srcset="../site/marketing-assets/gifmode-light-574.webp"><img src="../site/marketing-assets/gifmode.png" alt="vidcord 8.0 GIF export with a 5 MB target and 15 fps selected"></picture> | <picture><source media="(prefers-color-scheme: light)" srcset="../site/marketing-assets/batchmode-light-574.webp"><img src="../site/marketing-assets/batchmode.png" alt="vidcord 8.0 Batch with three queued videos, ordering controls and shared trim offsets"></picture> |

| Output file                                                                                           | Windows context menu                                                                                                      | macOS Finder                                                                                                    |
| ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| ![Compressed video saved to the Downloads folder as name-vidcord.mp4](../site/marketing-assets/file.png) | ![Windows File Explorer right-click menu with Open with vidcord entry on a video file](../site/marketing-assets/context.png) | ![macOS Finder right-click menu with Open with vidcord entry on a video file](../site/marketing-assets/finder.png) |

On Linux, right-click a supported video and choose **Open With → vidcord**.
Native packages register video and folder associations at install; AppImage users can register from **Updates and setup**.

![Dolphin file manager Open With submenu with vidcord selected for a video file](../site/marketing-assets/linux-open-with.png)

## Troubleshooting

- **Missing FFmpeg or WebP** — Open the footer version menu, choose **FFmpeg setup** and **Check again**. Both `ffmpeg` and `ffprobe` must be available. Animated WebP requires `libwebp_anim`. See [FFmpeg setup](FFMPEG_SETUP.md).
- **Oversized export** — Shorten the clip, remove audio or lower resolution. The encoder retries within a fixed limit and reports if the smallest result still exceeds the target.
- **Browser export fails** — Try a smaller file or use desktop for AV1 re-encoding, long keyframe scans and memory-heavy clips. The browser may offer a retry without audio processing. Check the result before sharing.
- **Missing preferences after an upgrade** — Follow the [migration checks](UPGRADING.md#check-your-upgrade) before editing the files below.

**Where do settings live?**

| OS | Native settings | 7.9 settings and current log directory |
| --- | --- | --- |
| Windows | `%APPDATA%\vidcord-native\settings.json` | `%LOCALAPPDATA%\vidcord` |
| macOS | `~/Library/Application Support/vidcord-native/settings.json` | `~/Library/Application Support/vidcord` |
| Linux | `~/.config/vidcord-native/settings.json` | `~/.local/share/vidcord` |

Linux respects XDG configuration and data directory overrides.
The log file is `vidcord.log` and rotates at 5 MB.
