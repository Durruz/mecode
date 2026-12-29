#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ "$(uname -sm)" != "Linux x86_64" ]; then
    echo "Build the desktop on Linux x86_64." >&2
    exit 1
fi
version=$(python3 -c 'import json; print(json.load(open("desktop/tauri.conf.json"))["version"])')
out="$PWD/dist/linux"
mkdir -p "$out"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target/linux}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL --retry 3 -H 'Accept: application/octet-stream' \
    https://api.github.com/repos/AppImage/type2-runtime/releases/assets/657374641 -o "$work/runtime"
# Pin the same whisper.cpp revision as the Windows speech engine.
curl -fsSL --retry 3 https://codeload.github.com/ggml-org/whisper.cpp/tar.gz/refs/tags/b5907 -o "$work/whisper.tar.gz"
printf '%s  %s\n' 6896da37782405144d9c26160d51bac9eca265dfe6b15c744b25342aa46fd56b "$work/whisper.tar.gz" | sha256sum -c -
tar -xzf "$work/whisper.tar.gz" -C "$work"
cmake -S "$work/whisper.cpp-b5907" -B "$work/whisper" -DCMAKE_BUILD_TYPE=Release \
    -DBUILD_SHARED_LIBS=OFF -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF -DGGML_SSE42=OFF \
    -DGGML_AVX=OFF -DGGML_AVX2=OFF -DGGML_FMA=OFF -DGGML_F16C=OFF \
    -DWHISPER_CURL=OFF -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF
cmake --build "$work/whisper" --target whisper-cli -j 3
export CARGO_PROFILE_RELEASE_STRIP=symbols
cargo build -q --locked --release --manifest-path desktop/Cargo.toml
CC_x86_64_unknown_linux_musl=musl-gcc cargo build -q --locked --release \
    --target x86_64-unknown-linux-musl -p mecode-server --bin mecode
server="mecode-server-${version}-x86_64"
image="Mecode_${version}_x86_64.AppImage"
cp "$CARGO_TARGET_DIR/x86_64-unknown-linux-musl/release/mecode" "$out/$server"
sh linux/package.sh "$CARGO_TARGET_DIR/release/mecode" "$out/$server" "$work/runtime" "$out/$image" \
    "$work/whisper/bin/whisper-cli" "$work/whisper.cpp-b5907/LICENSE"
(cd "$out" && sha256sum "$image" "$server" > SHA256SUMS)
