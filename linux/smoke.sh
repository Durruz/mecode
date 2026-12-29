#!/bin/sh
# Run inside an isolated D-Bus session and Xvfb. No agent accounts are needed.
set -eu
cd "$(dirname "$0")/../dist/linux"
sha256sum -c SHA256SUMS
set -- ./Mecode_*_x86_64.AppImage
image=$1
set -- ./mecode-server-*-x86_64
server=$1
chmod +x "$image" "$server"
work=$(mktemp -d)
pid=
cleanup() {
    if [ -n "$pid" ]; then
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    fi
    rm -rf "$work"
}
trap cleanup EXIT
export HOME="$work" TMPDIR="$work" GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1
"$server" --no-open --port 0 --data-dir "$work/server" > "$work/log" 2>&1 &
pid=$!
for i in $(seq 1 50); do
    kill -0 "$pid"
    # Keep the fragment containing the temporary key out of the test output.
    url=$(sed -n 's|^Mecode: \(http://127\.0\.0\.1:[0-9]*\).*|\1/|p' "$work/log")
    [ -n "$url" ] && break
    sleep 0.2
done
curl -fsS "$url" -o "$work/page"
grep -qi mecode "$work/page"
kill -INT "$pid"
wait "$pid"
pid=
"$image" --appimage-extract-and-run --browser --help | grep -q -- '--no-open'
"$image" --appimage-extract-and-run --data-dir "$work/desktop" > "$work/window" 2>&1 &
pid=$!
timeout 45 xdotool search --sync --onlyvisible --name '^Mecode$' >/dev/null
sleep 3
kill -0 "$pid"
web=$(pgrep -n -f '/WebKitWebProcess ')
grep -q '/tmp/mecode\.[^/]*/libwebkit2gtk-4\.1\.so\.0' "/proc/$web/maps"
grep -q '/usr/lib/webkit/libjavascriptcoregtk-4\.1\.so' "/proc/$web/maps"
