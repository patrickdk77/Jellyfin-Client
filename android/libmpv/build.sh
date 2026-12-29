#!/bin/bash
# Builds libmpv.so with the command sub-image and libavfilter.so with the filters of night mode and deinterlacing for
# the given ABIs, into android/build/native. The other FFmpeg libraries stay those of the package in build.gradle, so
# the versions here have to match it.
set -euo pipefail

mpv=0.42.0
ffmpeg=9.0.2
package=1.1.0

here=$(cd "$(dirname "$0")" && pwd)
top=$here/../build/libmpv
ndk=${ANDROID_NDK_HOME:?}/toolchains/llvm/prebuilt/linux-x86_64/bin
jobs=${JOBS:-$(nproc)}
mkdir -p "$top/sources" "$top/bin"
top=$(cd "$top" && pwd)

fetch() {
    local file=$top/sources/$1
    if [[ ! -f $file ]]; then
        echo "Downloading $2"
        if ! curl -fsSL --retry 5 --retry-all-errors --remove-on-error -o "$file" "$2"; then
            [[ -n ${4:-} ]] || return 1
            echo "Downloading $4"
            curl -fsSL --retry 3 --remove-on-error -o "$file" "$4"
        fi
    fi
    echo "$3  $file" | sha256sum --check --quiet
}
github=https://github.com
fetch ffmpeg.tar.xz https://ffmpeg.org/releases/ffmpeg-$ffmpeg.tar.xz 8c3850283eb25fa026482078a04051e0be17347b09ef81a0849bec15a96e002e
fetch mpv.tar.gz $github/mpv-player/mpv/archive/refs/tags/v$mpv.tar.gz bcfebbfa2b65a6d88dc97ea18117831072373e38b5785a2afb874ed4df5070dd
fetch package.aar https://repo1.maven.org/maven2/dev/jdtech/mpv/libmpv/$package/libmpv-$package.aar 20fd972e70d8e73bf8900d911f3ae0eeae354606baeb0fe58caa1a6380e196aa
fetch meson.tar.gz $github/mesonbuild/meson/releases/download/1.11.2/meson-1.11.2.tar.gz 698feae069cef3ecd4d7aaf281d7df359bdfcf555a9a1564383d3b913fa8a736
fetch mbedtls.tar.bz2 $github/Mbed-TLS/mbedtls/releases/download/mbedtls-3.6.7/mbedtls-3.6.7.tar.bz2 a7e8bcbec0e6f761b4af24f25677626b35f762f68eef79c08677a363212d11f6
fetch curl.tar.gz https://curl.se/download/curl-8.23.0.tar.gz e3de77cfa6367083c776a26647fc9f633b538c06c3baa73d931a252ac8f72b49
fetch lua.tar.gz https://www.lua.org/ftp/lua-5.2.4.tar.gz b9e2e4aad6789b3b63a056d442f7b39f0ecfca3ae0f1fc0ae4e9614401b69f4b
fetch libxml2.tar.xz https://download.gnome.org/sources/libxml2/2.15/libxml2-2.15.4.tar.xz 98087fd181d9070724f3fbc65c7377db03038eb92bd882374daff44940138821
fetch freetype.tar.xz https://download-mirror.savannah.gnu.org/releases/freetype/freetype-2.15.0.tar.xz 93cd47eb719c325107f2d3cf087d06299e944c3b48a40b55537302304dea1dd5 \
    https://distfiles.macports.org/freetype/freetype-2.15.0.tar.xz
