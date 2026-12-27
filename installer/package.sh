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
    install -Dm644 assets/kasafin.png "$stage/usr/share/icons/hicolor/512x512/apps/jellyfin-client.png"
    install -Dm644 assets/kasafin.svg "$stage/usr/share/icons/hicolor/scalable/apps/jellyfin-client.svg"
    install -Dm644 LICENSE "$stage/usr/share/doc/jellyfin-client/copyright"
    install -Dm644 installer/jellyfin-client.desktop "$stage/usr/share/applications/jellyfin-client.desktop"
    mkdir -p "$stage/DEBIAN"
    cat > "$stage/DEBIAN/control" <<EOF
Package: jellyfin-client
Version: $version
Architecture: $arch
Maintainer: thororen <thororen1234@users.noreply.github.com>
Depends: $depends, libxkbcommon-x11-0, libwayland-client0, libfontconfig1, libvulkan1, libxcb1, libx11-xcb1, libxcb-randr0, libxcb-xinput0, libxcb-xfixes0, libudev1, pkexec
Description: Kasafin, a native Jellyfin client with local themes and plugins
EOF
    chmod 755 "$stage"
    repository=${GITHUB_REPOSITORY:-thororen1234/Kasafin}
    dpkg-deb --root-owner-group --build "$stage" "target/dist/${repository##*/}-$version-$arch.deb"
    ;;
Darwin)
    arch=${1:-$(uname -m)}
    target=
    if [[ "$arch" != "$(uname -m)" ]]; then
        target=${arch/arm64/aarch64}-apple-darwin
        binary=target/$target/release/jellyfin-client
    fi
    lipo "$binary" -verify_arch "$arch"
    app="$stage/Kasafin.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$binary" "$app/Contents/MacOS/"
    cp assets/kasafin.icns assets/kasafin.svg LICENSE "$app/Contents/Resources/"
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
        codesign --verify --strict "$lib"
    done
    # Rosetta runs the Intel tests on Apple silicon. An Intel Mac cannot run the others.
    if [[ "$target" != aarch64-* ]]; then
        DYLD_LIBRARY_PATH="$frameworks" JELLYFIN_CLIENT_MPV="$frameworks/libmpv.2.dylib" cargo test --locked --release ${target:+--target "$target"} -p jfc-core software_frames -- --ignored
    fi
    cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>jellyfin-client</string>
<key>CFBundleIdentifier</key><string>io.github.thororen1234.jellyfin-client</string>
<key>CFBundleIconFile</key><string>kasafin.icns</string>
<key>CFBundleName</key><string>Kasafin</string>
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
    ditto -c -k --keepParent "$app" "target/dist/Kasafin-$version-macOS-$arch.zip"
    ;;
*) exit 1 ;;
esac
