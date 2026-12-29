# Security and privacy

## Report a security issue

Use the [website feedback form](https://vidcord.app/#feedback) to send the maintainer a brief description, the affected version and platform, and a way to reach you. Ask for a private follow-up before sending sensitive details. Leave passwords, tokens, private videos and exploit details out of the form and public issues.

## What leaves your device?

Desktop uses your local FFmpeg installation. The browser downloads a WebAssembly encoder and works in memory. Neither editor uploads your video to compress it. You can use desktop offline once FFmpeg and FFprobe are installed. There is no account or automatic usage telemetry.

| Action | Network activity |
| --- | --- |
| Visit the site | The site loads editor assets, public release information from GitHub and an aggregate download count from Shields.io. |
| Send feedback | The desktop report includes your OS, app version and the last 100 log lines. The web report includes the page URL, browser user agent and language. |
| Check for desktop updates | Standalone installs periodically check GitHub Releases. The app downloads an installer only after you approve it. Configured Linux repositories use your package manager. |

## Verify an update

Download installers from [GitHub Releases](https://github.com/cyroz1/vidcord/releases). The built-in updater checks the download against GitHub’s SHA-256 digest and verifies a detached Ed25519 signature before handing the file to your operating system. See [release signing](docs/RELEASE_SIGNING.md) for the public key and verification procedure.

Linux repository signatures use a separate OpenPGP key. Compare the fingerprint through a trusted channel before importing it. Follow the [Linux installation guide](docs/LINUX_INSTALL.md) for the checks used by each package manager.
