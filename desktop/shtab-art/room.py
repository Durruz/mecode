# Комната «Штаба»: один пол, три зоны. Слева Dot, в дальнем углу ПК, справа Duet, впереди общий ковёр.
# python room.py day|night [q] — картинка комнаты; python room.py mask — маски предметов, за которыми можно пройти.
import sys
from clay import *

RES = (2400, 1800)
FRONT = []          # предметы переднего плана: (место на полу, имена фигур)


@contextmanager
def front(x, y):
    """Всё, что слеплено внутри, может заслонять персонажа. x и y — клетка для порядка слоёв."""
    before = {o.name for o in bpy.data.objects}; p = STACK[-1] @ Vector((x, y, 0)); yield
    FRONT.append(((round(p.x, 2), round(p.y, 2)), {o.name for o in bpy.data.objects} - before))


right = lambda: at()                       # стена y = 9, смотрит на нас влево-вниз
left = lambda: at(0, 0, 0, math.pi / 2)    # стена x = -9, та же система координат: x вдоль стены


# ---------- мелочи ----------
def mug(x, y, z, c="cream", s=1):
    with at(x, y, z, R.random() * 6, s):
        cyl(.17, .34, 0, 0, 0, clay(c), .05); tor(.1, .035, .2, 0, .17, clay(c), math.pi / 2, n=32, k=10); cyl(.135, .02, 0, 0, .325, clay("coffee"), .005, lump=0)
    mark("mug", x, y, z + .36 * s)


def pot(x, y, z, s=1, c="terra", kind="leaf", seed=1):
    r = random.Random(seed); g = [clay("sage"), clay("moss"), clay("#a9b48c")]
    with at(x, y, z, r.random() * 6, s):
        cyl(.34, .5, 0, 0, 0, clay(c), .08, .42); tor(.41, .07, 0, 0, .5, clay(c)); cyl(.37, .04, 0, 0, .5, clay("coffee"), .01)
        if kind == "leaf":
            for i in range(9):
                a = i * 2.4; t = .35 + .55 * (i % 3) / 2; L = .75 + r.random() * .3; d = Vector((math.cos(a) * math.sin(t), math.sin(a) * math.sin(t), math.cos(t)))
                tube([(0, 0, .5), tuple(d * L * .6 + Vector((0, 0, .5)))], .035, g[1])
                q = d.to_track_quat("X", "Z").to_euler(); p = d * L * .95 + Vector((0, 0, .5)); ball(.3, *p, g[i % 3], 1.15, .68, .3, 4, .02, q.x, q.y, q.z)
        elif kind == "cactus":
            ball(.3, 0, 0, .95, g[0], 1, 1, 1.5); [ball(.13, x_, 0, z_, g[0], 1, 1, 1.5) for x_, z_ in ((.34, 1.05), (-.33, .85))]; ball(.1, 0, 0, 1.45, clay("pink"), 1, 1, .7)
        else:
            for i in range(7): a = i * 2.4; tube([(0, 0, .5), (math.cos(a) * .16, math.sin(a) * .16, .95), (math.cos(a) * .42, math.sin(a) * .42, 1.25 + .25 * (i % 2))], .07, g[i % 3])


def book_row(x, y, z, n, h=.72, seed=1):
    r = random.Random(seed); cs = ["terra", "honey", "sage", "slate", "pink", "cream", "brick"]
    for i in range(n):
        t = .14 + r.random() * .09; hh = h * (.75 + .25 * r.random()); box(t, .5, hh, x + t / 2, y, z, clay(cs[(i * 3 + seed) % 7]), .05, lump=.01, ry=.18 if i == n - 1 else 0); x += t + .015
    return x


def monitor(x, y, z, w, h, name, c="cream", tower=False, tilt=.06, rz=0, depth=.5):
    """Пузатый лепной монитор. Сам экран тёмный, строки рисует сцена."""
    with at(x, y, z, rz):
        if tower: slab(w * .62, .7, .2, .16, 0, .1, 0, clay(c)); cyl(.17, .32, 0, .12, .1, clay(c))
        with at(0, 0, .4 if tower else 0, 0, 1, -tilt):
            f = .17; box(w + 2 * f, depth, h + 2 * f + .06, 0, depth / 2, 0, clay(c), .17); box(w * .7, .4, h * .75, 0, depth + .1, .2, clay(c), .18)
            slab(w + .06, h + .06, .12, .1, 0, .03, f + .03 + h / 2, clay("ink", .55, .2), .03, rx=math.pi / 2, lump=0)
            quad(name, w, h, 0, -.072, f + .03 + h / 2)
            for i in range(3): ball(.035, w / 2 - .02 - i * .11, -.005, .09, clay(("terra", "honey", "sage")[i]), 1, .6, 1, 3)


