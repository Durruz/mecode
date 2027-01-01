# Персонажи «Штаба». Dot — шарик, Duet — двое слепленных боком друзей, чат — клавиша.
# python who.py front|sheet [имена…] — вид спереди (лицо рисует окно) или лист шагов 6 × 3 с вылепленным лицом.
import sys
from clay import *
from PIL import Image

EL_MAN, SPAN_MAN, MID = math.radians(24), 2.75, .93
PH = TYPE = None      # фаза шага и кадр печати
LOOK = False          # лепить глаза: нужны только на листе шагов
MONO = "C:/Windows/Fonts/consolab.ttf"
FACE = {}


def feet(c, w=.27, s=1, x0=0, turn=0):
    m = clay(c)
    for x in (-1, 1):
        dy, up = (0, 0) if PH is None else (-.2 * x * math.sin(PH + turn), .13 * max(0, x * math.cos(PH + turn)))
        tube([(x0 + x * w, 0, .42), (x0 + x * w, dy * .6, .26 + up * .8), (x0 + x * w, dy, .12 + up)], .105 * s, m); ball(.165 * s, x0 + x * w, -.05 + dy, .115 * s + up, m, 1.02, 1.28, .7, 4)


def arms(c, w, z, sides=(-1, 1)):
    m = clay(c)
    for x in sides:
        if TYPE is not None: h = .09 * (1 if (x > 0) == (TYPE == 0) else -.35); p = [(x * w, .02, z + .02), (x * (w + .2), -.1, z - .1), (x * (w + .1), -.42, z + h), (x * (w - .08), -.62, z + .08 + h)]
        elif PH is not None: q = .24 * x * math.sin(PH); p = [(x * w, 0, z), (x * (w + .15), q * .35 - .02, z - .12), (x * (w + .13), q - .04, z - .32 + abs(q) * .3)]
        else: p = [(x * w, 0, z), (x * (w + .15), -.06, z - .1), (x * (w + .13), -.15, z - .31)]
        tube(p, .09, m); ball(.125, *p[-1], m, sub=4)


def face(name, cx, cz, w, h, surf, size=1, pair=.185):
    """Место лица: угол картинки для окна и, если нужно, вылепленные глаза, щёки и рот."""
    y = surf(cx, cz); FACE[name] = [STACK[-1] @ Vector(v) for v in ((cx - w / 2, y, cz + h / 2), (cx + w / 2, y, cz + h / 2), (cx - w / 2, y, cz - h / 2))]
    if not LOOK: return
    d = clay("#2f211b", .5, .2)
    for s in (-1, 1):
        x = cx + s * pair; z = cz + .05; ball(.083 * size, x, surf(x, z) - .005, z, d, .82, .42, 1.25, 4); ball(.024 * size, x - .02, surf(x, z) - .05 * size, z + .045 * size, clay("white", .4, 0), sub=3)
        x = cx + s * (pair + .125 * size); z = cz - .1 * size; ball(.07 * size, x, surf(x, z) + .012, z, clay("#d9745a", .9, .3), 1.15, .3, .75, 3)
    tube([(cx + a * size, surf(cx + a * size, cz - b * size) - .012, cz - b * size) for a, b in ((-.06, .1), (0, .135), (.06, .1))], .017 * size, d)


def knit(c): return clay(c, .95, 1.6)


