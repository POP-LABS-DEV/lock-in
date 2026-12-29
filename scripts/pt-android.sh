#!/usr/bin/env bash
# Pin and build lyrebird (obfs4proxy) and snowflake-client.
#
# Android cannot exec a file the app downloads, so the phone builds are
# named libobfs4proxy.so and libsnowflake.so and installed under the app
# jniLibs directory. They land in nativeLibraryDir. Linux lockind keeps a
# directory path. `host DEST` writes obfs4proxy and snowflake-client there.
# This script does not run the transports, and the app does not download them.
#
# Tags:
#   lyrebird  lyrebird-0.8.1
#   snowflake v2.15.4
set -euo pipefail

LYREBIRD_TAG=lyrebird-0.8.1
SNOWFLAKE_TAG=v2.15.4
LYREBIRD_URL=https://gitlab.torproject.org/tpo/anti-censorship/pluggable-transports/lyrebird.git
SNOWFLAKE_URL=https://gitlab.torproject.org/tpo/anti-censorship/pluggable-transports/snowflake.git

root=$(cd "$(dirname "$0")/.." && pwd)
mode=${1:-android}
dest=${2:-}

src="$root/target/pt-src"
mkdir -p "$src"

fetch() {
    local url=$1 tag=$2 dir=$3
    if [[ ! -d "$dir/.git" ]]; then
        git clone --depth 1 --branch "$tag" "$url" "$dir"
    fi
    git -C "$dir" fetch --depth 1 origin "refs/tags/${tag}:refs/tags/${tag}"
    git -C "$dir" checkout --detach "$tag"
}

build_one() {
    local dir=$1 pkg=$2 out=$3 goos=$4 goarch=$5 cgo=$6
    local ldflags=${7:--s -w -buildid=}
    CGO_ENABLED="$cgo" GOOS="$goos" GOARCH="$goarch" \
        go build -C "$dir" -trimpath -ldflags="$ldflags" -o "$out" "$pkg"
}

android_cc() {
    local ndk=${ANDROID_NDK_HOME:-}
    if [[ -z "$ndk" && -n "${ANDROID_HOME:-}" && -d "$ANDROID_HOME/ndk" ]]; then
        ndk=$(find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1)
    fi
    if [[ -z "$ndk" && -d "$HOME/Android/Sdk/ndk" ]]; then
        ndk=$(find "$HOME/Android/Sdk/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -n 1)
    fi
    local cc="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android34-clang"
    if [[ ! -x "$cc" ]]; then
        echo "android clang not found (set ANDROID_NDK_HOME)" >&2
        exit 1
    fi
    echo "$cc"
}

fetch "$LYREBIRD_URL" "$LYREBIRD_TAG" "$src/lyrebird"
fetch "$SNOWFLAKE_URL" "$SNOWFLAKE_TAG" "$src/snowflake"

case "$mode" in
android)
    out="$root/app/apps/lockin/android/app/src/main/jniLibs/arm64-v8a"
    mkdir -p "$out"
    export CC
    CC=$(android_cc)
    export CXX="${CC}++"
    # CGO_ENABLED=0 fails to link lyrebird (invalid reference to net.zoneCache).
    # anet's Android file linknames net.zoneCache, which Go 1.23+ rejects
    # unless the linker check is off.
    ldflags='-s -w -buildid= -checklinkname=0'
    build_one "$src/lyrebird" ./cmd/lyrebird "$out/libobfs4proxy.so" android arm64 1 "$ldflags"
    build_one "$src/snowflake" ./client "$out/libsnowflake.so" android arm64 1 "$ldflags"
    ;;
host)
    if [[ -z "$dest" ]]; then
        echo "usage: $0 host DEST" >&2
        exit 2
    fi
    mkdir -p "$dest"
    build_one "$src/lyrebird" ./cmd/lyrebird "$dest/obfs4proxy" linux amd64 0
    build_one "$src/snowflake" ./client "$dest/snowflake-client" linux amd64 0
    ;;
*)
    echo "usage: $0 [android | host DEST]" >&2
    exit 2
    ;;
esac