def board(x, z, w, h, name, c="oak"):
    """Доска с именами на стене: рама из колбасок, грифельная середина."""
    slab(w + .1, h + .1, .14, .07, x, 8.98, z, clay("#4b3a32", .85, .5), .03, rx=math.pi / 2)
    tube([(x + a, 8.9, z + b) for a, b in rrect(w + .2, h + .2, .2, 5)], .1, clay(c), False, True)
    [ball(.09, x + sx * (w / 2 - .1), 8.84, z + h / 2 + .1, clay("terra"), 1, .6, 1, 3) for sx in (-1, 1)]; quad(name, w, h, x, 8.9, z)


def window(x, z, w, h, name, c="white", shape="arch"):
    pts = [(math.cos(a) * w / 2, math.sin(a) * h / 2) for a in (i / 48 * math.tau for i in range(48))] if shape == "round" else \
        ([(-w / 2, -h / 2), (w / 2, -h / 2)] + [(math.cos(a) * w / 2, h / 2 - w / 2 + math.sin(a) * w / 2) for a in (i / 24 * math.pi for i in range(25))] if shape == "arch" else rrect(w, h, .3, 6))
    with at(x, 8.97, z, 0, 1, math.pi / 2):
        plate(pts, .05, 0, 0, 0, hole(), .005, lump=0)
        tube([(a, b, .07) for a, b in pts], .13, clay(c), False, True)
        tube([(0, -h / 2, .08), (0, h / 2, .08)], .055, clay(c), False); tube([(-w / 2, 0, .08), (w / 2, 0, .08)], .055, clay(c), False)
    if shape != "round": box(w + .6, .5, .16, x, 8.8, z - h / 2 - .22, clay(c), .07)
    quad(name, w + .02, h + .02, x, 8.9, z)


def chair(x, y, rz, c, s=1):
    with at(0, 0, 0), front(x, y), at(x, y, 0, rz, s):
        for i in range(4): a = math.pi / 4 + i * math.pi / 2; tube([(math.cos(a) * .36, math.sin(a) * .36, .6), (math.cos(a) * .5, math.sin(a) * .5, .09)], .09, clay("oak"))
        cyl(.62, .26, 0, 0, .58, clay(c), .12); tube([(-.5, -.42, .85), (-.48, -.52, 1.45), (0, -.62, 1.66), (.48, -.52, 1.45), (.5, -.42, .85)], .13, clay(c)); box(.8, .2, .5, 0, -.57, .98, clay(c), .1)


def pouf(x, y, r, h, c, c2=None):
    with front(x, y):
        lathe([(0, 0), (r * .86, 0), (r, h * .22), (r * 1.06, h * .5), (r * .98, h * .84), (r * .7, h), (0, h * .97)], x, y, 0, clay(c), lump=.05); tor(r * 1.0, .05, x, y, h * .5, clay(c2 or c)); ball(.09, x, y, h * .99, clay(c2 or c), 1, 1, .6, 3)


def bean(x, y, s, c, rz=0):
    """Кресло-мешок: сиденье продавлено, спинка сзади."""
    bm = bmesh.new(); bmesh.ops.create_icosphere(bm, subdivisions=6, radius=1)
    for v in bm.verts:
        q = v.co; h = max(0, q.z); v.co = Vector((q.x * (1.08 - .3 * h), q.y * (1.08 - .3 * h) + .34 * h, (q.z * .78 if q.z > 0 else q.z * .42) + .42 * h * max(-.3, q.y + .2)))
    with front(x, y): put(bm, clay(c), loc(x, y, .4 * s, 0, 0, rz) @ Matrix.Scale(s, 4), "bean", .05)


def lamp(x, y, h, c="terra", power=60, glow=1.2, arm=0):
    with front(x, y):
        cyl(.42, .16, x, y, 0, clay(c)); tube([(x, y, .1), (x, y, h * .8), (x + arm * .5, y, h)] + ([(x + arm, y, h - .1)] if arm else []), .075, clay(c))
        ball(.52, x + arm, y, h - (.35 if arm else -.2), clay("#ffe2ad", .9, .4, glow), 1, 1, .9)
    light("POINT", x + arm, y, h - (.35 if arm else -.2), power, "#ffc98a", .55)