def dot(body, trim, acc):
    b, t = clay(body), clay(trim); r, z0, sz = .67, .87, .95
    feet(trim); ball(r, 0, 0, z0, b, 1, .97, sz, 6, .035); arms(body, .6, .86)
    face("face", 0, .93, 1.0, .655, lambda x, z: -.97 * math.sqrt(max(.01, r * r - x * x - ((z - z0) / sz) ** 2)))
    top = z0 + r * sz
    if acc == "antenna": tube([(0, .03, top - .05), (.03, .03, top + .22)], .045, t); ball(.125, .035, .03, top + .32, t)
    if acc == "phones": tor(.68, .07, 0, .03, .9, t, math.pi / 2); [cyl(.23, .2, x * .69, .03, .8, t, .08, ry=math.pi / 2) for x in (-1, 1)]
    if acc == "sprout": tube([(0, .03, top - .05), (-.02, .03, top + .2)], .04, clay("moss")); [ball(.2, s * .19, .03, top + .3, clay("sage"), 1.1, .6, .32, 4, .01, 0, -s * .5) for s in (-1, 1)]
    if acc == "beanie": k = knit(trim); ball(.6, 0, .05, 1.16, k, 1, .97, .78, 5); tor(.6, .095, 0, .03, 1.2, k, .06); ball(.15, 0, .05, 1.72, clay("cream", .95, 1.8))
    if acc == "cap": ball(.6, 0, .04, 1.17, t, 1, .97, .68, 5); ball(.42, 0, -.5, 1.24, t, 1, .95, .16, 4); ball(.06, 0, .04, 1.59, t)
    if acc == "glasses": [tor(.2, .035, x * .205, -.64, .98, t, math.pi / 2 - .08, n=40, k=10) for x in (-1, 1)]; tube([(-.03, -.66, .99), (.03, -.66, .99)], .032, t); [tube([(x * .39, -.6, 1.0), (x * .62, -.25, 1.0)], .03, t) for x in (-1, 1)]; tube([(0, .02, top - .06), (.12, .02, top + .12), (-.02, .0, top + .2)], .045, b)
    if acc == "prop": ball(.5, 0, .02, 1.27, t, 1, 1, .5, 5); tube([(0, .02, 1.48), (0, .02, 1.68)], .035, clay("choco")); [ball(.24, s * .22, .02, 1.7, clay(c), 1.1, .42, .18, 4, .01, .35 * s) for s, c in ((-1, "terra"), (1, "slate"))]; ball(.07, 0, .02, 1.73, clay("cream"))
    if acc == "flower": [ball(.15, .2 + .17 * math.cos(a), -.02 + .17 * math.sin(a), top + .03, t, 1, 1, .5, 4) for a in (i / 5 * math.tau + .3 for i in range(5))]; ball(.1, .2, -.02, top + .08, clay("honey"), 1, 1, .7)
    if acc == "bow": [ball(.18, .2 + s * .17, -.1, top + .02, t, 1.05, .6, .78, 4, .01, 0, s * .25) for s in (-1, 1)]; ball(.08, .2, -.15, top + .02, clay("cream"))
    if acc == "cloud": [ball(q, x, .04, z, clay("white"), sub=4) for q, x, z in ((.24, 0, top + .13), (.18, -.24, top + .05), (.19, .25, top + .05), (.15, -.1, top + .28))]


def duet(a, c, trim):
    """Левый повыше, правый пониже. Плечом друг к другу, один шарф на двоих."""
    for x0, r, sz, z0, col, name in ((-.41, .46, 1.3, .85, a, "face"), (.42, .44, 1.12, .745, c, "face2")):
        feet(col, .17, .82, x0, 0 if x0 < 0 else math.pi); ball(r, x0, 0, z0, clay(col), 1.02, .97, sz, 6, .03)
        face(name, x0, z0 + .12, .62, .533, lambda x, z, x0=x0, r=r, sz=sz, z0=z0: -.97 * math.sqrt(max(.01, r * r - ((x - x0) / 1.02) ** 2 - ((z - z0) / sz) ** 2)), .84, .125)
        k = knit(trim); tor(.425, .07, x0, 0, .6, k, 0, .04 if x0 < 0 else -.04)
    arms(a, .8, .78, (-1,)); arms(c, .79, .7, (1,)); box(.17, .11, .28, .05, -.36, .34, knit(trim), .05, rz=.1, rx=.12)
    ball(.085, -.41, .02, 1.5, clay(c)); ball(.085, .42, .02, 1.29, clay(a))


def key(body, trim, sign):
    feet(trim, .28); o = box(1.24, 1.08, 1.0, 0, 0, .3, clay(body), .25, lump=.02)
    for v in o.data.vertices: q = 1 - .17 * (v.co.z + .5); v.co.x *= q; v.co.y *= q
    top = clay(trim); slab(.76, .64, .2, .07, 0, .02, 1.265, top, .05)
    cu = bpy.data.curves.new("t", "FONT"); cu.body = sign; cu.size = .58; cu.extrude = .02; cu.bevel_depth = .014; cu.align_x = cu.align_y = "CENTER"; cu.font = bpy.data.fonts.load(MONO, check_existing=True); cu.materials.append(clay(body if body != trim else "cream"))
    t = bpy.data.objects.new("text", cu); bpy.context.scene.collection.objects.link(t); t.matrix_world = STACK[-1] @ loc(0, .02, 1.35)
    arms(body, .55, .8); face("face", 0, .82, .92, .603, lambda x, z: -.54 * (1 - .17 * (z - .3)) - .005)


