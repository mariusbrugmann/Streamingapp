#!/bin/bash
# Builds libmpv-2.dll for 64-bit Windows on Ubuntu 24.04, from exactly the sources in sources.txt.
#
#   build.sh fetch   gets the sources, checks them and packs them into mpv-source.tar.xz
#   build.sh build   unpacks that archive and builds from it, without using the network
#   build.sh build <part>   goes on at that part after a failed build
#
# Works in the current folder. Based on ci/build-mingw64.sh from mpv, with fewer parts: no
# scripts, no Vulkan, no curl, and everything in one file.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$PWD
target=x86_64-w64-mingw32
# Lets the same sources give the same archive.
date='2026-12-25 00:00:00Z'

fetch() {
    rm -rf mpv-source
    mkdir -p mpv-source/sources
    cp "$here/sources.txt" "$here/build.sh" mpv-source/
    local kind folder address sum _
    while read -r kind folder address sum _; do
        [[ -z $kind || $kind == '#'* ]] && continue
        echo "$folder"
        local to=mpv-source/sources/$folder
        mkdir -p "$to"
        case $kind in
        git)
            git -C "$to" init -q
            # A commit's name is made from its content, so this is a check too.
            git -C "$to" fetch -q --depth 1 "$address" "$sum"
            git -C "$to" -c advice.detachedHead=false checkout -q FETCH_HEAD
            [[ $(git -C "$to" rev-parse HEAD) == "$sum" ]]
            rm -rf "$to/.git"
            ;;
        file)
            curl -fsSL --retry 3 "$address" -o archive.tmp
            echo "$sum  archive.tmp" | sha256sum --check --quiet
            tar -xaf archive.tmp -C "$to" --strip-components 1
            rm archive.tmp
            ;;
        *) echo "Unknown kind: $kind" >&2; exit 1 ;;
        esac
    done < <(sort -k2,2 "$here/sources.txt")
    tar --sort=name --mtime="$date" --owner=0 --group=0 --numeric-owner \
        -cf - mpv-source | xz -T0 -6 > mpv-source.tar.xz
    rm -rf mpv-source
}