def fence(points, heights, colors):
    """Перегородка из круглых брусочков. Каждый — отдельный предмет переднего плана."""
    for (x, y), h, c in zip(points, heights, colors):
        with front(x, y): cyl(.42, h, x, y, -.02, clay(c), .3, .4, lump=.05)


def disc(x, y, r, c, level=0, seed=1, sx=1):
    """Раскатанный кружок с неровным краем. level — какой он по счёту снизу."""
    q = lambda a: r + min(.05, r * .05) * (math.sin(a * 3 + seed) + .6 * math.sin(a * 7 + seed * 2))
    pts = [(q(a) * math.cos(a) * sx, q(a) * math.sin(a)) for a in (i / 90 * math.tau for i in range(90))]
    plate(pts, .05, x, y, .012 + level * .04, clay(c), .03, lump=0)


def cushion_rug(x, y, r, rings):
    for i, c in enumerate(rings): disc(x, y, r * (1 - i / len(rings)), c, i, i + 1)


def garland(points, n):
    for a, b in zip(points, points[1:]):
        mid = [(a[k] + b[k]) / 2 for k in range(3)]; mid[2] -= .18; tube([a, tuple(mid), b], .026, clay("choco"), ends=False)
        for i in range(n):
            t = (i + .5) / n; p = [(1 - t) ** 2 * a[k] + 2 * t * (1 - t) * (2 * mid[k] - (a[k] + b[k]) / 2) + t * t * b[k] for k in range(3)]
            ball(.1, p[0], p[1], p[2] - .12, clay("#ffdb98", .9, 0, NIGHT and 2.6 or .15), 1, 1, 1.2, 3); mark("bulb", p[0], p[1], p[2] - .12)


# ---------- зоны ----------
def shell():
    slab(19.9, 19.9, 1.5, 1.0, 0, 0, -1.12, clay("#dcc5a0"), .3, lump=.05)
    for x, y, c in ((-4.5, 4.5, "#c6c9a4"), (-4.5, -4.5, "#b4c3d0"), (4.5, 4.5, "#e7b59b"), (4.5, -4.5, "#eddfc4")): slab(8.94, 8.94, .55, .16, x, y, -.16, clay(c), .09, lump=.035)
    wall = clay("cream"); H = 5.4
    for frame in (left, right):
        with frame(): box(19.0, .56, H, 0, 9.28, -.15, wall, .26, lump=.05)
    def skirt(x0, x1, c, seed):
        """Волнистая покраска низа стены цветом зоны."""
        n = 40; top = [(x0 + (x1 - x0) * i / n, 1.75 + .16 * math.sin(i * .5 + seed) + .07 * math.sin(i * 1.13 + seed)) for i in range(n + 1)]
        plate([(x0, 0), (x1, 0)] + top[::-1], .07, 0, 9.0, 0, clay(c), .04, rx=math.pi / 2)
        tube([(x0 + .1, 8.92, .1), (x1 - .1, 8.92, .1)], .11, clay("cream"), False)
    with left(): skirt(-8.95, -.06, "sky", 1); skirt(.06, 8.9, "sage", 3)
    with right(): skirt(-8.9, -.06, "sage", 5); skirt(.06, 8.95, "peach", 2)
    step = .86
    fence([(-8.5 + i * step, 0) for i in range(5)], (2.7, 2.35, 1.95, 1.5, 1.05), ("sage", "cream", "slate", "honey", "sky"))
    fence([(0, 8.5 - i * step) for i in range(5)], (2.7, 2.35, 1.95, 1.5, 1.05), ("sage", "cream", "terra", "honey", "peach"))


