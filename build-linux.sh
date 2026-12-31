#!/bin/sh
set -eu
cd "$(dirname "$0")"
machine=$(uname -m)
case "$(uname -s) $machine" in
    "Linux x86_64" | "Linux aarch64") ;;
    *) echo "Build the desktop on Linux x86_64 or aarch64." >&2; exit 1 ;;
esac
version=$(python3 -c 'import json; print(json.load(open("desktop/tauri.conf.json"))["version"])')
out="$PWD/dist/linux"
mkdir -p "$out"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target/linux}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL --retry 3 "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$machine" -o "$work/runtime"
# Pin the same whisper.cpp revision as the Windows speech engine.
curl -fsSL --retry 3 https://codeload.github.com/ggml-org/whisper.cpp/tar.gz/refs/tags/b5907 -o "$work/whisper.tar.gz"
printf '%s  %s\n' 6896da37782405144d9c26160d51bac9eca265dfe6b15c744b25342aa46fd56b "$work/whisper.tar.gz" | sha256sum -c -
tar -xzf "$work/whisper.tar.gz" -C "$work"
# AVX2 makes recognition several times faster, but the program must start on older processors too.
# Mecode takes the fast build when the processor allows it (desktop/src/speech.rs).
whisper() {
    cmake -S "$work/whisper.cpp-b5907" -B "$work/whisper$1" -DCMAKE_BUILD_TYPE=Release \
        -DBUILD_SHARED_LIBS=OFF -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF -DGGML_SSE42="$2" \
        -DGGML_AVX="$2" -DGGML_AVX2="$2" -DGGML_BMI2="$2" -DGGML_FMA="$2" -DGGML_F16C="$2" \
        -DWHISPER_CURL=OFF -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF
    cmake --build "$work/whisper$1" --target whisper-cli -j 3
    "$work/whisper$1/bin/whisper-cli" --help >/dev/null 2>&1
}
whisper "" OFF
fast=
if [ "$machine" = x86_64 ]; then
    whisper -avx2 ON
    fast="$work/whisper-avx2/bin/whisper-cli"
fi
export CARGO_PROFILE_RELEASE_STRIP=symbols
cargo build -q --locked --release --manifest-path desktop/Cargo.toml
export "CC_${machine}_unknown_linux_musl=musl-gcc"
cargo build -q --locked --release --target "$machine-unknown-linux-musl" -p mecode-server --bin mecode
server="mecode-server-${version}-$machine"
image="Mecode_${version}_$machine.AppImage"
cp "$CARGO_TARGET_DIR/$machine-unknown-linux-musl/release/mecode" "$out/$server"
sh linux/package.sh "$CARGO_TARGET_DIR/release/mecode" "$out/$server" "$work/runtime" "$out/$image" \
    "$work/whisper/bin/whisper-cli" "$work/whisper.cpp-b5907/LICENSE" "$fast"
(cd "$out" && sha256sum "$image" "$server" > SHA256SUMS)
