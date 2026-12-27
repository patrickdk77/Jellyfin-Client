# Install, update and remove

Every file is on the [Releases](https://github.com/thororen1234/Jellyfin-Client/releases/latest) page. libmpv and its decoders are included, so you need no other player. The first Kasafin release still uses the `Jellyfin-Client-` prefix for Windows and Debian.

| System | File ends in | Section |
| --- | --- | --- |
| Windows 10 or later | `-x64-setup.exe`, `-arm64-setup.exe` | [Windows](#windows) |
| Ubuntu 24.04, Linux Mint 22 | `-amd64.deb`, `-arm64.deb` | [Ubuntu 24.04 and Linux Mint 22](#ubuntu-2404-and-linux-mint-22) |
| Ubuntu 26.04, Linux Mint 27, Debian 13, SteamOS, other Linux | `-x86_64.flatpak`, `-aarch64.flatpak` | [Flatpak](#other-linux-and-steamos-flatpak) |
| Fedora 44 or later | `-fedora-x86_64.rpm`, `-fedora-aarch64.rpm` | [Fedora](#fedora-rocky-linux-almalinux-and-rhel) |
| Rocky Linux, AlmaLinux and RHEL 9 or later | `-el-x86_64.rpm`, `-el-aarch64.rpm` | [Enterprise Linux](#fedora-rocky-linux-almalinux-and-rhel) |
| macOS 12 or later | `-macOS-arm64.zip`, `-macOS-x86_64.zip` | [macOS](#macos) |
| Android 8 or later, phones and tablets | `Kasafin-release.apk` | [Android](#android-phones-and-tablets) |
| Android TV and Google TV 8 or later | `Kasafin-release.apk` | [Android TV](#android-tv-and-google-tv) |
| Chromebooks with Intel or AMD | `Kasafin-x86_64-release.apk` | [Chromebooks](#chromebooks) |
| Fire TV with Fire OS 7 or later (alpha) | `Kasafin-release.apk` | [Fire TV](#fire-tv-alpha) |

`x64`, `amd64` and `x86_64` all mean a processor from Intel or AMD. `arm64` and `aarch64` mean ARM.

There is no version for iPhone, iPad or Apple TV yet. For other devices see [what does not work](#what-does-not-work).

## Windows

Run the setup file. It installs for your account only and needs no administrator. It has no Microsoft signature, so SmartScreen may stop it. Choose More info, then Run anyway.

- **Update.** An arrow in the header of the app offers the new version. Or run the new setup file.
- **Remove.** Settings, Apps, Installed apps. Your settings stay in `%APPDATA%\jellyfin-client`.

## Ubuntu 24.04 and Linux Mint 22

```sh
sudo apt install ./Kasafin-*-amd64.deb
```

- **Update.** An arrow in the header of the app offers the new version. Or install the new file the same way.
- **Remove.** `sudo apt remove jellyfin-client`. Your settings stay in `~/.config/jellyfin-client`.

The package needs the FFmpeg of Ubuntu 24.04. It does not install on Ubuntu 26.04, Linux Mint 27 and Debian 13. Take the Flatpak there, also after an upgrade from an older release.

## Fedora, Rocky Linux, AlmaLinux and RHEL

Take the file with `fedora` in its name for Fedora and the one with `el` for the others.

```sh
sudo dnf install ./Kasafin-*.rpm
```

The package needs neither EPEL nor RPM Fusion. It is not signed, and Fedora says so with a warning.

- **Update.** Install the new file with the same command. The app does not look for new versions here.
- **Remove.** `sudo dnf remove jellyfin-client`. Your settings stay in `~/.config/jellyfin-client`.

H.264, HEVC and AV1 play without more packages. On AMD cards the processor decodes H.264 and HEVC, because the graphics drivers of these distributions leave both out. On Fedora you can add the driver from [RPM Fusion](https://rpmfusion.org/Configuration). Then the graphics card does it.

```sh
sudo dnf install --allowerasing mesa-va-drivers-freeworld
```

RPM Fusion has that driver for Fedora only. For Intel graphics it has `intel-media-driver`, also for Enterprise Linux. We have not tried that one.

The [Flatpak](#other-linux-and-steamos-flatpak) is another way. It brings its own graphics driver and decoded HEVC and AV1 on an AMD card in our test.

## Other Linux and SteamOS (Flatpak)

On a Steam Deck switch to desktop mode first and open Konsole. Other distributions may have to [install Flatpak](https://flatpak.org/setup/) once.

```sh
flatpak install --user ./Kasafin-*.flatpak
```

Flatpak offers to add Flathub if it is missing. From there it gets the runtime with the decoders. If no other app has brought it yet, that is up to 850 MB to download and 2 GB on the disk.

- **Update.** Install the new file with the same command. The app does not look for new versions here.
- **Remove.** `flatpak uninstall --user io.github.thororen1234.jellyfin-client`. Your settings stay in `~/.var/app/io.github.thororen1234.jellyfin-client`. Add `--delete-data` to remove them too.

The app reaches your Downloads folder and the folders you pick in the dialog. A gamepad needs Flatpak 1.16 or later, `flatpak --version` tells which one you have.

## macOS

Unpack the ZIP and move Kasafin to Applications. `arm64` is for Macs with an M chip, `x86_64` for Intel. Apple has not checked the app, so macOS blocks the first start. Open System Settings, Privacy & Security, scroll down and choose Open Anyway.

- **Update.** Replace the app with the new one. The app does not look for new versions here.
- **Remove.** Move the app to the Trash. Your settings stay in `~/.config/jellyfin-client`.

## Android phones and tablets

Open `Kasafin-release.apk` on the device. Android asks once whether the browser may install apps.

- **Update.** Open the new file. It installs over the old version and keeps your settings.
- **Remove.** Like every other app. This also removes the settings.

If Android says that the app is not compatible, the device has an Intel or AMD processor. Take `Kasafin-x86_64-release.apk`.

## Android TV and Google TV

The easy way is an app like Downloader from the TV's store. Allow it to install unknown apps, and give it this address:

`https://github.com/thororen1234/Jellyfin-Client/releases/latest/download/Kasafin-release.apk`

The other way is a computer with [adb](https://developer.android.com/tools/adb). In the settings of the TV open System, About and press the entry for the build seven times. Then turn on USB or network debugging in the new developer options.

```sh
adb connect <address of the TV>
adb install -r Kasafin-release.apk
```

- **Update.** The same way with the new file. Your settings stay.
- **Remove.** In the settings of the TV under Apps.

## Chromebooks

A Chromebook needs its Linux environment to install an app that is not in the Play Store. Google describes the [steps](https://developer.android.com/develop/devices/chromeos/learn/development-environment). In short, turn on Linux in the settings, open Develop Android apps and turn on ADB debugging. Then, in the Linux terminal:

```sh
sudo apt install adb
adb connect arc
adb install -r Kasafin-x86_64-release.apk
```

For a Chromebook with an ARM processor take `Kasafin-release.apk`.

- **Update.** The last command again with the new file.
- **Remove.** Right-click the app and uninstall it.

## HDR films on Linux

HDR needs a session with Wayland, a desktop that can show it, and a monitor in HDR mode. Everywhere else the app shows the film in normal colors. In the app you have to set nothing.

- **Fedora with GNOME.** The session is always Wayland. Open Settings, Displays, pick the monitor and turn on HDR. A film that already plays changes over by itself.
- **Fedora with KDE Plasma.** This session is Wayland, too. Open System Settings, Display & Monitor and turn on HDR for the monitor.
- **Ubuntu 26.04 and Debian 13.** Same as Fedora. Ubuntu 24.04 cannot do it, because it needs GNOME 48 or KDE Plasma 6.3.
- **Linux Mint.** Cinnamon has no HDR yet, up to Linux Mint 27. An [open change](https://github.com/linuxmint/muffin/pull/921) adds it, and the app is ready for that. When your Cinnamon has it, choose the Wayland session at the sign-in and turn on HDR in the display settings. Cinnamon shows HDR in full screen only, and while the controls are on the picture it falls back to normal colors.

"Stats for Nerds" in the player says whether HDR or SDR goes to the desktop.

## Fire TV (alpha)

Nobody has tried the app on a Fire TV yet. Please open an issue with what you see. It should work on devices with Fire OS 7 or later, which are based on Android 9 or newer.

In the settings open My Fire TV, Developer options and turn on ADB debugging. The address is under My Fire TV, About, Network. If the developer options are missing, open About and press the name of the device seven times.

```sh
adb connect <address of the Fire TV>:5555
adb install -r Kasafin-release.apk
```

- **Update.** The last command again with the new file.
- **Remove.** Settings, Applications, Manage Installed Applications.

## What does not work

- Fire TV sticks with Vega OS run no Android apps: Stick 4K Select (2025), Stick HD (2026) and Stick 4K (2026). The Jellyfin team is writing [Jellyfin for Vega](https://github.com/jellyfin/jellyfin-vega) for them, which has no release yet. Until then you have to build it yourself.
- Roku runs no Android apps either. The Jellyfin team has [Jellyfin for Roku](https://github.com/jellyfin/jellyfin-roku) in the Roku Channel Store.
- Fire OS 6 and older and Android 7 and older are too old for the app.
- On Linux, HDR films show normal colors on X11, on Cinnamon and on a monitor in SDR mode. See [HDR films on Linux](#hdr-films-on-linux).

## What was tested

This is the state of December 2026. Tested means that the app was installed from the file, signed in to Jellyfin 10.11.11 and played H.264, HEVC with 10 bit and AV1.

| System | How |
| --- | --- |
| Fedora 44 and 45, Rocky Linux 9.9 and 10.3, AlmaLinux 9.9 and 10.3 | Virtual, in a container with a GNOME desktop |
| Ubuntu 24.04 | Virtual, in a container with a GNOME desktop |
| Linux Mint 22.3 | Only installed, in a container |
| Debian 13, Ubuntu 26.04, Linux Mint 27 with the Flatpak | Virtual, in a container with a GNOME desktop |
| Android TV on ARM | Real device, one TV box, with a test build |
| Android TV on Intel | Virtual, in the emulator of Android 16, with a test build |
| All Linux packages for ARM | Not at all |
| RHEL, SteamOS | Not at all |
| Windows, macOS | Not for this page |
| Phones, tablets, Chromebooks, Fire TV | Not at all |
