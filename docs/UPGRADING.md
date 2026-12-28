# Upgrading vidcord 7.9 to 8.0

8.0 replaces the desktop program with a native Rust editor. Use the same
installation method, user account and location to keep one working copy.
Finish any exports and close vidcord before replacing it. Keep FFmpeg and
FFprobe installed. No video conversion or account migration is required.

**Release candidates** are available from the
[build workflow](https://github.com/cyroz1/vidcord/actions/workflows/build.yml?query=branch%3A8.0).
The [public updater](RELEASE_SIGNING.md) offers published versions only.
A branch build does not change the public update feed.

The 7.9 prompt checks GitHub for a newer release. It needs the matching
installer, its SHA-256 digest and its detached signature. It opens setup
on Windows, opens the DMG on macOS and reveals the AppImage on Linux.
Complete the replacement as described below. Configured Linux repositories
handle their own upgrades and suppress the prompt.

## Windows

1. Let the updater open setup or download the matching x64 or ARM64
   `-setup.exe`. Use the same account that installed 7.9.
2. Check the destination shown in setup. Close the running app, then click
   **Install**. The optional WinGet checkbox installs system FFmpeg only
   if you select it.
3. Open vidcord from Start. Setup replaces the executable, refreshes the
   folder command and removes the retired vidcord WebView profile in the
   standard location. Leave the shared WebView2 runtime installed for other apps.

## macOS

1. Open the universal DMG on Intel or Apple Silicon.
2. Drag **vidcord** onto Applications and choose **Replace**. If your old
   app lives in another folder, replace it there instead. Avoid **Keep Both**.
3. Eject the DMG and open the installed app. If an old Dock shortcut opens
   another copy, use Finder to locate it and pin the replacement.

The bundle has an ad-hoc signature. It is not notarized. Check the source
of the download before granting macOS permission to open it.

## Linux

| Existing installation | Replacement |
| --- | --- |
| Official APT repository | `sudo apt update && sudo apt install --only-upgrade vidcord` |
| Official DNF repository | `sudo dnf upgrade vidcord` |
| Official pacman repository | `sudo pacman -Syu` updates the whole system, including `vidcord-bin`. |
| Direct package download | [Install the newer package](LINUX_INSTALL.md#one-off-package-installation) with the original package manager. Keep the same format and architecture. |
| AppImage | Make the new file executable. Replace the old file in its original folder, keeping its filename, and launch it. |

If a standalone 7.9 DEB, RPM or Arch installation offers an AppImage,
skip that download. It would create a separate portable copy. Starting
with 8.0, standalone installations at `/usr/bin/vidcord` can download
their corresponding signed package. The package manager performs installation.

AppImage users who move the new file can launch it once to refresh existing
vidcord-managed Open With entries. For a fresh registration, click the
version in the footer and select **Add this executable to Open With for my account**.
External launcher tools and custom shortcuts may need their paths updated manually.

## Check your upgrade

Package upgrades replace files owned by the old package. They do not
uninstall system WebView2, WebKit, GTK or GStreamer. On macOS and Linux,
the first native launch with a previous settings file and no native profile
also attempts to clear known private WebKit stores. Linked, inaccessible
or unrecognized data may remain. The old preferences are retained for
migration and recovery.

- Confirm the footer shows 8.0. Open a saved preset, check the encoder and
  destination, preview a short clip and export it.
- On first launch without an existing native profile, the editor reads
  compatible 7.9 settings and presets. It writes to a [separate settings
  file](../README.md#troubleshooting). An existing 8.0 profile takes precedence.
  Keep the original settings file until you have checked the migration.
- For missing tools, click the version, open **FFmpeg setup** and select
  **Check again**. See [FFmpeg setup](FFMPEG_SETUP.md) for platform instructions.
- If the old editor opens, check where the launcher points. A separately
  downloaded copy, an application on a mounted disk image or another package
  format can coexist with the installed version. Remove only a confirmed
  obsolete copy after checking the new one. Use the original package manager
  to remove a managed installation. Do not delete your video, output or
  settings folders or remove shared libraries by hand.