fetch fribidi.tar.xz $github/fribidi/fribidi/releases/download/v1.0.18/fribidi-1.0.18.tar.xz 1de5e8073d035388b71d0b2d452b1da1f8caeea8a7702997b401fe1b6250727f
fetch harfbuzz.tar.xz $github/harfbuzz/harfbuzz/releases/download/15.1.0/harfbuzz-15.1.0.tar.xz 0fc7c565443a5f4be7da65ac5ee5bd737d9b158dc908708b7689a0a5796b0c8d
fetch fontconfig.tar.xz https://gitlab.freedesktop.org/api/v4/projects/890/packages/generic/fontconfig/2.18.3/fontconfig-2.18.3.tar.xz 4f7b554a38cdf78c033f666c8871f3749e14a094f65a07f630c91ed0b43d35e3
fetch libunibreak.tar.gz $github/adah1972/libunibreak/releases/download/libunibreak_8_0/libunibreak-8.0.tar.gz 9c4fad6e517338a098373acc9f35579ae2c325e6446666fb9ac2666ba15ceba4
fetch libass.tar.xz $github/libass/libass/releases/download/0.17.5/libass-0.17.5.tar.xz 2dca25c0e0c837ddf00b52011b3f82cac1e4ddd3ad018227806b0c2288864acc
fetch libplacebo.tar.gz $github/haasn/libplacebo/archive/refs/tags/v7.387.0.tar.gz f9e62d3774a9c4cfd198ec3abaa88294aaade2e31c04d5ab02bcf4abc98b1df5
fetch glad.tar.gz $github/Dav1dde/glad/archive/refs/tags/v2.0.8.tar.gz 44f06f9195427c7017f5028d0894f57eb216b0a8f7c4eda7ce883732aeb2d0fc
fetch fast_float.tar.gz $github/fastfloat/fast_float/archive/97b54ca9e75f5303507699d27c6b4f4efe4641a1.tar.gz 2b132274539286e41f37857cac22aa8441d21bd86d55de825a3342b149f66801

printf '#!/bin/sh\nexec python3 "%s/sources/meson/meson.py" "$@"\n' "$top" > "$top/bin/meson"
chmod +x "$top/bin/meson"
mkdir -p "$top/sources/meson"
tar xf "$top/sources/meson.tar.gz" -C "$top/sources/meson" --strip-components 1
export PATH=$top/bin:$ndk:$PATH AR=llvm-ar RANLIB=llvm-ranlib
export LDFLAGS="-Wl,-O1,--icf=safe -Wl,-z,max-page-size=16384"

for abi in "$@"; do
    case $abi in
        arm64-v8a) host=aarch64-linux-android clang=$host ;;
        armeabi-v7a) host=arm-linux-androideabi clang=armv7a-linux-androideabi ;;
        x86_64) host=x86_64-linux-android clang=$host ;;
        *) echo "Unknown ABI $abi" >&2 && exit 1 ;;
    esac
    prefix=$top/$abi/prefix
    rm -rf "${top:?}/$abi"
    mkdir -p "$prefix/lib/pkgconfig"
    ln -s . "$prefix/usr"
    ln -s . "$prefix/local"
    export PKG_CONFIG_SYSROOT_DIR=$prefix PKG_CONFIG_LIBDIR=$prefix/lib/pkgconfig
    cat > "$top/$abi/cross.txt" <<EOF
