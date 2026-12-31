"""Collect the GTK 3 WebKit runtime from the Linux build host."""
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys

out = Path(sys.argv[1])
out.mkdir()
loader = {"aarch64": "/lib/ld-linux-aarch64.so.1"}.get(platform.machine(), "/lib64/ld-linux-x86-64.so.2")


def libraries(binary):
    listing = subprocess.check_output([loader, "--list", str(binary)], text=True)
    return {name: Path(path) for name, path in
            re.findall(r"^\s*(\S+) => (/\S+) ", listing, re.M)}


deps = libraries(sys.argv[2])
engine = "libwebkit2gtk-4.1.so.0"
# The loader prints /lib/…, a link to /usr/lib/…, while the engine holds the real path. Replacing only
# its tail would leave "/usr" in front of the private folder.
helpers = deps[engine].resolve().parent / "webkit2gtk-4.1"
for helper in helpers.glob("WebKit*Process"):
    shutil.copy2(helper, out / helper.name)
    deps.update(libraries(helper))
for name in ("WebKitNetworkProcess", "WebKitWebProcess"):
    if not (out / name).is_file():
        sys.exit(f"Missing {helpers / name}")
shutil.copytree(helpers / "injected-bundle", out / "injected-bundle")
# Only the engine always comes from here. AppRun links the others when the system has none under that name: its graphics
# drivers and sound plugins need the libraries they were built with, and those are never older than on this host.
own = ("libwebkit2gtk", "libjavascriptcoregtk")
# The distribution supplies libc, the graphics stack and GTK 3 with what GTK cannot do without.
system = ("ld-linux", "libc.so", "libm.so", "libdl.so", "libpthread.so", "librt.so", "libresolv.so", "libutil.so",
          "libGL", "libEGL", "libOpenGL", "libdrm", "libgbm", "libgtk-3", "libgdk", "libglib", "libgobject", "libgio",
          "libgmodule", "libpango", "libcairo", "libatk", "libharfbuzz.so", "libfontconfig", "libfreetype", "libX", "libxcb")
spare = out / "spare"
spare.mkdir()
for name, path in deps.items():
    if not name.startswith(system):
        shutil.copy2(path, (out if name.startswith(own) else spare) / name)
for name in ("libjpeg.so", "libwayland-server.so", "libstdc++.so"):
    if not any(file.name.startswith(name) for file in spare.iterdir()):
        sys.exit(f"{name} is missing from the bundle")

# Release builds ignore WEBKIT_EXEC_PATH. Record the offsets of the two
# absolute paths so AppRun can relocate a private copy without changing ELF layout.
prefix = str(helpers).encode()
data = (out / engine).read_bytes()
offsets = [m.start() for m in re.finditer(rb"(?<![\w/.-])" + re.escape(prefix) + rb"(?=\0|/injected-bundle/)", data)]
if not offsets or len(prefix) < 22:
    sys.exit("Unrecognized WebKit helper path layout")
(out / "paths").write_text(" ".join(map(str, [len(prefix), *offsets])) + "\n")
for package in ("libwebkit2gtk-4.1-0", "libjavascriptcoregtk-4.1-0"):
    shutil.copyfile(Path("/usr/share/doc") / package / "copyright", out / (package + ".copyright"))
