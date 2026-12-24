# The FFmpeg of Fedora and EPEL cannot decode HEVC, so the package brings its own libmpv.
# FFmpeg and the libraries that are missing in Enterprise Linux without EPEL are linked into it.
%global mpv 0.42.0
%global ffmpeg 9.0.3
%global libplacebo 7.387.0
%global libass 0.17.5
%global dav1d 1.5.5
%global displayinfo 0.4.0
%global nvcodec 13.1.15.0
%global uchardet 0.0.8
%global luajit b82d612fe6d4d9901e63cb9fb9d7ddd201b03180
%global meson 1.11.2

%global debug_package %{nil}
%global _lto_cflags %{nil}
%global private %{_libdir}/%{name}
%global __provides_exclude_from ^%{private}/

Name:           jellyfin-client
Version:        %{app_version}
Release:        1%{?dist}
Summary:        Kasafin, a native Jellyfin client with local themes and plugins
License:        GPL-3.0-only AND GPL-2.0-or-later AND LGPL-2.1-or-later AND BSD-2-Clause AND ISC AND MIT AND MPL-1.1 AND CC-BY-SA-4.0
URL:            https://github.com/thororen1234/Jellyfin-Client
Source0:        %{name}-%{version}.tar.gz
Source1:        https://github.com/mpv-player/mpv/archive/refs/tags/v%{mpv}.tar.gz#/mpv-%{mpv}.tar.gz
Source2:        https://ffmpeg.org/releases/ffmpeg-%{ffmpeg}.tar.xz
Source3:        https://github.com/haasn/libplacebo/archive/refs/tags/v%{libplacebo}.tar.gz#/libplacebo-%{libplacebo}.tar.gz
Source4:        https://github.com/libass/libass/releases/download/%{libass}/libass-%{libass}.tar.xz
Source5:        https://downloads.videolan.org/pub/videolan/dav1d/%{dav1d}/dav1d-%{dav1d}.tar.xz
Source6:        https://gitlab.freedesktop.org/emersion/libdisplay-info/-/releases/%{displayinfo}/downloads/libdisplay-info-%{displayinfo}.tar.xz
Source7:        https://github.com/FFmpeg/nv-codec-headers/releases/download/n%{nvcodec}/nv-codec-headers-%{nvcodec}.tar.gz
Source8:        https://github.com/LuaJIT/LuaJIT/archive/%{luajit}.tar.gz#/LuaJIT-%{luajit}.tar.gz
Source9:        https://www.freedesktop.org/software/uchardet/releases/uchardet-%{uchardet}.tar.xz
Source10:       https://github.com/mesonbuild/meson/releases/download/%{meson}/meson-%{meson}.tar.gz

BuildRequires:  gcc gcc-c++ cmake make nasm ninja-build pkgconf-pkg-config python3 python3-jinja2 clang-devel desktop-file-utils
BuildRequires:  bzip2-devel xz-devel zlib-devel gnutls-devel hwdata
BuildRequires:  fontconfig-devel freetype-devel fribidi-devel harfbuzz-devel
BuildRequires:  alsa-lib-devel pipewire-devel pulseaudio-libs-devel
BuildRequires:  libdrm-devel libva-devel mesa-libEGL-devel vulkan-headers
BuildRequires:  libxcb-devel libxkbcommon-devel libxkbcommon-x11-devel systemd-devel

# The client opens these at run time.
Requires:       libEGL.so.1()(64bit)
Requires:       libfontconfig.so.1()(64bit)
Requires:       libgbm.so.1()(64bit)
Requires:       libvulkan.so.1()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libwayland-egl.so.1()(64bit)

Provides:       bundled(dav1d) = %{dav1d}
Provides:       bundled(ffmpeg) = %{ffmpeg}
Provides:       bundled(libass) = %{libass}
Provides:       bundled(libdisplay-info) = %{displayinfo}
Provides:       bundled(libplacebo) = %{libplacebo}
Provides:       bundled(luajit)
Provides:       bundled(mpv) = %{mpv}
Provides:       bundled(uchardet) = %{uchardet}

%description
Plays the movies, shows and music of a Jellyfin server. Themes and plugins run
in the client, so they work with any server.

%prep
(cd %{_sourcedir} && sha256sum --check <<EOF
bcfebbfa2b65a6d88dc97ea18117831072373e38b5785a2afb874ed4df5070dd  mpv-%{mpv}.tar.gz
ca9648b3add91f598ae8fecdddc18d8e58adc210efff22fd14a3ed39664aa7da  ffmpeg-%{ffmpeg}.tar.xz
f9e62d3774a9c4cfd198ec3abaa88294aaade2e31c04d5ab02bcf4abc98b1df5  libplacebo-%{libplacebo}.tar.gz
2dca25c0e0c837ddf00b52011b3f82cac1e4ddd3ad018227806b0c2288864acc  libass-%{libass}.tar.xz
ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e  dav1d-%{dav1d}.tar.xz
43b180baa143e2035654759d84e2b2f5ee77d5fe817c423838c7fe59c0d68459  libdisplay-info-%{displayinfo}.tar.xz
52532ceade3d5c1af62624986f13cf01b63c910576b08c0c278756c5e4b41ad0  nv-codec-headers-%{nvcodec}.tar.gz
f3d3ac2702e8fac5e7db30d8ac8092e5180113f769d6f5ae0ac88d1f79c2ae9e  LuaJIT-%{luajit}.tar.gz
e97a60cfc00a1c147a674b097bb1422abd9fa78a2d9ce3f3fdcc2e78a34ac5f0  uchardet-%{uchardet}.tar.xz
698feae069cef3ecd4d7aaf281d7df359bdfcf555a9a1564383d3b913fa8a736  meson-%{meson}.tar.gz
EOF
)
%setup -q -a 1 -a 2 -a 3 -a 4 -a 5 -a 6 -a 7 -a 8 -a 9 -a 10

