# Jellyfin Client

The Windows, Linux and macOS clients use Rust, GPUI and libmpv. The Android client uses Jellyfin Web in Android System WebView.

Check [Releases](https://github.com/thororen1234/Jellyfin-Client/releases) for downloads. See [packaging and signing](docs/releases.md) for build instructions.

The [Jellyfin icon](https://github.com/jellyfin/jellyfin-ux/blob/69a2b7b1237732a134dd501ff55b9404cf2d1601/branding/SVG/icon-transparent.svg) is by the Jellyfin contributors, licensed under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). The PNG, ICO, ICNS and Android vector conversions retain that license.

## Android

Install the signed APK on Android 8 or later. Enter the server URL, including any base path. The server must serve Jellyfin Web. Use the menu above the page to change servers, edit QuickCSS or run local JavaScript. These edits are stored per server. Only run scripts you trust with your Jellyfin account.

Playback depends on WebView codec support and server transcoding. The desktop plugin runtime and Windows updater are unavailable on Android. Install newer signed APKs over the existing app to keep settings.

## Run on Windows

Use a recent stable Rust MSVC toolchain, Visual Studio C++ build tools and a Windows SDK. Run `cargo run` from the checkout. For playback, put `libmpv-2.dll` beside the executable or set `JELLYFIN_CLIENT_MPV` to its full path. The loader also checks the standard Jellyfin Media Player installation folder.

## Desktop server features

Use the profile menu to open Admin Panel, SyncPlay or Live TV. Availability depends on your Jellyfin permissions.

- Admin Panel manages server settings, user access, playback sessions, scheduled tasks, backups, API keys and plugin repositories. Server Plugins and Server Themes affect the server. The Plugins and Themes tabs remain local.
- Configure opens native editors for server plugins, libraries, devices and TV sources. Nested settings use JSON. Review restore checks the selected archive before requesting a server restart. Open dashboard remains available for plugin-specific web pages.
- SyncPlay lets you create or join a group. Start a title to send the queue to the group. Use the SyncPlay button to return to the group and leave.
- Live TV includes channel playback, a three-hour guide and recordings. Users with DVR access can schedule programs or series. Schedule lists upcoming recordings and series rules.
- Enable Allow remote playback control under Settings > Playback to receive commands from other Jellyfin clients. This is off by default.

The optional server windows use the current session and require Jellyfin Web under the server base URL. Windows also requires WebView2. Signing out, switching servers or closing the app closes these windows.

## Linux and macOS

On Ubuntu 24.04 x64, install the downloaded Debian package with `sudo apt install ./Jellyfin-Client-*-amd64.deb`. It includes libmpv and uses apt to install its runtime dependencies. X11 and Wayland are supported.

On macOS, extract the ZIP for your processor (`arm64` for Apple silicon or `x86_64` for Intel) and move Jellyfin Client.app to Applications. The app includes libmpv and its libraries from [IINA 1.5.2](https://github.com/iina/iina/releases/tag/v1.5.2). The app is ad hoc signed and has no Apple notarization. Gatekeeper may block it.

Linux and macOS use embedded video up to 1920 by 1080. Decoding can use the GPU. Frame conversion and scaling still use the CPU. Linux requests 10-bit output when the display surface supports it. Install new packages manually on Linux and macOS. For Linux source builds, install `libwebkit2gtk-4.1-dev`. For source builds, install system libmpv or set `JELLYFIN_CLIENT_MPV` to the library file.

## Desktop controls

Sign in with your Jellyfin server address and account. Alternatively, select Quick Connect after entering the server address. Approve the code on an already signed-in device under Profile.

Home shows libraries, Continue Watching, Next Up and recent additions. Choose a title for playback or its seasons and episodes.

F11 toggles fullscreen throughout the app. In a library, use the letters on the right to filter by title. Select All to clear the filter. For movies and episodes with multiple versions, select a version before Play or Resume.

Space pauses or resumes. Left and Right seek. Up and Down change volume. M toggles mute and F toggles fullscreen. Escape closes the track menu, leaves fullscreen or returns to browsing. Click Decoder in the player to switch between automatic GPU decoding with CPU fallback and CPU-only decoding. The client remembers your choice.

## Themes

On desktop, go to **Themes > Appearance** to change the interface scale from 75% to 200%. Use Ctrl and + or - to zoom, and Ctrl+0 to reset. Background, header, accent and text colors are saved per theme variant. Reset a color to follow the theme again.

Choose a variant under Themes to fetch its CSS. Click it again to disable it. For your own theme, use **Local themes > Open folder**, add a CSS file and select Refresh. Paste custom rules into QuickCSS and select Apply. Appearance color overrides take priority.

```css
.backgroundContainer { background-color: #181926; }
.skinHeader { background-color: #24273acc; backdrop-filter: blur(14px); }
.sectionTitle { color: #8aadf4; }
.cardText { color: #cad3f5; }
.videoOsdBottom { background-color: #181926dc; }
```

The client maps selected Jellyfin Web classes to native controls. It supports colors, borders, shadows, two-stop linear gradients, Direct3D backdrop filters, card hover and active states, text alignment, spacing, dimensions and common flex layouts. Selectors that depend on the full browser DOM, masks, image URLs and animations have limited or no effect. Backdrop filters cannot sample mpv video in its separate window.

## Plugins

See the [plugin guide](docs/plugins.md) for bundled features, permissions and a TypeScript example. Plugins run in QuickJS on a separate thread. The client passes skip segments to native playback and can drop plugin events under load.

## Data and testing

Desktop saves a Home snapshot and artwork under `%APPDATA%\jellyfin-client\cache`, separated by server and account. Home can display a snapshot up to a day old while it refreshes. Artwork with an image tag expires after 30 days or when the tag changes. Untagged artwork expires after 15 minutes. The client periodically trims the image cache to about 512 MiB per account. Close the app and delete the cache folder to clear it.

Settings, QuickCSS, themes and plugins live in `%APPDATA%\jellyfin-client` on Windows and `$XDG_CONFIG_HOME/jellyfin-client` or `~/.config/jellyfin-client` on Linux and macOS. On Linux and macOS, stored account tokens and plugin secrets are currently plain text. Set `JELLYFIN_CLIENT_DIR` to a separate directory for testing.

```powershell
$env:JELLYFIN_CLIENT_DIR = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run
```

Network and mpv integration tests are opt-in. The [architecture notes](docs/architecture.md) describe the crates and the [renderer notes](vendor/README.md) cover the GPUI patch.
