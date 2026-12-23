set -euo pipefail
version=$(sed -n 's/^version = "\([0-9.]*\)"/\1/p' Cargo.toml | head -1)
test -n "$version"
if [[ ${GITHUB_REF_TYPE:-} == tag ]]; then
    test "$GITHUB_REF_NAME" = "v$version"
fi
mkdir -p target/dist
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
binary=target/release/jellyfin-client
case "$(uname -s)" in
Linux)
    arch=$(dpkg --print-architecture)
    private="$stage/usr/lib/jellyfin-client"
    install -Dm755 "$binary" "$private/jellyfin-client"
    mkdir -p "$stage/usr/bin"
    ln -s ../lib/jellyfin-client/jellyfin-client "$stage/usr/bin/jellyfin-client"
    (cd "$stage" && apt-get download libmpv2)
    depends=$(dpkg-deb -f "$stage"/libmpv2_*.deb Depends)
    dpkg-deb -x "$stage"/libmpv2_*.deb "$stage/mpv"
    install -m644 "$stage"/mpv/usr/lib/*/libmpv.so.2 "$private/libmpv.so.2"
    install -Dm644 "$stage/mpv/usr/share/doc/libmpv2/copyright" "$stage/usr/share/doc/jellyfin-client/libmpv-copyright"
    rm -rf "$stage/mpv" "$stage"/libmpv2_*.deb
    install -Dm644 assets/jellyfin.png "$stage/usr/share/icons/hicolor/512x512/apps/jellyfin-client.png"
    install -Dm644 assets/jellyfin.svg "$stage/usr/share/icons/hicolor/scalable/apps/jellyfin-client.svg"
    install -Dm644 LICENSE "$stage/usr/share/doc/jellyfin-client/copyright"
    mkdir -p "$stage/DEBIAN" "$stage/usr/share/applications"
    cat > "$stage/usr/share/applications/jellyfin-client.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Jellyfin Client
Exec=jellyfin-client
Icon=jellyfin-client
Categories=AudioVideo;Player;
Terminal=false
StartupWMClass=jellyfin-client
EOF
    cat > "$stage/DEBIAN/control" <<EOF
Package: jellyfin-client
Version: $version
Architecture: $arch
Maintainer: thororen <thororen1234@users.noreply.github.com>
Depends: $depends, libxkbcommon-x11-0, libwayland-client0, libfontconfig1, libvulkan1, libxcb1, libx11-xcb1, libxcb-randr0, libxcb-xinput0, libxcb-xfixes0
Description: Native Jellyfin client with local themes and plugins
EOF
    chmod 755 "$stage"
    dpkg-deb --root-owner-group --build "$stage" "target/dist/Jellyfin-Client-$version-$arch.deb"
    ;;
Darwin)
    arch=${1:-$(uname -m)}
    if [[ "$arch" == arm64 && "$(uname -m)" != arm64 ]]; then
        binary=target/aarch64-apple-darwin/release/jellyfin-client
    fi
    lipo "$binary" -verify_arch "$arch"
    app="$stage/Jellyfin Client.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$binary" "$app/Contents/MacOS/"
    cp assets/jellyfin.icns assets/jellyfin.svg LICENSE "$app/Contents/Resources/"
    curl -fsSL --retry 3 https://github.com/iina/iina/releases/download/v1.5.2/IINA.v1.5.2.dmg -o "$stage/iina.dmg"
    echo "59f72c0ce3d70f929ced4e4343124705db55fb2aa1acf46d7c8dd1e5b7134b17  $stage/iina.dmg" | shasum -a 256 -c -
    frameworks="$app/Contents/Frameworks"
    mkdir -p "$frameworks"
    (
        hdiutil attach -readonly -nobrowse -mountpoint "$stage/iina" "$stage/iina.dmg"
        trap 'hdiutil detach "$stage/iina"' EXIT
        cp "$stage/iina/IINA.app/Contents/Frameworks/"*.dylib "$frameworks/"
    )
    test -f "$frameworks/libmpv.2.dylib"
    for lib in "$frameworks/"*.dylib; do
        chmod u+w "$lib"
        lipo "$lib" -verify_arch "$arch"
        lipo "$lib" -thin "$arch" -output "$lib.thin"
        mv "$lib.thin" "$lib"
        codesign --remove-signature "$lib"
        install_name_tool -add_rpath @loader_path "$lib"
        codesign --force --sign - "$lib"
    done
    if [[ "$arch" == "$(uname -m)" ]]; then
        JELLYFIN_CLIENT_MPV="$frameworks/libmpv.2.dylib" cargo test --locked --release -p jfc-core software_frames -- --ignored
    fi
    cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>jellyfin-client</string>
<key>CFBundleIdentifier</key><string>io.github.thororen1234.jellyfin-client</string>
<key>CFBundleIconFile</key><string>jellyfin.icns</string>
<key>CFBundleName</key><string>Jellyfin Client</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>Connect to your Jellyfin server.</string>
</dict></plist>
EOF
    plutil -lint "$app/Contents/Info.plist"
    codesign --force --sign - "$app"
    codesign --verify --strict "$app"
    ditto -c -k --keepParent "$app" "target/dist/Jellyfin-Client-$version-macOS-$arch.zip"
    ;;
*) exit 1 ;;
esac