def zone_pc():
    with right():
        # Стол с пузатым компьютером и боковым экраном.
        slab(5.7, 1.9, .5, .26, -4.55, 7.85, 1.3, clay("oak"), .11); [cyl(.2, 1.34, x, y, 0, clay("oak"), .08, .17) for x in (-7.0, -2.1) for y in (7.3, 8.5)]
        monitor(-4.9, 7.95, 1.56, 2.35, 1.4, "main", "cream", True); monitor(-2.65, 7.95, 1.56, 1.15, 1.25, "side", "honey", True, rz=-.2)
        # Клавиатура с крупными клавишами.
        slab(2.0, .72, .16, .12, -4.95, 7.25, 1.56, clay("choco"), .05); cs = ["cream", "cream", "sand", "cream", "terra", "cream"]
        for j in range(3):
            for i in range(7): box(.22, .18, .1, -5.77 + i * .273, 7.03 + j * .22, 1.66, clay(cs[(i + j * 2) % 6]), .04, lump=.004)
        ball(.17, -3.55, 7.2, 1.66, clay("cream"), .8, 1.2, .6); mug(-7.05, 7.3, 1.56, "terra", 1.1); pot(-6.95, 8.35, 1.56, .62, "sage", "cactus", 3)
        board(-2.6, 4.0, 2.9, 1.25, "names_pc")
        # Полка: книги и клавиша-трофей.
        box(2.5, .6, .17, -6.35, 8.72, 3.85, clay("oak"), .07); book_row(-7.45, 8.68, 4.0, 6, .72, 2); box(.55, .5, .5, -5.5, 8.68, 4.02, clay("terra"), .15)
    with left():
        window(4.9, 3.35, 2.5, 2.2, "win_pc", "white", "square")
        # Низкий шкаф под окном: пластинки, радио, цветок.
        box(5.4, 1.15, .95, 4.9, 8.35, .05, clay("oak"), .16)
        for i in range(3): box(1.5, .1, .62, 3.2 + i * 1.7, 7.76, .2, clay(("cream", "sage", "cream")[i]), .1); ball(.08, 3.2 + i * 1.7, 7.66, .52, clay("terra"), sub=3)
        box(1.35, .55, .8, 6.3, 8.35, 1.0, clay("terra"), .2); cyl(.25, .07, 6.02, 8.04, 1.4, clay("cream"), .03, rx=math.pi / 2); [ball(.07, 6.52 + i * .2, 8.05, 1.55, clay("honey"), 1, .6, 1, 3) for i in range(2)]; tube([(6.7, 8.4, 1.8), (6.95, 8.45, 2.35)], .03, clay("choco"))
        pot(3.15, 8.35, 1.0, .8, "honey", "leaf", 5); book_row(4.2, 8.4, 1.0, 4, .6, 4)
    chair(-4.9, 5.55, 0, "terra", 1.05)
    # Пуф-клавиша.
    with front(-7.5, 2.15):
        box(1.55, 1.55, .5, -7.5, 2.15, 0, clay("sand"), .2); box(1.25, 1.25, .5, -7.5, 2.15, .36, clay("cream"), .24)
        with at(-7.5, 2.15, .89, math.pi / 4): tube([(-.34, .26, 0), (-.04, .02, 0), (-.34, -.22, 0)], .07, clay("terra"), False); tube([(.08, -.24, 0), (.36, -.24, 0)], .07, clay("terra"), False)
    slab(4.3, 3.5, .8, .05, -3.7, 2.9, .012, clay("#efe3c6"), .03, rz=.05, lump=0); slab(3.6, 2.8, .6, .05, -3.7, 2.9, .05, clay("#a4ad84"), .03, rz=.05, lump=0); slab(2.6, 1.8, .5, .05, -3.7, 2.9, .09, clay("#e9dcbc"), .03, rz=.05, lump=0)


def zone_dot():
    with left():
        # Серверы круглыми шкафчиками, на них лежит облако.
        for i, c in enumerate(("slate", "cream")):
            x = -1.95 - i * 1.6; box(1.5, 1.35, 2.5, x, 8.2, .02, clay(c), .3)
            for k in range(4):
                box(1.08, .12, .36, x, 7.52, .34 + k * .52, clay("navy" if i == 0 else "sky"), .12, lump=.01)
                for j in range(3): ball(.06, x - .34 + j * .2, 7.43, .52 + k * .52, clay(("honey", "terra", "#b9d6a0")[(j + k + i) % 3], .8, 0, NIGHT and 1.8 or .2), sub=3); mark("led", x - .34 + j * .2, 7.38, .52 + k * .52)
        blob(-2.75, 8.15, 2.4, .78, clay("white"), 4, 8, .7, 1.4)
        window(-5.0, 3.75, 1.8, 1.8, "win_dot", "white", "round"); board(-7.55, 4.0, 2.3, 1.25, "names_dot", "slate")
        # Стол-капля с экраном.
        slab(3.5, 1.7, .8, .24, -7.0, 8.0, 1.3, clay("white"), .1); [cyl(.19, 1.34, x, 7.7, 0, clay("sky"), .08) for x in (-8.25, -5.75)]
        monitor(-7.35, 8.0, 1.54, 1.75, 1.1, "dot", "slate", True); mug(-5.8, 7.65, 1.54, "honey"); slab(1.2, .55, .2, .1, -7.3, 7.4, 1.54, clay("sky"), .04)
        for x, y, z, s, n in ((-4.5, 6.6, 5.0, .5, 7), (-.95, 7.4, 4.55, .42, 9)): blob(x, y, z, s, clay("white"), n, 7, .6); tube([(x, y, z + .5), (x, y, 5.6 if x < -2 else 5.3)], .018, clay("choco"), False, ends=False)
    with front(-3.1, -7.2): blob(-3.1, -7.2, .12, .92, clay("white"), 12, 9, .5, 1.25)
    with front(-1.35, -4.9): pot(-1.35, -4.9, 0, 1.25, "slate", "leaf", 9)
    disc(-4.4, -3.9, 2.2, "#e4ebef", 0, 3)
    for i in range(9): a = i / 9 * math.tau; disc(-4.4 + 1.6 * math.cos(a), -3.9 + 1.6 * math.sin(a), .25, ("slate", "honey", "terra")[i % 3], 1, i)


