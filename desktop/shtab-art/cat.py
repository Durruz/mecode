# Кот «Штаба»: лист 8 × 5. Ряды: 0 идёт вправо-вниз, 1 вправо-вверх, 2 трётся (6) и спит (2), 3 сидит (4), 4 умывается, тянется, играет, лежит (по 2).
from clay import *
from PIL import Image

T, S = 200, math.sin


def ear(x, y, z, a):
    lathe([(0, 0), (.1, 0), (.09, .06), (.05, .15), (.018, .2), (0, .205)], x, y, z, a, 24, lump=0); ball(.045, x + .05, y, z + .06, clay("pink"), .6, 1, 1.5, 3)


def head(x, y, z, A, B, D, blink=False, look=0):
    with at(x, y, z, look, 1.5):
        ball(.215, 0, 0, 0, A, .95, 1.12, .9); ball(.09, .16, 0, -.06, B, .8, 1.35, .72, 4); ball(.03, .235, 0, -.025, clay("brick"), .7, 1.3, .8, 3)
        [ear(-.02, s * .13, .13, A) for s in (-1, 1)]; [ball(.03, .02, s * .055, .185, D, 2.4, .7, .5, 3) for s in (-1, 0, 1)]
        for s in (-1, 1):
            if blink: tube([(.185, s * .06, .025), (.2, s * .1, .045), (.165, s * .14, .025)], .013, clay("#2f211b"))
            else: ball(.036, .178, s * .1, .035, clay("#2f211b", .4, 0), .6, .95, 1.2, 4); ball(.011, .2, s * .092, .055, clay("white", .4, 0), sub=3)