%build
media=$PWD/media
export PKG_CONFIG_PATH=$media/lib/pkgconfig
meson() { python3 meson-%{meson}/meson.py "$@"; }
library() {
    name=$1 && shift
    meson setup "$name/build" "$name" --prefix "$media" --libdir lib --buildtype release \
        --default-library static --auto-features disabled "$@"
    meson install -C "$name/build"
}
library dav1d-%{dav1d} -Denable_asm=true -Denable_tools=false -Denable_tests=false
library libdisplay-info-%{displayinfo}
library libass-%{libass} -Dfontconfig=enabled -Dasm=enabled
library libplacebo-%{libplacebo} -Ddovi=enabled -Ddemos=false
cmake -S uchardet-%{uchardet} -B uchardet-%{uchardet}/build -DCMAKE_INSTALL_PREFIX="$media" -DCMAKE_INSTALL_LIBDIR=lib \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_POSITION_INDEPENDENT_CODE=ON -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
    -DBUILD_BINARY=OFF -DBUILD_SHARED_LIBS=OFF
cmake --build uchardet-%{uchardet}/build --target install
make -C LuaJIT-%{luajit} install PREFIX="$media" BUILDMODE=static TARGET_CFLAGS=-fPIC %{?_smp_mflags}
make -C nv-codec-headers-%{nvcodec} install PREFIX="$media"
(
    cd ffmpeg-%{ffmpeg}
    ./configure --prefix="$media" --enable-pic --enable-gpl --disable-autodetect --disable-programs --disable-doc \
        --disable-avdevice --enable-bzlib --enable-gnutls --enable-iconv --enable-lzma --enable-zlib \
        --enable-libdav1d --enable-libdrm --enable-vaapi --enable-ffnvcodec --enable-cuvid --enable-nvdec
    make %{?_smp_mflags} install
)
sed -i 's/^\(Libs\|Requires\)\.private:/\1:/' "$media"/lib/pkgconfig/*.pc
export LDFLAGS="${LDFLAGS:-} -Wl,--exclude-libs,ALL -Wl,--push-state,--no-as-needed -lstdc++ -Wl,--pop-state"
meson setup mpv-%{mpv}/build mpv-%{mpv} --prefix "$media" --libdir lib --buildtype release -Db_lundef=true \
    --auto-features disabled -Dcplayer=false -Dbuild-date=false -Diconv=enabled -Dlua=luajit -Duchardet=enabled \
    -Dvector=enabled -Dzlib=enabled -Dalsa=enabled -Dpipewire=enabled -Dpulse=enabled -Ddrm=enabled -Degl=enabled \
    -Dplain-gl=enabled -Dvaapi=enabled -Dvaapi-drm=enabled -Dcuda-hwaccel=enabled -Dcuda-interop=enabled
meson install -C mpv-%{mpv}/build
cargo build --locked --release

%install
install -Dm755 target/release/%{name} %{buildroot}%{private}/%{name}
install -Dm755 media/lib/libmpv.so.2 %{buildroot}%{private}/libmpv.so.2
mkdir -p %{buildroot}%{_bindir}
ln -s ../%{_lib}/%{name}/%{name} %{buildroot}%{_bindir}/%{name}
install -Dm644 assets/kasafin.png %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/%{name}.png
install -Dm644 assets/kasafin.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/%{name}.svg
desktop-file-install --dir %{buildroot}%{_datadir}/applications installer/%{name}.desktop
install -Dm644 mpv-%{mpv}/LICENSE.GPL licenses/mpv-GPL-2.0
install -Dm644 ffmpeg-%{ffmpeg}/COPYING.LGPLv2.1 licenses/ffmpeg-LGPL-2.1
install -Dm644 libplacebo-%{libplacebo}/LICENSE licenses/libplacebo-LGPL-2.1
install -Dm644 libass-%{libass}/COPYING licenses/libass-ISC
install -Dm644 dav1d-%{dav1d}/COPYING licenses/dav1d-BSD-2-Clause
install -Dm644 libdisplay-info-%{displayinfo}/LICENSE licenses/libdisplay-info-MIT
install -Dm644 LuaJIT-%{luajit}/COPYRIGHT licenses/LuaJIT-MIT
install -Dm644 uchardet-%{uchardet}/COPYING licenses/uchardet-MPL-1.1

%check
export JELLYFIN_CLIENT_MPV=%{buildroot}%{private}/libmpv.so.2 JELLYFIN_CLIENT_DIR=$PWD/profile
cargo test --locked --release -p jfc-core software_frames -- --ignored

%files
%license LICENSE licenses/*
%{_bindir}/%{name}
%{private}
%{_datadir}/applications/%{name}.desktop
%{_datadir}/icons/hicolor/*/apps/%{name}.*
