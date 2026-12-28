# <img src="assets/kasafin.png" width="48" alt=""> Kasafin

A native [Jellyfin](https://jellyfin.org) client for Windows, Linux, macOS, Android and Android TV, built with Rust, GPUI and libmpv. Themes and plugins run in the client, so they work with any server.

It works with a gamepad, on a TV also with a remote. The buttons can be changed under Gamepad in the settings, on a TV under Keys.

## Install

Download the latest version from [Releases](https://github.com/thororen1234/Jellyfin-Client/releases/latest). The first Kasafin release still uses the `Jellyfin-Client-` prefix for Windows and Debian.

| System | File ends in | How |
| --- | --- | --- |
| Windows 10 or later | `-x64-setup.exe` or `-arm64-setup.exe` | Run it. The app offers updates |
| Ubuntu 24.04, Linux Mint 22 | `-amd64.deb` or `-arm64.deb` | `sudo apt install ./Kasafin-*.deb`. The app offers updates |
| Fedora 44 or later | `-fedora-x86_64.rpm` or `-fedora-aarch64.rpm` | `sudo dnf install ./Kasafin-*.rpm` |
| Rocky Linux, AlmaLinux and RHEL 9 or later | `-el-x86_64.rpm` or `-el-aarch64.rpm` | `sudo dnf install ./Kasafin-*.rpm` |
| Newer Ubuntu and Mint, Debian, SteamOS, other Linux | `-x86_64.flatpak` or `-aarch64.flatpak` | `flatpak install --user ./Kasafin-*.flatpak` |
| macOS 12 or later | `-macOS-arm64.zip` or `-macOS-x86_64.zip` | Move it to Applications, then allow it under Privacy & Security |
| Android and Android TV 8 or later | `Kasafin-release.apk` | Open it on the device, or use `adb install` |
| Chromebooks with Intel or AMD | `Kasafin-x86_64-release.apk` | `adb install` |
| Fire TV with Fire OS 7 or later, alpha | `Kasafin-release.apk` | `adb install` |

libmpv is included. [The install guide](docs/install.md) has every step for each system, how to update and remove the app, what does not work, and what was tested.

## Features

- Movies, shows, music, playlists, favorites and Live TV with a guide and recordings
- On a TV, a menu at the left side and pages for a remote, with sorting, filters and letters in the library
- Seek bar previews, chapters, intro skipping, playback speed, aspect ratio, and audio and subtitle delay
- Night mode, which makes speech louder and loud scenes quieter
- Sleep timer, by minutes or at the end of what is playing, on the desktop and on a TV
- A second subtitle at the top of the picture
- Theme songs and theme videos on the pages of movies and shows
- Music plays without gaps between songs and keeps playing in a bar while you browse, with media key support
- Books, PDFs and comics open in the app, and the position is saved on the server
- SyncPlay groups, playing on another device, and remote control from other Jellyfin apps
- Screensaver, always on top, closing to the tray, and playback controls on the Windows taskbar
- Admin Panel for users, libraries, tasks, backups and server plugins
- Encrypted Client Hello, which keeps the server's name out of the TLS handshake if the server's DNS has a key for it
- 21 languages, by default the one of the device. [You can help to translate them](docs/translations.md). The first translations come from [Jellyfin Web](https://github.com/jellyfin/jellyfin-web), which is licensed under GPL-2.0-or-later
- [Themes](docs/themes.md) written in CSS, including existing Jellyfin themes
- [Plugins](docs/plugins.md) written in TypeScript or JavaScript

On Linux, mpv draws video on the graphics card at the size of the window. This needs a Vulkan driver that can import DMA-BUFs. Without one, the client prints the reason and draws video as on macOS. On Wayland, HDR videos stay HDR while the monitor is in HDR mode. This needs GNOME 48, KDE Plasma 6.3, or a newer version of them. On X11 and in SDR mode, mpv turns them into SDR. On macOS, video is limited to 1920 by 1080 and scaled on the CPU. On Android TV, the hardware decoder writes straight to the screen, up to 4K and with HDR. On phones and tablets that is a setting, "Video output" under Playback. Without it they show video as on macOS.

## Player shortcuts

| Key | Action |
| --- | --- |
| Space, Enter | Skip an intro or play the next episode while the player offers it, otherwise pause or resume |
| K | Pause or resume |
| Left, Right or J, L | Seek, faster while the key is held |
| 0 to 9 | Jump to 0% to 90% |
| Home, End | Jump to the start or end |
| Page Up, Page Down | Next or previous chapter |
| N, P | Next or previous item |
| Backspace | TV channel before this one |
| , and . | Step one frame |
| Up, Down | Volume |
| M | Mute |
| F, F11 | Fullscreen |
| I | Playback stats |
| Escape | Close the menu, hide the next episode, leave fullscreen or go back |

## Build

You need a recent stable Rust toolchain and libmpv.

- **Windows:** Visual Studio C++ build tools and a Windows SDK. Put `libmpv-2.dll` beside the executable.
- **Ubuntu:** the packages in the `Install Linux dependencies` step of [the workflow](.github/workflows/windows.yml).
- **macOS:** the Xcode command line tools and libmpv.

`JELLYFIN_CLIENT_MPV` can point to a libmpv in another location.

```sh
cargo run
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Set `JELLYFIN_CLIENT_DIR` to an empty folder to keep test runs away from your own settings.

More: [rules for contributors and coding agents](AGENTS.md), [architecture](docs/architecture.md), [packaging and releases](docs/releases.md), [vendored crates](vendor/README.md).

## Your data

Settings, themes, plugins and the image cache are in `%APPDATA%\jellyfin-client` on Windows, and in `$XDG_CONFIG_HOME/jellyfin-client` or `~/.config/jellyfin-client` on Linux and macOS.

Account tokens and plugin secrets are encrypted on Windows. On Linux and macOS they are stored as plain text.

## License

[GPL-3.0](LICENSE).