def model(ph=0, pose="walk", k=0):
    A, B, D = clay("#d9a25e"), clay("paper"), clay("brick")
    tail = lambda pts: (tube(pts, .075, A), ball(.082, *pts[-1], B, sub=4))
    def paw(x, y, z, lean=0): tube([(x, y, z + .3), (x + lean * .5, y, z + .15), (x + lean, y, z + .05)], .082, A); ball(.09, x + lean + .03, y, z + .035, B, 1.2, 1, .65, 4)
    if pose in ("sleep", "loaf"):
        q = 1 + .035 * k; ball(.42, 0, 0, .22, A, 1.18, .95, .66 * q); [tor(.29, .035, -.2 + i * .14, 0, .2, D, 0, math.pi / 2, 0, 40, 10) for i in range(3)]
        if pose == "sleep": head(.33, -.2, .24, A, B, D, True, -.5); tail([(-.42, .05, .12), (-.52, -.28, .11), (-.2, -.5, .1), (.12, -.5, .1)])
        else: ball(.14, .36, 0, .16, B, .9, 1.4, .7, 4); head(.38, 0, .52 + .012 * k, A, B, D, True); tail([(-.42, 0, .13), (-.5, -.3, .1), (-.18, -.46, .09), (.1, -.44, .09)])
        return
    if pose == "stretch":
        q = .05 * k; ball(.25, -.28, 0, .5 + q, A, 1.15, .95, .95); ball(.22, 0, 0, .38, A, 1.5, .95, .85); ball(.2, .24, 0, .26 - q * .6, A, 1.2, .95, .8); head(.46, 0, .36 - q, A, B, D, True)
        tail([(-.46, 0, .6 + q), (-.6, .05, .82), (-.52, .08 + q, 1.1 + q)]); [paw(-.3, s * .13, .03) for s in (-1, 1)]; [(tube([(.24, s * .14, .2), (.5, s * .15, .1), (.68 + q, s * .15, .08)], .078, A), ball(.09, .72 + q, s * .15, .07, B, 1.3, 1, .7, 4)) for s in (-1, 1)]; return
    if pose in ("sit", "wash", "play"):
        t = S(k * math.pi / 2) if pose == "sit" else 0; ball(.3, -.12, 0, .29, A, 1.05, 1.02, 1.02); ball(.25, .03, 0, .5, A, .95, .95, 1.15); ball(.15, .17, 0, .44, B, .6, .85, 1.35, 4); [ball(.14, -.02, s * .22, .12, A, 1.5, .75, .8, 4) for s in (-1, 1)]
        wag = .12 * t if pose == "sit" else .1 * k; tail([(-.38, 0, .13), (-.56, wag - .1, .11), (-.44, -.38, .1), (-.14, -.46, .12 + .5 * abs(wag))])
        paw(.2, .1, .03)
        if pose == "sit": paw(.2, -.1, .03); head(.13, 0, .92, A, B, D, k == 3, t * .1)
        elif pose == "wash": tube([(.17, -.12, .45), (.38, -.18, .52), (.37, -.12, .68 + .1 * k)], .075, A); ball(.095, .38, -.11, .73 + .1 * k, B, sub=4); head(.12, .03, .95 - .03 * k, A, B, D, True, .25)
        else: tube([(.17, -.12, .4), (.4, -.13, .36 + .16 * k), (.58, -.12, .26 + .34 * k)], .075, A); ball(.095, .61, -.12, .25 + .36 * k, B, sub=4); head(.17, 0, .92 - .04 * (1 - k), A, B, D, False, -.12)
        return
    lift, walk = .42, pose == "walk"; bob = .018 * S(2 * ph) if walk else 0
    with at(0, 0, 0, 0, 1, 0 if walk else .17 * S(ph)):
        ball(.27, -.18, 0, lift + bob, A, 1.2, .95, .95); ball(.265, .16, 0, lift + .02 - bob, A, 1.15, .92, .97); ball(.24, 0, 0, lift, A, 1.6, .97, .95); ball(.18, .05, 0, lift - .11, B, 1.8, .85, .6, 4)
        [tor(.235, .035, -.26 + i * .15, 0, lift + .015, D, 0, math.pi / 2, 0, 40, 10) for i in range(3)]; head(.45 + (0 if walk else .06 * S(ph + 1)), 0, lift + .27 + bob * 1.5, A, B, D, not walk, 0 if walk else .17 * S(ph))
        w = S(ph) * .1; up = .4 if walk else .6; tail([(-.44, 0, lift + .08), (-.64, .02 + w * .3, lift + .2), (-.68, w * .8, lift + up), (-.58, w * 1.6, lift + up + .2)])
    for x, s, o in ((.25, 1, 0), (.25, -1, math.pi), (-.25, 1, math.pi * 1.25), (-.25, -1, math.pi * .25)):
        a = S(ph + o) * .16 if walk else 0; u = max(0, math.cos(ph + o)) * .08 if walk else 0; paw(x, s * .13, u, a)


FRAMES = [(0, i, 0, dict(ph=i * math.tau / 8)) for i in range(8)] + [(1, i, math.pi / 2, dict(ph=i * math.tau / 8)) for i in range(8)] + [(2, i, 0, dict(ph=i * math.tau / 6, pose="rub")) for i in range(6)] \
    + [(2, 6 + i, 0, dict(pose="sleep", k=i)) for i in range(2)] + [(3, i, -math.pi / 4, dict(pose="sit", k=i)) for i in range(4)] + [(4, i, 0, dict(pose=["wash", "stretch", "play", "loaf"][i // 2], k=i % 2)) for i in range(8)]

if __name__ == "__main__":
    sheet = Image.new("RGBA", (T * 8, T * 5))
    for row, col, rz, kw in FRAMES:
        reset(); setup((300, 300), 72, ("#fff1de", .5), .05); camera((math.cos(EL) / math.sqrt(2), -math.cos(EL) / math.sqrt(2), math.sin(EL)), (0, 0, .62), 2.1)
        light("AREA", -2, -7, 6, 420, "#fff3e2", 2.6, tgt=(0, 0, .4)); light("AREA", 6, 1, 3, 120, "#ffe0c8", 2.5, tgt=(0, 0, .4))
        with at(0, 0, 0, rz): model(**kw)
        path = f"{OUT}/tmp-cat.png"; render(path); sheet.paste(Image.open(path).convert("RGBA").resize((T, T), Image.LANCZOS), (col * T, row * T))
    sheet.save(f"{OUT}/cat.png"); print("готово кот")
