#!/bin/sh
# Run from the repository root with the desktop, server, runtime and output paths.
set -eu
desktop=$1
server=$2
runtime=$3
output=$4
case "$(uname -m)" in
    x86_64) digest=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
    aarch64) digest=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
esac
printf '%s  %s\n' "$digest" "$runtime" | sha256sum -c -

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/Mecode.AppDir"
share="$app/usr/share"
libs="$app/usr/lib/mecode"
mkdir -p "$app/usr/bin" "$libs" "$share/applications" "$share/icons/hicolor/1024x1024/apps"
cp "$desktop" "$app/usr/bin/mecode"
python3 linux/bundle-webkit.py "$app/usr/lib/webkit" "$desktop"
cp "$server" "$app/usr/bin/mecode-server"
cp linux/AppRun linux/mecode.desktop "$app/"
cp desktop/ui/mecode-mark.png "$app/mecode.png"
ln -s mecode.png "$app/.DirIcon"
cp "$app/mecode.png" "$share/icons/hicolor/1024x1024/apps/"
cp "$app/mecode.desktop" "$share/applications/"
cp LICENSE "$libs/"
cp "$5" "$app/usr/bin/whisper-cli"
[ -z "$7" ] || cp "$7" "$app/usr/bin/whisper-cli-avx2"
cp "$6" "$libs/LICENSE-whisper.cpp"
for file in desktop/freehand/LICENSE desktop/freehand/THIRD_PARTY_NOTICES.md \
    desktop/freehand/*.py desktop/freehand/freehand/*.py desktop/freehand/freehand/prompt.md \
    desktop/freehand/freehand/runtime/*.py; do
    dest="$libs/${file#desktop/}"
    mkdir -p "$(dirname "$dest")"
    cp "$file" "$dest"
done
chmod 755 "$app" "$app/AppRun" "$app/usr/bin/"*
mksquashfs "$app" "$work/filesystem" -noappend -all-root -no-xattrs -quiet -no-progress -comp gzip
cat "$runtime" "$work/filesystem" > "$output"
chmod 755 "$output"
