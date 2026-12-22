# Windows releases

The [Windows workflow](../.github/workflows/windows.yml) builds an x64 NSIS installer. The installer includes libmpv and installs in `%LOCALAPPDATA%\Programs\Jellyfin Client`. It adds a Start menu shortcut and an entry in Installed apps. Uninstall leaves the profile in place.

## Signing setup

Generate a dedicated key once on a trusted machine. Keep both files outside the repository and back up the private key and password. Run this from PowerShell with pnpm installed.

```powershell
pnpm dlx @tauri-apps/cli@2.13.1 signer generate -w "$HOME/jellyfin-client.key"
```

In GitHub, open Settings, Secrets and variables, Actions. Set these repository values.

| Kind | Name | Value |
| --- | --- | --- |
| Variable | `JFC_UPDATE_PUBLIC_KEY` | Contents of `jellyfin-client.key.pub` |
| Secret | `TAURI_SIGNING_PRIVATE_KEY` | Contents of `jellyfin-client.key` |
| Secret | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password entered during generation |

Keep the same signing key across releases. Installed clients trust the public key embedded at compile time. Changing it without a migration requires users to reinstall manually. The updater signature is separate from Windows Authenticode.

## Publish

Set the package version in the root Cargo.toml, update Cargo.lock and commit both. Push the commit and a matching stable tag such as `v0.1.0`. The workflow runs the tests, builds the installer, signs it with the version in the trusted comment and verifies the resulting files before publishing a GitHub release. Manual runs on a branch build a test artifact without publishing.

The app checks [latest.json](https://github.com/thororen1234/Jellyfin-Client/releases/latest/download/latest.json) at startup. Release assets must be publicly readable. It offers newer stable versions outside playback. Download verifies the installer before Restart and install becomes available. The installer waits for the old process to exit and relaunches the client.

## Local package

Use PowerShell 7, NSIS 3 in the default installation directory and 7-Zip on PATH. The packaging script verifies the pinned [libmpv archive](https://github.com/shinchiro/mpv-winbuild-cmake/releases/tag/20261210) before extraction.

```powershell
cargo build --release --locked
./installer/package.ps1
```

The installer is in `target/dist`. Without `JFC_UPDATE_PUBLIC_KEY` at build time, update checks are disabled. For a signed build, set the three environment variables above before building, then run these commands.

```powershell
./installer/package.ps1 -Sign
$env:JFC_VERIFY_RELEASE = (Resolve-Path target/dist).Path
cargo test --locked -p jellyfin-client update::tests::signed_release -- --exact --ignored
```