[built-in options]
buildtype = 'release'
default_library = 'static'
wrap_mode = 'nodownload'
[binaries]
c = '${clang}26-clang'
cpp = '${clang}26-clang++'
ar = 'llvm-ar'
nm = 'llvm-nm'
strip = 'llvm-strip'
pkg-config = 'pkg-config'
[host_machine]
system = 'android'
cpu_family = '${host%%-*}'
cpu = '${clang%%-*}'
endian = 'little'
EOF

    unpack() {
        mkdir -p "$top/$abi/$1"
        tar xf "$top/sources/$1".tar.* -C "$top/$abi/$1" --strip-components 1
        cd "$top/$abi/$1"
    }
    with_meson() {
        unpack "$1"
        meson setup build --cross-file "$top/$abi/cross.txt" "${@:2}"
        ninja -C build -j "$jobs"
        DESTDIR=$prefix ninja -C build install
    }
    with_configure() {
        unpack "$1"
        mkdir build
        cd build
        CC=${clang}26-clang CXX=${clang}26-clang++ ../configure --host="$host" --enable-static --disable-shared "${@:2}"
        make -j "$jobs"
        make DESTDIR="$prefix" install
    }

    with_meson libxml2 -Dminimum=true -D{push,reader,sax1,iso8859x,pattern}=enabled
    with_meson freetype
    with_meson fribidi -D{tests,docs}=false
    with_meson harfbuzz -D{tests,docs,raster,vector,gpu,subset}=disabled
    with_meson fontconfig -D{tests,doc,tools,nls}=disabled -Dxml-backend=libxml2
    with_configure libunibreak --with-pic
    with_configure libass --with-pic --enable-libunibreak --enable-fontconfig

    for part in glad fast_float; do
        mkdir -p "$top/$abi/libplacebo/3rdparty/$part"
        tar xf "$top/sources/$part.tar.gz" -C "$top/$abi/libplacebo/3rdparty/$part" --strip-components 1
    done
    with_meson libplacebo -Dvulkan=disabled -Ddemos=false
    sed -i '/^Libs:/ s/$/ -lc++/' "$prefix/lib/pkgconfig/libplacebo.pc"

    unpack mbedtls
    # /dev/random blocks for minutes on old kernels.
    ./scripts/config.py set MBEDTLS_PLATFORM_DEV_RANDOM '"/dev/urandom"'
    make CC="${clang}26-clang" -j "$jobs" no_test
    make DESTDIR="$prefix" install
    with_configure curl --with-mbedtls="$prefix" --without-{libpsl,brotli,zstd} \
        --disable-{debug,manual,docs,ares,unix-sockets,doh,rtsp,dict,telnet,tftp,pop3,imap,smtp,gopher,mqtt,ntlm,ipfs,ldap,websockets}

    unpack lua
    # localeconv has no decimal point here.
    make CC="${clang}26-clang" AR="llvm-ar rc" RANLIB=llvm-ranlib PLAT=linux LUA_T= LUAC_T= -j "$jobs" \
        MYCFLAGS="-fPIC -Dgetlocaledecpoint\(\)=\(\'.\'\)"
    make INSTALL_TOP="$prefix" TO_BIN=/dev/null install
    printf 'Name: Lua\nDescription: Lua\nVersion: 5.2.4\nLibs: -L/lib -llua\nCflags: -I/include\n' \
        > "$prefix/lib/pkgconfig/lua.pc"

    unpack ffmpeg
    printf '#define AV_HAVE_BIGENDIAN 0\n#define AV_HAVE_FAST_UNALIGNED 1\n' > libavutil/avconfig.h
    echo "#define FFMPEG_VERSION \"n$ffmpeg\"" > libavutil/ffversion.h
    unzip -q -o "$top/sources/package.aar" "jni/$abi/*" -d "$top/$abi/package"
    for library in avcodec avdevice avfilter avformat avutil swresample swscale; do
        mkdir -p "$prefix/include/lib$library"
        cp "lib$library"/*.h "$prefix/include/lib$library"
        cp "$top/$abi/package/jni/$abi/lib$library.so" "$prefix/lib"
        version=$(cat "lib$library"/version*.h | sed -nE 's/^#define LIB[A-Z]+_VERSION_(MAJOR|MINOR|MICRO) +([0-9]+).*/\1 \2/p' |
            sort -k 1,1 | awk '{v[$1] = $2} END {print v["MAJOR"] "." v["MINOR"] "." v["MICRO"]}')
        printf 'Name: lib%s\nDescription: FFmpeg\nVersion: %s\nLibs: -L/lib -l%s\nCflags: -I/include\n' \
            "$library" "$version" "$library" > "$prefix/lib/pkgconfig/lib$library.pc"
    done

    unpack mpv
    patch -p1 < "$here/sub-image.patch"
    meson setup build --cross-file "$top/$abi/cross.txt" --default-library shared -Dlibmpv=true -Dcplayer=false \
        -D{lua,libcurl}=enabled -D{iconv,manpage-build}=disabled
    ninja -C build -j "$jobs"
    mkdir -p "$here/../build/native/$abi"
    llvm-strip --strip-unneeded -o "$here/../build/native/$abi/libmpv.so" build/libmpv.so

    # The package has no audio filters at all, and none against the lines of an interlaced video.
    mkdir "$top/$abi/avfilter"
    tar xf "$top/sources/ffmpeg.tar.xz" -C "$top/$abi/avfilter" --strip-components 1
    cd "$top/$abi/avfilter"
    ./configure --target-os=android --enable-cross-compile --arch="${clang%%-*}" --cc="${clang}26-clang" \
        --cxx="${clang}26-clang++" --nm=llvm-nm --ar=llvm-ar --ranlib=llvm-ranlib --strip=llvm-strip \
        --enable-{shared,gpl,version3} --disable-{static,autodetect,everything,programs,doc,avcodec,avformat,avdevice} \
        --enable-filter=aresample,acompressor,alimiter,bwdif,scale
    make -j "$jobs" libavfilter/libavfilter.so
    llvm-strip --strip-unneeded -o "$here/../build/native/$abi/libavfilter.so" libavfilter/libavfilter.so
done