def zone_duet():
    with right():
        # Двойной стол: два экрана, две кружки, две лампы.
        slab(5.3, 1.8, .7, .26, 3.55, 7.9, 1.3, clay("cream"), .11); [cyl(.2, 1.34, x, y, 0, clay("terra"), .08, .17) for x in (1.45, 5.65) for y in (7.4, 8.5)]
        monitor(2.45, 7.95, 1.56, 1.6, 1.15, "duet1", "terra", True, rz=.1); monitor(4.65, 7.95, 1.56, 1.6, 1.15, "duet2", "cream", True, rz=-.1)
        for x, c in ((2.45, "cream"), (4.65, "terra")): slab(1.15, .5, .16, .1, x, 7.3, 1.56, clay(c), .04)
        mug(3.5, 7.35, 1.56, "peach"); mug(3.78, 7.5, 1.56, "cream"); board(3.55, 3.85, 3.0, 1.15, "names_duet", "terra")
        window(7.35, 3.3, 1.55, 2.5, "win_duet", "white", "arch")
        # Полукруглый шкаф под окном.
        box(2.4, 1.1, 1.15, 7.4, 8.35, .02, clay("brick"), .2); [cyl(.38, .1, x, 7.82, .6, clay("cream"), .04, rx=math.pi / 2) for x in (6.85, 7.95)]; pot(6.75, 8.35, 1.16, .62, "cream", "sprig", 6); pot(8.0, 8.35, 1.16, .62, "honey", "sprig", 8)
    chair(2.4, 5.6, 0, "honey", .95); chair(4.75, 5.6, 0, "pink", .95)
    bean(7.6, 4.55, .98, "terra", -2.1); bean(7.7, 1.75, .98, "cream", -1.1)
    lamp(8.45, 3.2, 3.9, "brick", 70)
    with front(6.1, 3.1): cyl(.62, .12, 6.1, 3.1, .78, clay("oak"), .05); cyl(.15, .8, 6.1, 3.1, 0, clay("oak"), .05); cyl(.36, .1, 6.1, 3.1, 0, clay("oak"), .04); mug(5.95, 3.0, .9, "honey", .85); mug(6.3, 3.25, .9, "cream", .85)
    disc(1.75, 2.9, 1.42, "#f4dccb", 0, 2); disc(1.75, 2.9, .9, "#cf8467", 1, 4); disc(4.4, 2.9, 1.42, "#cf8467", 1, 5); disc(4.4, 2.9, .9, "#f4dccb", 2, 7)