LIST = {
    "dot1": lambda: dot("cream", "terra", "antenna"), "dot2": lambda: dot("terra", "cream", "phones"), "dot3": lambda: dot("#dcc093", "sage", "sprout"), "dot4": lambda: dot("slate", "honey", "beanie"), "dot5": lambda: dot("sage", "cream", "cap"),
    "dot6": lambda: dot("honey", "choco", "glasses"), "dot7": lambda: dot("#b85c40", "honey", "prop"), "dot8": lambda: dot("paper", "brick", "flower"), "dot9": lambda: dot("pink", "choco", "bow"), "dot10": lambda: dot("sky", "slate", "cloud"),
    "duet1": lambda: duet("cream", "terra", "choco"), "duet2": lambda: duet("honey", "cream", "brick"), "duet3": lambda: duet("sage", "#dcc093", "terra"), "duet4": lambda: duet("slate", "peach", "cream"), "duet5": lambda: duet("#b85c40", "#e3cda4", "navy"),
    "key1": lambda: key("cream", "terra", ">_"), "key2": lambda: key("terra", "cream", "{}"), "key3": lambda: key("slate", "cream", "/"), "key4": lambda: key("sage", "cream", "#"), "key5": lambda: key("honey", "brick", "<>"),
}


def studio(res, samples):
    setup((res, res), samples, ("#fff1de", .5), .05); camera((0, -math.cos(EL_MAN), math.sin(EL_MAN)), (0, 0, MID), SPAN_MAN)
    light("AREA", -3.2, -5, 5.5, 330, "#fff3e2", 2.6, tgt=(0, 0, .8)); light("AREA", 4.5, -3, 3, 90, "#ffe0c8", 3, tgt=(0, 0, .8)); light("AREA", 2.5, 4, 4, 130, "#ffe9d2", 2.5, tgt=(0, 0, 1))


SE, SW, NE, NW = (math.radians(a) for a in (45, -45, 135, -135))
STEP = math.pi / 2
# Ряд, столбец, поворот, поза: 0 — вправо-вниз и печать, 1 — влево-вниз и влево-вверх, 2 — вправо-вверх и два вида со спины.
FRAMES = [(0, i, SE, dict(ph=i * STEP)) for i in range(4)] + [(1, i, SW, dict(ph=i * STEP)) for i in range(4)] + [(2, i, NE, dict(ph=i * STEP)) for i in range(4)] \
    + [(0, 4 + i, NE, dict(type=i)) for i in range(2)] + [(1, 4 + i, NW, dict(ph=[STEP, -STEP][i])) for i in range(2)] + [(2, 4, NE, {}), (2, 5, NW, {})]

if __name__ == "__main__":
    mode, names = sys.argv[1], [n for n in sys.argv[2:] if n in LIST] or list(LIST); T = 256
    for n in names:
        if mode == "front":
            FACE.clear(); reset(); studio(480, 160); LIST[n](); bpy.context.view_layer.update(); render(f"{OUT}/w-{n}.png")
            json.dump({k: [spot(p) for p in v] for k, v in FACE.items()}, open(f"{OUT}/face-{n}.json", "w"))
        else:
            LOOK = True; sheet = Image.new("RGBA", (T * 6, T * 3))
            for row, col, rz, kw in FRAMES:
                reset(); studio(320, 72); PH, TYPE = kw.get("ph"), kw.get("type"); R.seed(n)
                with at(0, 0, 0, rz): LIST[n]()
                path = f"{OUT}/tmp-{n}.png"; render(path); sheet.paste(Image.open(path).convert("RGBA").resize((T, T), Image.LANCZOS), (col * T, row * T))
            sheet.save(f"{OUT}/w2-{n}.png")
        print("готово", mode, n, flush=True)
