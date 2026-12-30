#!/bin/sh
# Run inside an isolated D-Bus session and Xvfb. No agent accounts are needed.
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
cd "$here/../dist/linux"
sha256sum -c SHA256SUMS
machine=$(uname -m)
set -- ./Mecode_*_"$machine".AppImage
image=$1
set -- ./mecode-server-*-"$machine"
server=$1
chmod +x "$image" "$server"
work=$(mktemp -d)
pid=
cleanup() {
    status=$?
    if [ -n "$pid" ]; then
        kill "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    fi
    if [ "$status" -ne 0 ] && [ -s "$work/window" ]; then
        # Without this the check only says that the process is gone.
        echo "--- output of the window (exit status $status)"
        tail -n 80 "$work/window"
    fi
    rm -rf "$work"
}
trap cleanup EXIT
export HOME="$work" TMPDIR="$work" GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1

# A stand-in for Claude Code: answers like the real one and records the libraries it was given.
mkdir -p "$work/.local/bin" "$work/project"
cat > "$work/.local/bin/claude" <<'CLAUDE'
#!/bin/sh
printf %s "${LD_LIBRARY_PATH-none}" > "$HOME/libraries"
case " $* " in *" --version "*) echo "2.1.356 (Claude Code)"; exit 0 ;; esac
answer() {
    echo '{"type":"system","subtype":"init","session_id":"s"}'
    echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Linux answers"}]}}'
    echo '{"type":"result","subtype":"success","is_error":false,"result":"Linux answers","session_id":"s"}'
}
case " $* " in
    *" --input-format "*) while IFS= read -r line; do case "$line" in *'"type":"user"'*) answer ;; esac; done ;;
    *) cat >/dev/null; answer ;;
esac
CLAUDE
chmod 755 "$work/.local/bin/claude"

PATH="$work/.local/bin:$PATH" "$server" --no-open --port 0 --data-dir "$work/server" > "$work/log" 2>&1 &
pid=$!
for i in $(seq 1 50); do
    kill -0 "$pid"
    grep -q '^Mecode: http' "$work/log" && break
    sleep 0.2
done
# The link holds a temporary key. It goes to the check through a file, never to the output.
python3 "$here/smoke_agent.py" "$work/log" "$work/project"
kill -INT "$pid"
wait "$pid"
pid=

"$image" --appimage-extract-and-run --browser --help | grep -q -- '--no-open'
rm -f "$work/libraries"
"$image" --appimage-extract-and-run --data-dir "$work/desktop" > "$work/window" 2>&1 &
pid=$!
timeout 60 xdotool search --sync --onlyvisible --name '^Mecode$' >/dev/null
sleep 5
kill -0 "$pid"
web=$(pgrep -n -f '/WebKitWebProcess ')
grep -q '/tmp/mecode\.[^/]*/libwebkit2gtk-4\.1\.so\.0' "/proc/$web/maps"
grep -q '/usr/lib/webkit/libjavascriptcoregtk-4\.1\.so' "/proc/$web/maps"
# The window asks installed agents for their version. They must not inherit its libraries.
for i in $(seq 1 100); do
    [ -s "$work/libraries" ] && break
    sleep 0.2
done
test "$(cat "$work/libraries")" = none
echo "window, server and agent work on $(. /etc/os-release && echo "$PRETTY_NAME") $machine"
