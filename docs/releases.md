# Desktop and Android releases

The [release workflow](../.github/workflows/windows.yml) builds an NSIS installer for x64 and one for arm64. The installer includes libmpv and installs in `%LOCALAPPDATA%\Programs\Kasafin`. It adds a Start menu shortcut and an entry in Installed apps. Uninstall leaves the profile in place.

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

Publish the first Kasafin update from `thororen1234/Jellyfin-Client` before renaming the repository to `thororen1234/Kasafin`. The Windows and Debian downloads take their names from the repository. Older clients require the original URLs and filenames. Give users time to install this release before publishing the next one under the new name.

Kasafin checks `thororen1234/Kasafin` first. If the manifest returns 404, it checks `thororen1234/Jellyfin-Client`. The Windows app checks `latest.json` and the Linux app checks `latest-linux.json` next to it. The arm64 builds check `latest-arm64.json` and `latest-linux-arm64.json`. Linux only checks when it runs from the installed Debian package. Release assets must be publicly readable. A newer stable version shows a download arrow in the header. The download is verified before the arrow changes to restart and install. On Windows the installer waits for the old process to exit and relaunches the client. On Linux pkexec asks for the password, apt installs the package and the client restarts.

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

## Linux and macOS

From the repository root, use a recent stable Rust toolchain and install the platform dependencies listed in the desktop job in [the workflow](../.github/workflows/windows.yml). On macOS install the Xcode command line tools. On Ubuntu install the listed development packages and libmpv2.

```sh
cargo test --locked --workspace
cargo test --locked -p jfc-core software_frames -- --ignored
cargo build --locked --release
bash installer/package.sh
```

The package script writes a Debian package or an ad hoc signed macOS application ZIP for the host architecture to `target/dist`. Packaging needs network access. Linux extracts libmpv from the apt package and carries over its dependencies. macOS verifies a pinned IINA disk image, extracts the playback libraries and signs them for the target architecture. The workflow tests Linux on x64 and arm64 natively. Both Mac packages come from Apple silicon machines, where Rosetta runs the tests of the Intel version. Pushes to `ci/desktop-*` branches produce test artifacts only. Tagged releases wait for every platform.

## Fedora and Enterprise Linux

The workflow builds the packages in containers of Fedora 44 and Rocky Linux 9, for x86_64 and aarch64. A program built there also runs on every later release, but not on an earlier one. When Fedora 44 reaches its end, move the image to the oldest release that Fedora still supports.

[The spec file](../installer/jellyfin-client.spec) builds libmpv and FFmpeg from source, because the FFmpeg of Fedora and EPEL cannot decode HEVC. The version of every library and its checksum are in the spec file. To update one, change both. The package needs nothing from EPEL or RPM Fusion.

To build one yourself, use a container of the distribution with stable Rust from rustup. Enterprise Linux needs its CRB repository.

```sh
dnf install dnf-plugins-core rpm-build rpmdevtools
dnf config-manager --set-enabled crb # Enterprise Linux only
dnf builddep --define 'app_version 0' installer/jellyfin-client.spec
bash installer/package-rpm.sh
```

The package is in `target/dist`. These packages do not look for updates, because the updater in the app only knows Debian packages. They are not signed.

## Flatpak

One file for SteamOS and every distribution without a package of its own. The workflow builds it for x86_64 and aarch64 in the image that belongs to the [flatpak-builder action](https://github.com/flatpak/flatpak-github-actions).

[The manifest](../installer/io.github.thororen1234.jellyfin-client.yml) builds mpv and what it needs from pinned sources. FFmpeg comes from the freedesktop runtime. Its decoders for H.264, HEVC and AV1 are in the extension `codecs-extra`, which Flatpak installs together with the runtime.

The build has no network, so a generator first writes the list of all crates from Cargo.lock. Run it again after every change to that file.

```sh
uv run https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/9d86d336a39b9af38b86f114b6ce5820fe260f91/cargo/flatpak-cargo-generator.py Cargo.lock -o installer/cargo-sources.json
flatpak-builder --user --install --install-deps-from=flathub --force-clean --state-dir=target/flatpak-builder target/flatpak installer/io.github.thororen1234.jellyfin-client.yml
```

Then start it with `flatpak run io.github.thororen1234.jellyfin-client`. The runtime gets about two years of updates. Move `runtime-version` and the `llvm` extension to the newest release before that.

## Android

The same tag publishes two signed APKs alongside the Windows files, `Kasafin-release.apk` for ARM and `Kasafin-x86_64-release.apk` for Intel and AMD. Android reads its version from Cargo.toml. The version code reserves three digits each for minor and patch. A manual branch run produces the same two as debug APKs with a separate application ID.

Both APKs have the same application ID, key and version code. Android installs the file it is given and never looks for the other one. A device refuses an APK without libraries for its processor. An Intel device that can also run ARM apps takes either file, and one replaces the other without losing the settings.

Use JDK 21 or newer, Android SDK 37, build tools 36.0.0 and an NDK. Add the Rust targets `aarch64-linux-android`, `armv7-linux-androideabi` and `x86_64-linux-android` and run `cargo install cargo-ndk`. The QuickJS bindings need libclang. With ANDROID_HOME set, run `android\gradlew.bat -p android assembleDebug` from the repository root. For release builds set `ANDROID_KEYSTORE_PATH` to the PKCS12 file and `ANDROID_KEYSTORE_PASSWORD` to its password, then run `android\gradlew.bat -p android assembleRelease`. The APK is under `android/build/outputs/apk/release`. Without more options the build is for ARM. Add `-Pabis=x86_64` for Intel and AMD, which also runs in an emulator. The file name then has the processor in it. Gradle downloads libmpv and FFmpeg from Maven.

[A script](../android/libmpv/build.sh) replaces libmpv with a build that has one more command, `sub-image`. The app needs it to draw PGS and DVD subtitles over a video that goes straight to the screen. It also builds libavfilter with the filters of night mode and **Deinterlacing**, because the Maven package does not have them. The script runs on Linux with an NDK and needs gperf, nasm, ninja, pkg-config and Jinja2 for Python. Run it before Gradle with the ABIs as arguments, for example `ANDROID_NDK_HOME=... bash android/libmpv/build.sh arm64-v8a armeabi-v7a`. Without it these subtitles only show with **Video output** on **Graphics chip**. **Deinterlacing** does nothing then, and night mode has no effect or takes the sound away. The workflow keeps the result in its cache until a file in `android/libmpv` changes.

When you update the Maven package, set the versions of mpv and FFmpeg in the script to the ones of the package.

GitHub uses the Actions secrets `ANDROID_KEYSTORE_BASE64` and `ANDROID_KEYSTORE_PASSWORD`. Keep an independent backup of the keystore and password. The key alias is `jellyfin-client`. The workflow checks the certificate fingerprint before publishing.
