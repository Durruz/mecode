"""Collect the GTK 3 WebKit runtime from the Linux build host."""
from pathlib import Path
import re
import shutil
import subprocess
import sys

out = Path(sys.argv[1])
out.mkdir()
loader = "/lib64/ld-linux-x86-64.so.2"


def libraries(binary):
    listing = subprocess.check_output([loader, "--list", str(binary)], text=True)
    return {name: Path(path) for name, path in
            re.findall(r"^\s*(\S+) => (/\S+) ", listing, re.M)}


deps = libraries(sys.argv[2])
engine = "libwebkit2gtk-4.1.so.0"
helpers = deps[engine].parent / "webkit2gtk-4.1"
for helper in helpers.glob("WebKit*Process"):
    shutil.copy2(helper, out / helper.name)
    deps.update(libraries(helper))
for name in ("WebKitNetworkProcess", "WebKitWebProcess"):
    if not (out / name).is_file():
        sys.exit(f"Missing {helpers / name}")
shutil.copytree(helpers / "injected-bundle", out / "injected-bundle")
# The distribution supplies GTK, its modules, graphics drivers and libc.
system = libraries(deps["libgtk-3.so.0"])
system["libgtk-3.so.0"] = None
for name, path in deps.items():
    if name in system or name.startswith(("libGL", "libEGL", "libdrm", "libgbm", "libwayland")):
        continue
    shutil.copy2(path, out / name)

# Release builds ignore WEBKIT_EXEC_PATH. Record the offsets of the two
# absolute paths so AppRun can relocate a private copy without changing ELF layout.
prefix = str(helpers).encode()
data = (out / engine).read_bytes()
offsets = [m.start() for m in re.finditer(re.escape(prefix) + rb"(?=\0|/injected-bundle/)", data)]
if not offsets or len(prefix) < 22:
    sys.exit("Unrecognized WebKit helper path layout")
(out / "paths").write_text(" ".join(map(str, [len(prefix), *offsets])) + "\n")
for package in ("libwebkit2gtk-4.1-0", "libjavascriptcoregtk-4.1-0"):
    shutil.copyfile(Path("/usr/share/doc") / package / "copyright", out / (package + ".copyright"))