build() {
    local from=${1:-}
    if [[ -z $from ]]; then
        rm -rf mpv-source prefix libmpv
        tar -xf mpv-source.tar.xz
    fi
    mkdir -p prefix/lib/pkgconfig prefix/include libmpv
    src=$work/mpv-source/sources
    prefix=$work/prefix

    # Not from this computer, only what was built here.
    export PKG_CONFIG_LIBDIR=$prefix/lib/pkgconfig PKG_CONFIG_PATH=
    export CFLAGS="-O2 -pipe -I$prefix/include" CXXFLAGS="-O2 -pipe -I$prefix/include"
    export LDFLAGS="-static -L$prefix/lib"
    export SOURCE_DATE_EPOCH
    SOURCE_DATE_EPOCH=$(date -d "$date" +%s)

    cat > prefix/cross.ini <<EOF
[built-in options]
buildtype = 'release'
wrap_mode = 'nodownload'
default_library = 'static'
prefer_static = true
prefix = '$prefix'
libdir = 'lib'
[binaries]
# Meson looks for libiconv only where the compiler itself does.
c = ['$target-gcc-posix', '-B$prefix/lib/']
cpp = ['$target-g++-posix', '-B$prefix/lib/']
ar = '$target-gcc-ar-posix'
nm = '$target-nm'
strip = '$target-strip'
windres = '$target-windres'
dlltool = '$target-dlltool'
pkg-config = 'pkg-config'
nasm = 'nasm'
[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
EOF
    local step
    for step in libiconv zlib_ng uchardet nv_headers amf_headers dav1d lcms2 spirv_cross shaderc \
        freetype fribidi harfbuzz libass ffmpeg libplacebo mpv; do
        [[ $from == "$step" ]] && from=
        [[ -n $from ]] && continue
        echo "::group::$step"
        rm -rf "$src/${step//_/-}/out"
        (cd "$src" && "build_$step")
        echo "::endgroup::"
    done
    finish
}

with_meson() {
    local folder=$1
    shift
    meson setup "$folder/out" "$folder" --cross-file "$prefix/cross.ini" "$@"
    meson install -C "$folder/out"
}

with_cmake() {
    local folder=$1
    shift
    cmake -S "$folder" -B "$folder/out" -G Ninja -Wno-dev \
        -DCMAKE_SYSTEM_NAME=Windows -DCMAKE_SYSTEM_PROCESSOR=x86_64 \
        -DCMAKE_C_COMPILER=$target-gcc-posix -DCMAKE_CXX_COMPILER=$target-g++-posix \
        -DCMAKE_ASM_COMPILER=$target-gcc-posix -DCMAKE_RC_COMPILER=$target-windres \
        -DCMAKE_FIND_ROOT_PATH="$prefix" -DCMAKE_FIND_ROOT_PATH_MODE_PROGRAM=NEVER \
        -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$prefix" -DCMAKE_INSTALL_LIBDIR=lib \
        -DCMAKE_POLICY_VERSION_MINIMUM=3.5 -DBUILD_SHARED_LIBS=OFF "$@"
    cmake --build "$folder/out"
    cmake --install "$folder/out"
}

build_libiconv() {
    cd libiconv
    ./configure --host=$target --prefix="$prefix" --enable-static --disable-shared --disable-nls \
        CC=$target-gcc-posix
    make -j"$(nproc)"
    make install
}

build_zlib_ng() {
    with_cmake zlib-ng -DZLIB_COMPAT=ON -DBUILD_TESTING=OFF -DWITH_GTEST=OFF
    # Others look for it under its usual name.
    [[ -e $prefix/lib/libz.a ]] || cp "$prefix"/lib/libz*.a "$prefix/lib/libz.a"
}

build_uchardet() {
    with_cmake uchardet -DBUILD_BINARY=OFF -DBUILD_STATIC=ON
}

build_nv_headers() {
    make -C nv-codec-headers PREFIX="$prefix" install
}

build_amf_headers() {
    cp -r amf-headers/AMF "$prefix/include/"
}

build_dav1d() {
    with_meson dav1d -Denable_tools=false -Denable_tests=false
}

build_lcms2() {
    with_meson lcms2 -Dtests=disabled -Dutils=false
}

build_spirv_cross() {
    # mpv asks for the shared one by name; this is the same code.
    with_cmake spirv-cross -DSPIRV_CROSS_SHARED=OFF -DSPIRV_CROSS_STATIC=ON -DSPIRV_CROSS_CLI=OFF \
        -DSPIRV_CROSS_ENABLE_TESTS=OFF
    cat > "$prefix/lib/pkgconfig/spirv-cross-c-shared.pc" <<EOF
Name: spirv-cross-c-shared
Description: Reads and translates shaders
Version: 0.68.0
Libs: -L$prefix/lib -lspirv-cross-c -lspirv-cross-hlsl -lspirv-cross-msl -lspirv-cross-cpp -lspirv-cross-reflect -lspirv-cross-glsl -lspirv-cross-util -lspirv-cross-core -lstdc++
Cflags: -I$prefix/include/spirv_cross
EOF
}

build_shaderc() {
    with_cmake shaderc -DSHADERC_SKIP_TESTS=ON -DSHADERC_SKIP_EXAMPLES=ON \
        -DSHADERC_SKIP_COPYRIGHT_CHECK=ON -DSPIRV_SKIP_EXECUTABLES=ON -DENABLE_GLSLANG_BINARIES=OFF
    # The description of the shared one names a file that is not built.
    sed 's/-lshaderc_combined.*/-lshaderc_combined -lstdc++/' \
        "$prefix/lib/pkgconfig/shaderc_combined.pc" > "$prefix/lib/pkgconfig/shaderc.pc"
}

build_freetype() {
    with_meson freetype -Dharfbuzz=disabled -Dpng=disabled -Dbzip2=disabled -Dbrotli=disabled \
        -Dzlib=system
}

build_fribidi() {
    with_meson fribidi -Dtests=false -Ddocs=false -Dbin=false
}

build_harfbuzz() {
    with_meson harfbuzz -Dtests=disabled -Ddocs=disabled -Dutilities=disabled -Dglib=disabled \
        -Dcairo=disabled -Dicu=disabled -Dfreetype=enabled
}

build_libass() {
    with_meson libass -Dfontconfig=disabled -Ddirectwrite=enabled -Dasm=enabled
}

build_ffmpeg() {
    cd ffmpeg
    ./configure --prefix="$prefix" --target-os=mingw32 --arch=x86_64 --enable-cross-compile \
        --cross-prefix=$target- --cc=$target-gcc-posix --cxx=$target-g++-posix \
        --ar=$target-gcc-ar-posix --pkg-config=pkg-config --pkg-config-flags=--static \
        --enable-static --disable-shared --enable-gpl --enable-version3 \
        --disable-doc --disable-programs --disable-debug \
        --disable-encoders --disable-muxers --enable-muxer=spdif --enable-encoder=mjpeg,png \
        --enable-libdav1d --enable-zlib --enable-iconv --enable-schannel \
        --enable-d3d11va --enable-dxva2 --enable-nvdec --enable-cuvid --enable-amf
    make -j"$(nproc)"
    make install
}

build_libplacebo() {
    with_meson libplacebo -Ddemos=false -Dtests=false -Dvulkan=disabled -Dopengl=enabled \
        -Dd3d11=enabled -Dlcms=enabled -Dshaderc=enabled -Dglslang=disabled -Dlibdovi=disabled \
        -Dxxhash=disabled
}

build_mpv() {
    local version
    version=$(awk '$2 == "mpv" { print $5 }' ../sources.txt)
    # It would ask git, and there is none in the archive.
    echo "${version#v}" > mpv/MPV_VERSION
    with_meson mpv --default-library=shared -Dlibmpv=true -Dcplayer=false -Dtests=false \
        -Dgpl=true -Dbuild-date=false -Dmanpage-build=disabled -Dhtml-build=disabled \
        -Dlua=disabled -Djavascript=disabled -Dlibcurl=disabled -Dsubrandr=disabled \
        -Dvulkan=disabled -Dd3d11=enabled -Dshaderc=enabled -Dspirv-cross=enabled \
        -Diconv=enabled -Duchardet=enabled -Dlcms2=enabled -Dzlib=enabled
}

finish() {
    local dll=$prefix/bin/libmpv-2.dll
    $target-strip --strip-unneeded "$dll"
    cp "$dll" libmpv/
    cp mpv-source/sources.txt libmpv/
    {
        echo "# How this libmpv was built"
        echo
        $target-gcc-posix --version | head -1
        meson --version | sed 's/^/meson /'
        echo
        sha256sum mpv-source.tar.xz libmpv/libmpv-2.dll
        echo
        grep '^FFMPEG_CONFIGURATION' mpv-source/sources/ffmpeg/ffbuild/config.mak
    } > libmpv/build-details.md

    # What films usually need. Without one of these, mpv would play on without sound or text.
    local part
    for part in H264 HEVC AV1 LIBDAV1D VP9 VP8 MPEG2VIDEO MPEG4 VC1 AAC AC3 EAC3 DCA TRUEHD FLAC \
        OPUS VORBIS MP3 PCM_S16LE PGSSUB DVDSUB ASS SRT MOVTEXT WEBVTT; do
        grep -q "^#define CONFIG_${part}_DECODER 1$" mpv-source/sources/ffmpeg/config_components.h \
            || { echo "No decoder for $part" >&2; exit 1; }
    done
    for part in HTTP HTTPS TLS TCP CRYPTO FILE; do
        grep -q "^#define CONFIG_${part}_PROTOCOL 1$" mpv-source/sources/ffmpeg/config_components.h \
            || { echo "No protocol $part" >&2; exit 1; }
    done

    local needs
    needs=$($target-objdump -p "$dll" | sed -n 's/^\s*DLL Name: //p' | sort -fu)
    echo "$needs"
    # Everything else must be inside. These are parts of Windows.
    if grep -viE '^(api-ms-win-.*|(advapi32|avicap32|avrt|bcrypt|crypt32|cryptbase|d3d11|d3d9|d3dcompiler_47|dwmapi|dwrite|dxgi|gdi32|imm32|kernel32|mfplat|msvcrt|ncrypt|ntdll|ole32|oleaut32|opengl32|propsys|psapi|rpcrt4|runtimeobject|secur32|setupapi|shcore|shell32|shlwapi|user32|userenv|usp10|uuid|uxtheme|version|winmm|ws2_32)\.dll)$' <<< "$needs"; then
        echo "These files are neither inside the DLL nor a part of Windows." >&2
        exit 1
    fi
    $target-objdump -p "$dll" | grep mpv_create
}

case ${1:-} in
fetch | build) "$@" ;;
*) sed -n '2,7p' "$0"; exit 1 ;;
esac
