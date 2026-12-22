# Jellyfin Client

The Windows client uses Rust, GPUI and libmpv. The Android client uses Jellyfin Web in Android System WebView.

Download the Windows x64 installer or Android APK from [Releases](https://github.com/thororen1234/Jellyfin-Client/releases). See [Windows releases](docs/releases.md) for packaging and update signing.

## Android

Install the signed APK on Android 8 or later. Enter the server URL, including any base path. The server must serve Jellyfin Web. Use the menu above the page to change servers, edit QuickCSS or run local JavaScript. These edits are stored per server. Only run scripts you trust with your Jellyfin account.

Playback depends on WebView codec support and server transcoding. The desktop plugin runtime and Windows updater are unavailable on Android. Install newer signed APKs over the existing app to keep settings.

## Run on Windows

Use a recent stable Rust MSVC toolchain, Visual Studio C++ build tools and a Windows SDK. Run `cargo run` from the checkout. For playback, put `libmpv-2.dll` beside the executable or set `JELLYFIN_CLIENT_MPV` to its full path. The loader also checks the standard Jellyfin Media Player installation folder.

Sign in with your Jellyfin server address and account. Home shows libraries, Continue Watching, Next Up and recent additions. Choose a title for playback or its seasons and episodes.

Space pauses or resumes. Left and Right seek. Up and Down change volume. M toggles mute and F toggles fullscreen. Escape closes the track menu, leaves fullscreen or returns to browsing.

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

Settings, QuickCSS, themes and plugin folders live in `%APPDATA%\jellyfin-client`. Set `JELLYFIN_CLIENT_DIR` to a separate directory for testing.

```powershell
$env:JELLYFIN_CLIENT_DIR = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run
```

Network and mpv integration tests are opt-in. The [architecture notes](docs/architecture.md) describe the crates and the [renderer notes](vendor/README.md) cover the GPUI patch.
