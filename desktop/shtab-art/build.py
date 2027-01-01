# Готовит рендеры для окна: webp в desktop/ui/shtab и числа в desktop/ui/shtab-rooms.js. Нужны pillow и numpy.
import glob, json, os, re, sys
import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__)); UI = os.path.join(HERE, "..", "ui"); ART = os.path.join(UI, "shtab")
SRC = os.environ.get("SHTAB_OUT") or os.path.join(HERE, "..", "..", "target", "clay")
load = lambda name: json.load(open(f"{SRC}/{name}.json"))
pc = lambda v: round(v * 100, 3)


def save(im, name, q): im.save(f"{ART}/{name}.webp", quality=q, method=6)


def main():
    for old in glob.glob(f"{ART}/*.webp"):
        if not os.path.basename(old).startswith("sky-"): os.remove(old)
    room, masks, fur = load("room"), load("masks"), []
    views = {m: Image.open(f"{SRC}/room_{m}.png").convert("RGBA") for m in ("day", "night")}; W, H = views["day"].size
    for m, im in views.items(): save(im, "room-" + m, 86)
    for i, item in enumerate(masks):
        x0, y0, x1, y1 = (max(0, v + d) for v, d in zip(item["box"], (-2, -2, 2, 2))); alpha = Image.open(f"{SRC}/mask_{i}.png").convert("RGBA").getchannel("A").crop((x0, y0, x1, y1))
        fur.append([*item["p"], pc(x0 / W), pc(y0 / H), pc((x1 - x0) / W)])
        for m, im in views.items(): part = im.crop((x0, y0, x1, y1)); part.putalpha(alpha); save(part, f"f-{i}-{m}", 84)
    looks = sorted(os.path.basename(p)[3:-4] for p in glob.glob(f"{SRC}/w2-*.png"))
    for n in looks:
        save(Image.open(f"{SRC}/w-{n}.png").convert("RGBA").resize((384, 384), Image.LANCZOS), "w-" + n, 86); save(Image.open(f"{SRC}/w2-{n}.png"), "w2-" + n, 82)
    save(Image.open(f"{SRC}/cat.png"), "cat", 84)
    f = room["floor"]; geo = dict(o=f["o"], dx=round(f["x"][0] - f["o"][0], 5), dy=round(f["x"][1] - f["o"][1], 5), dz=round(f["o"][1] - f["z"][1], 5), span=28.4, ratio=H / W)
    faces = {}
    for kind, look in (("dot", "dot1"), ("duet", "duet1"), ("chat", "key1")):
        d = load("face-" + look); faces[kind] = [[pc(a[0]), pc(a[1]), pc(b[0] - a[0]), pc(c[1] - a[1])] for a, b, c in (d[k] for k in sorted(d))]
    line = lambda v: json.dumps(v, separators=(",", ":"))
    text = "".join(f"  const {name} = {line(value)};\n" for name, value in (("GEO", geo), ("FUR", fur), ("QUADS", room["quads"]), ("MARKS", room["marks"]), ("FACES", faces)))
    path = os.path.join(UI, "shtab-rooms.js"); js = open(path, encoding="utf-8", newline="").read()
    js, n = re.subn(r"(  // <рендер>[^\n]*\n).*?(  // </рендер>)", lambda m: m[1] + text + m[2], js, flags=re.S); assert n == 1
    open(path, "w", encoding="utf-8", newline="").write(js)
    # Границы фигур в долях картинки: ими пользуются подписи в shtab-live.js и проверка вида.
    for kind in ("dot", "duet", "key"):
        front, side = [], []
        for n in looks:
            if not n.startswith(kind) or (kind == "dot" and n.startswith("duet")): continue
            box = lambda im: [v / im.size[0] for v in Image.fromarray((np.asarray(im.convert("RGBA"))[..., 3] > 20).astype("uint8") * 255).getbbox()]
            front.append(box(Image.open(f"{SRC}/w-{n}.png"))); s = Image.open(f"{SRC}/w2-{n}.png"); side += [box(s.crop((c * 256, r * 256, c * 256 + 256, r * 256 + 256))) for r in range(3) for c in range(6)]
        for name, boxes in (("спереди", front), ("на листе", side)): print(kind, name, [round(f(b[i] for b in boxes), 3) for i, f in enumerate((min, min, max, max))])
    files = glob.glob(f"{ART}/*.webp"); print(len(files), "картинок,", sum(map(os.path.getsize, files)) // 1024, "КБ")


main()