def commons():
    cushion_rug(4.3, -4.4, 3.5, ("#d98e6e", "#f3e6cb", "#d98e6e", "#f3e6cb", "#e6b25c"))
    with front(4.3, -4.4):
        cyl(1.0, .2, 4.3, -4.4, .62, clay("oak"), .09); [cyl(.15, .66, 4.3 + .6 * math.cos(a), -4.4 + .6 * math.sin(a), 0, clay("oak"), .06) for a in (.5, 2.6, 4.7)]
        mug(4.0, -4.75, .82, "sage"); mug(4.75, -4.3, .82, "terra"); cyl(.4, .07, 4.3, -3.95, .82, clay("cream"), .03); [tor(.11, .06, 4.18 + i * .22, -4.0 + .1 * (i % 2), .94, clay(("pink", "choco")[i % 2]), n=28, k=10) for i in range(2)]
    pouf(1.75, -6.3, .8, .78, "sage", "cream"); pouf(6.9, -2.4, .8, .78, "slate", "cream"); pouf(1.9, -2.2, .74, .72, "honey", "terra")
    # Тележка с кофе у правого края.
    with front(8.2, -1.35):
        box(1.35, 1.9, 1.35, 8.2, -1.35, .18, clay("terra"), .22); [ball(.2, 7.75, y, .18, clay("coffee"), .5, 1, 1, 4) for y in (-1.95, -.75)]; slab(1.5, 2.05, .25, .14, 8.2, -1.35, 1.52, clay("cream"), .06)
        box(.85, .8, .95, 8.25, -.95, 1.64, clay("cream"), .2); box(.5, .18, .34, 8.25, -1.38, 2.1, clay("coffee"), .07); cyl(.07, .18, 8.25, -1.5, 1.98, clay("coffee"), .02); mug(8.25, -1.62, 1.66, "honey", .85); mug(7.85, -2.05, 1.66, "sage", .85); mug(8.4, -2.1, 1.66, "pink", .85)
    # Лежанка кота.
    with front(7.5, -7.3): tor(.78, .27, 7.5, -7.3, .27, clay("pink"), lump=.05); cyl(.72, .2, 7.5, -7.3, 0, clay("cream"), .08)
    with front(.95, -8.1): pot(.95, -8.1, 0, 1.1, "terra", "leaf", 21)


def build():
    FRONT.clear(); shell(); zone_pc(); zone_dot(); zone_duet(); commons()
    with left(): garland([(8.7, 8.85, 5.12), (6.3, 8.85, 5.15), (2.9, 8.85, 5.15), (.3, 8.85, 5.1)], 5)
    with right(): garland([(.5, 8.85, 5.15), (3.2, 8.85, 5.17), (5.9, 8.85, 5.15), (8.9, 8.85, 5.1)], 5)


def scene(theme, samples, res=RES):
    global NIGHT
    NIGHT = theme == "night"; reset()
    setup(res, samples, ("#6a6572", .62) if NIGHT else ("#fff3df", .62), .3 if NIGHT else .1)
    camera((math.cos(EL) / math.sqrt(2), -math.cos(EL) / math.sqrt(2), math.sin(EL)), (0, 0, 2.2), SPAN); build()
    if NIGHT:
        light("AREA", 9, -15, 15, 900, "#b9bfd6", 9, tgt=(0, 0, 0)); light("AREA", -2, -3, 12, 520, "#ffc78c", 9, tgt=(-1, 1, 0))
        for x, y, p in ((-5, 6.4, 90), (-6.6, -5.5, 75), (3.6, 6.4, 90), (4.3, -4.4, 110)): light("POINT", x, y, 4.3, p, "#ffb877", .8)
    else:
        light("SUN", -6, -12, 16, 3.1, "#fff0d6", .22, tgt=(0, 0, 0)); light("AREA", 13, -13, 12, 700, "#ffeede", 12, tgt=(0, 0, 0))


if __name__ == "__main__":
    mode = sys.argv[1]; quick = "q" in sys.argv
    if mode in ("day", "night"):
        scene(mode, 48 if quick else 320, (1200, 900) if quick else RES); bpy.context.view_layer.update()
        floor = {k: spot(p) for k, p in dict(o=(0, 0, 0), x=(1, 0, 0), y=(0, 1, 0), z=(0, 0, 1)).items()}
        json.dump(dict(quads={n: [spot(p) for p in q] for n, q in QUADS.items()}, marks={n: [spot(p) for p in q] for n, q in MARKS.items()}, floor=floor), open(f"{OUT}/room.json", "w"))
        render(f"{OUT}/room_{mode}{'_q' if quick else ''}.png")
    if mode == "mask":
        # Каждый предмет отдельно: остальное вырезано, остаётся только видимая его часть.
        import numpy as np
        from PIL import Image
        scene("day", 24); s = bpy.context.scene; s.cycles.use_denoising = False; s.cycles.max_bounces = 0; out = []
        for l in list(bpy.data.lights): bpy.data.lights.remove(l)
        for i, (p, names) in enumerate(FRONT):
            for o in bpy.data.objects:
                if o.type != "CAMERA": o.is_holdout = o.name not in names
            render(f"{OUT}/mask_{i}.png"); a = np.asarray(Image.open(f"{OUT}/mask_{i}.png").convert("RGBA"))[..., 3]; ys, xs = np.where(a > 8)
            out.append(dict(p=p, box=[int(xs.min()), int(ys.min()), int(xs.max()) + 1, int(ys.max()) + 1])); print("маска", i, out[-1], flush=True)
        json.dump(out, open(f"{OUT}/masks.json", "w"))
