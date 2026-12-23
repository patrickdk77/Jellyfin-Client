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
    install -Dm755 "$binary" "$stage/usr/bin/jellyfin-client"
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
Depends: libmpv2, libxkbcommon-x11-0, libwayland-client0, libfontconfig1, libvulkan1, libxcb1, libx11-xcb1, libxcb-randr0, libxcb-xinput0, libxcb-xfixes0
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
