#!/bin/sh
# Run from the repository root with the desktop, server, runtime and output paths.
set -eu
desktop=$1
server=$2
runtime=$3
output=$4
digest=617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46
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
