# Пластилин для «Штаба»: материал, фигуры, камера. Рендер Blender Cycles из Python-модуля bpy 5.2.
import bpy, bmesh, math, random, json, os
from contextlib import contextmanager
from mathutils import Matrix, Vector, noise
from bpy_extras.object_utils import world_to_camera_view

OUT = os.environ.get("SHTAB_OUT") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "target", "clay")
os.makedirs(OUT, exist_ok=True)
SPAN, ASPECT, EL = 28.4, .75, math.radians(33)   # ширина кадра в клетках, высота к ширине, наклон камеры
C = dict(cream="#f1e4cc", paper="#faf3e4", oat="#dcc8a4", sand="#cfae82", terra="#c4694a", brick="#a14c30", peach="#e6a888",
         pink="#dd9a8c", sage="#94a27a", moss="#6f7f58", sky="#a9bbcb", slate="#6d84a6", navy="#46587a", honey="#e0a747",
         choco="#6a4636", coffee="#473027", ink="#30241f", oak="#b98352", white="#fffaf0")
STACK, MARKS, QUADS, _mats = [Matrix.Identity(4)], {}, {}, {}
R = random.Random(7)


def lin(h):
    h = C.get(h, h).lstrip("#")
    v = [int(h[i:i + 2], 16) / 255 for i in (0, 2, 4)]
    return tuple(c / 12.92 if c <= .04045 else ((c + .055) / 1.055) ** 2.4 for c in v) + (1,)


def clay(col, rough=.78, bump=1, glow=0, sss=.12):
    """Матовый пластилин: неровный цвет, вмятины от пальцев и мелкая фактура."""
    key = (col, rough, bump, glow, sss)
    if key in _mats: return _mats[key]
    m = bpy.data.materials.new("clay " + col); m.use_nodes = True
    nt = m.node_tree; b = nt.nodes["Principled BSDF"]; link = nt.links.new; base = lin(col)
    b.inputs["Roughness"].default_value = rough
    b.inputs["Specular IOR Level"].default_value = .35
    b.inputs["Subsurface Weight"].default_value = sss; b.inputs["Subsurface Scale"].default_value = .12
    b.inputs["Subsurface Radius"].default_value = (1, .45, .3)
    b.inputs["Sheen Weight"].default_value = .12; b.inputs["Sheen Roughness"].default_value = .5
    geo = nt.nodes.new("ShaderNodeNewGeometry")
    def tex(scale, detail, rough_=.5):
        n = nt.nodes.new("ShaderNodeTexNoise"); n.inputs["Scale"].default_value = scale; n.inputs["Detail"].default_value = detail; n.inputs["Roughness"].default_value = rough_
        link(geo.outputs["Position"], n.inputs["Vector"]); return n
    blot = tex(1.3, 3); ramp = nt.nodes.new("ShaderNodeValToRGB"); link(blot.outputs[0], ramp.inputs[0])
    ramp.color_ramp.elements[0].position, ramp.color_ramp.elements[1].position = .3, .72
    ramp.color_ramp.elements[0].color = tuple(c * .88 for c in base[:3]) + (1,)
    ramp.color_ramp.elements[1].color = tuple(min(1, c * 1.07) for c in base[:3]) + (1,)
    link(ramp.outputs[0], b.inputs["Base Color"])
    if glow:
        link(ramp.outputs[0], b.inputs["Emission Color"]); b.inputs["Emission Strength"].default_value = glow
    if bump:
        # Крупные вмятины, затем отпечатки: тонкие дуги, видимые только местами.
        last = None
        wave = nt.nodes.new("ShaderNodeTexWave"); wave.wave_type = "RINGS"; wave.inputs["Scale"].default_value = 3.2; wave.inputs["Distortion"].default_value = 7; wave.inputs["Detail"].default_value = 1.5
        link(geo.outputs["Position"], wave.inputs["Vector"])
        spots = tex(1.9, 1); cut = nt.nodes.new("ShaderNodeValToRGB"); link(spots.outputs[0], cut.inputs[0]); cut.color_ramp.elements[0].position, cut.color_ramp.elements[1].position = .56, .7
        prints = nt.nodes.new("ShaderNodeMath"); prints.operation = "MULTIPLY"; link(wave.outputs[1], prints.inputs[0]); link(cut.outputs[0], prints.inputs[1])
        for source, strength, distance in ((tex(2.6, 2).outputs[0], .55, .07), (tex(17, 3).outputs[0], .3, .012), (prints.outputs[0], .22, .012)):
            n = nt.nodes.new("ShaderNodeBump"); n.inputs["Strength"].default_value = strength * bump; n.inputs["Distance"].default_value = distance
            link(source, n.inputs["Height"])
            if last: link(last.outputs[0], n.inputs["Normal"])
            last = n
        link(last.outputs[0], b.inputs["Normal"])
    _mats[key] = m; return m


def hole():
    """Сквозное окно: на его месте картинка прозрачна, небо рисует сцена."""
    if "hole" not in _mats:
        m = bpy.data.materials.new("hole"); m.use_nodes = True; nt = m.node_tree; nt.nodes.clear()
        out = nt.nodes.new("ShaderNodeOutputMaterial"); h = nt.nodes.new("ShaderNodeHoldout"); nt.links.new(h.outputs[0], out.inputs[0]); _mats["hole"] = m
    return _mats["hole"]


@contextmanager
def at(x=0, y=0, z=0, rz=0, s=1, rx=0, ry=0):
    STACK.append(STACK[-1] @ loc(x, y, z, rx, ry, rz) @ Matrix.Scale(s, 4)); yield; STACK.pop()


def loc(x, y, z, rx=0, ry=0, rz=0):
    return Matrix.Translation((x, y, z)) @ Matrix.Rotation(rz, 4, "Z") @ Matrix.Rotation(ry, 4, "Y") @ Matrix.Rotation(rx, 4, "X")


def put(bm, m, M=None, name="o", lump=0, freq=.9):
    """lump — насколько форма «от руки»: сдвиг вершин плавным шумом."""
    me = bpy.data.meshes.new(name); bm.normal_update()
    world = STACK[-1] @ (M or Matrix.Identity(4))
    if lump:
        seed = Vector((R.random() * 50, R.random() * 50, R.random() * 50))
        for v in bm.verts: v.co += noise.noise_vector((world @ v.co) * freq + seed) * lump
    bm.to_mesh(me); bm.free()
    for p in me.polygons: p.use_smooth = True
    o = bpy.data.objects.new(name, me); bpy.context.scene.collection.objects.link(o); o.matrix_world = world
    if m: me.materials.append(m)
    return o


def box(sx, sy, sz, x=0, y=0, z=0, m=None, b=.14, rx=0, ry=0, rz=0, lump=.03):
    """Брусок со скруглением, z — низ. Сетка гуще у рёбер, чтобы скругление было ровным."""
    r = min(b, min(sx, sy, sz) * .49); half = (sx / 2, sy / 2, sz / 2); step = max(.14, max(sx, sy, sz) / 26); bm = bmesh.new(); cache = {}
    def ticks(h):
        edge = [r * i / 5 for i in range(6)]; n = max(1, round((2 * h - 2 * r) / step))
        return [-h + e for e in edge[:-1]] + [-h + r + (2 * h - 2 * r) * i / n for i in range(n + 1)] + [h - e for e in reversed(edge[:-1])]
    def vert(p):
        k = tuple(round(c, 5) for c in p)
        if k not in cache:
            c = Vector([max(-(half[i] - r), min(half[i] - r, p[i])) for i in range(3)]); d = Vector(p) - c
            cache[k] = bm.verts.new(c + d.normalized() * r if d.length > 1e-7 else c)
        return cache[k]
    T = [ticks(h) for h in half]
    for ax in range(3):
        u, v = [i for i in range(3) if i != ax]
        for side in (-1, 1):
            for i in range(len(T[u]) - 1):
                for j in range(len(T[v]) - 1):
                    f = []
                    for di, dj in ((0, 0), (1, 0), (1, 1), (0, 1)):
                        q = [0, 0, 0]; q[ax] = side * half[ax]; q[u] = T[u][i + di]; q[v] = T[v][j + dj]; f.append(vert(q))
                    if len(set(f)) == 4: bm.faces.new(f)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return put(bm, m, loc(x, y, z + sz / 2, rx, ry, rz), "box", lump)


def lathe(profile, x=0, y=0, z=0, m=None, n=56, rx=0, ry=0, rz=0, lump=.02, sx=1, sy=1):
    """Тело вращения по профилю [(радиус, высота)…]."""
    bm = bmesh.new(); rings = []
    for r, h in profile:
        rings.append([bm.verts.new((r * math.cos(i / n * math.tau) * sx, r * math.sin(i / n * math.tau) * sy, h)) for i in range(n)] if r > 1e-5 else [bm.verts.new((0, 0, h))])
    for a, b in zip(rings, rings[1:]):
        for i in range(n):
            j = (i + 1) % n
            if len(a) == 1 and len(b) == 1: continue
            bm.faces.new((a[0], b[i], b[j]) if len(a) == 1 else (a[i], a[j], b[0]) if len(b) == 1 else (a[i], a[j], b[j], b[i]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    return put(bm, m, loc(x, y, z, rx, ry, rz), "lathe", lump)


def cyl(r, h, x=0, y=0, z=0, m=None, b=.08, r2=None, rx=0, ry=0, rz=0, lump=.02, n=56):
    """Шайба или столбик, z — низ."""
    r2 = r if r2 is None else r2; b = min(b, h * .49, r * .9, r2 * .9); p = [(0, 0)]
    p += [(max(0, r - b) * k / 3, 0) for k in range(1, 4)]
    p += [(r - b + b * math.sin(a), b - b * math.cos(a)) for a in (i / 6 * math.pi / 2 for i in range(1, 7))]
    p += [(r + (r2 - r) * k / 5, b + (h - 2 * b) * k / 5) for k in range(1, 5)]
    p += [(r2 - b + b * math.cos(a), h - b + b * math.sin(a)) for a in (i / 6 * math.pi / 2 for i in range(0, 7))]
    p += [(max(0, r2 - b) * k / 3, h) for k in (2, 1)] + [(0, h)]
    with at(x, y, z + h / 2, rz, 1, rx, ry): return lathe([(a, c - h / 2) for a, c in p], m=m, lump=lump, n=n)


def ball(r, x, y, z, m, sx=1, sy=1, sz=1, sub=5, lump=.02, rx=0, ry=0, rz=0):
    bm = bmesh.new(); bmesh.ops.create_icosphere(bm, subdivisions=sub, radius=r)
    return put(bm, m, loc(x, y, z, rx, ry, rz) @ Matrix.Diagonal((sx, sy, sz, 1)), "ball", lump if r > .12 else 0)


def tor(R_, r, x, y, z, m, rx=0, ry=0, rz=0, n=72, k=18, lump=.01):
    bm = bmesh.new(); vs = [[bm.verts.new(((R_ + r * math.cos(j / k * math.tau)) * math.cos(i / n * math.tau), (R_ + r * math.cos(j / k * math.tau)) * math.sin(i / n * math.tau), r * math.sin(j / k * math.tau))) for j in range(k)] for i in range(n)]
    for i in range(n):
        for j in range(k): bm.faces.new((vs[i][j], vs[(i + 1) % n][j], vs[(i + 1) % n][(j + 1) % k], vs[i][(j + 1) % k]))
    return put(bm, m, loc(x, y, z, rx, ry, rz), "tor", lump)


def tube(pts, r, m, smooth=True, cyc=False, ends=True):
    """Колбаска по точкам. У настоящей колбаски круглые концы."""
    cu = bpy.data.curves.new("c", "CURVE"); cu.dimensions = "3D"; cu.bevel_depth = r; cu.bevel_resolution = 6; cu.use_fill_caps = True; cu.resolution_u = 18
    sp = cu.splines.new("BEZIER" if smooth else "POLY")
    if smooth:
        sp.bezier_points.add(len(pts) - 1)
        for p, q in zip(sp.bezier_points, pts): p.co = q; p.handle_left_type = p.handle_right_type = "AUTO"
    else:
        sp.points.add(len(pts) - 1)
        for p, q in zip(sp.points, pts): p.co = (*q, 1)
    sp.use_cyclic_u = cyc; cu.materials.append(m)
    o = bpy.data.objects.new("tube", cu); bpy.context.scene.collection.objects.link(o); o.matrix_world = STACK[-1].copy()
    if ends and not cyc:
        for q in (pts[0], pts[-1]): ball(r * .995, *q, m, sub=3)
    return o


def rrect(w, h, r, n=10):
    p = []
    for cx, cy, a in ((w / 2 - r, h / 2 - r, 0), (-w / 2 + r, h / 2 - r, 90), (-w / 2 + r, -h / 2 + r, 180), (w / 2 - r, -h / 2 + r, 270)):
        for i in range(n + 1): t = math.radians(a + 90 * i / n); p.append((cx + r * math.cos(t), cy + r * math.sin(t)))
    return p


def plate(pts, t, x, y, z, m, b=.06, rx=0, ry=0, rz=0, lump=.015):
    """Плоская лепёшка по контуру, толщина t вверх от z, верхний край скруглён."""
    n = len(pts); area = sum(pts[i][0] * pts[(i + 1) % n][1] - pts[(i + 1) % n][0] * pts[i][1] for i in range(n))
    if area < 0: pts = pts[::-1]
    def inset(d):
        out = []
        for i in range(n):
            a, c, e = Vector(pts[i - 1]), Vector(pts[i]), Vector(pts[(i + 1) % n]); u, v = (c - a), (e - c)
            u = u.normalized() if u.length > 1e-6 else v.normalized(); v = v.normalized() if v.length > 1e-6 else u
            q = (Vector((-u.y, u.x)) + Vector((-v.y, v.x))); q = q.normalized() if q.length > 1e-4 else Vector((-u.y, u.x))
            out.append(c + q * d)
        return out
    b = min(b, t * .9); bm = bmesh.new(); rings = [[bm.verts.new((*p, 0)) for p in pts]]
    for i in range(6): a = i / 5 * math.pi / 2; rings.append([bm.verts.new((*p, t - b + b * math.sin(a))) for p in inset(b - b * math.cos(a))])
    for a, c in zip(rings, rings[1:]):
        for i in range(n): bm.faces.new((a[i], a[(i + 1) % n], c[(i + 1) % n], c[i]))
    top = bm.faces.new(rings[-1]); bm.faces.new(rings[0][::-1])
    bmesh.ops.triangulate(bm, faces=[top])
    return put(bm, m, loc(x, y, z, rx, ry, rz), "plate", lump, .6)


def slab(w, h, r, t, x, y, z, m, b=.06, rx=0, ry=0, rz=0, lump=.015):
    return plate(rrect(w, h, r), t, x, y, z, m, b, rx, ry, rz, lump)


def blob(x, y, z, s, m, seed=0, n=8, flat=.75, wide=1.25):
    """Облако из слепленных шариков."""
    r = random.Random(seed); mb = bpy.data.metaballs.new("cl"); mb.resolution = mb.render_resolution = .07 * max(.6, s); mb.threshold = .4
    e = mb.elements.new(); e.co = (0, 0, .5 * s); e.radius = 1.15 * s
    for i in range(n):
        a = i / n * math.tau + r.random() * .5; d = .75 + .35 * r.random(); e = mb.elements.new()
        e.co = (math.cos(a) * d * wide * s, math.sin(a) * d * .7 * s, (.3 + r.random() * .45) * s * flat); e.radius = (.62 + .3 * r.random()) * s
    mb.materials.append(m); o = bpy.data.objects.new("cl%d" % (len(bpy.data.objects)), mb); bpy.context.scene.collection.objects.link(o)
    o.matrix_world = STACK[-1] @ Matrix.Translation((x, y, z)); return o


def mark(name, x, y, z): MARKS.setdefault(name, []).append(STACK[-1] @ Vector((x, y, z)))
def quad(name, w, h, x, y, z): QUADS[name] = [STACK[-1] @ Vector(v) for v in ((x - w / 2, y, z + h / 2), (x + w / 2, y, z + h / 2), (x - w / 2, y, z - h / 2))]


def light(kind, x, y, z, power, col="#ffe3c2", size=.5, tgt=None, sy=None):
    l = bpy.data.lights.new("l", kind); l.energy = power; l.color = lin(col)[:3]
    if kind == "AREA":
        l.size = size
        if sy: l.shape = "RECTANGLE"; l.size_y = sy
    elif kind == "SUN": l.angle = size
    else: l.shadow_soft_size = size
    o = bpy.data.objects.new("l", l); bpy.context.scene.collection.objects.link(o); M = STACK[-1] @ Matrix.Translation((x, y, z))
    if tgt is not None: M = Matrix.Translation(M.translation) @ ((STACK[-1] @ Vector(tgt)) - M.translation).to_track_quat("-Z", "Y").to_matrix().to_4x4()
    o.matrix_world = M; o.visible_camera = False; return o


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True); _mats.clear(); MARKS.clear(); QUADS.clear(); R.seed(7)


def camera(direction, target, span):
    s = bpy.context.scene; c = bpy.data.cameras.new("c"); c.type = "ORTHO"; c.ortho_scale = span; c.clip_end = 200
    o = bpy.data.objects.new("c", c); s.collection.objects.link(o); s.camera = o; d = Vector(direction).normalized()
    o.matrix_world = Matrix.Translation(Vector(target) + d * 60) @ (-d).to_track_quat("-Z", "Y").to_matrix().to_4x4()


def setup(res, samples, ambient, exposure=0):
    s = bpy.context.scene; s.render.engine = "CYCLES"; prefs = bpy.context.preferences.addons["cycles"].preferences
    try:
        prefs.compute_device_type = "OPTIX"; prefs.get_devices()
        for d in prefs.devices: d.use = d.type == "OPTIX"
        s.cycles.device = "GPU"
    except TypeError: pass
    s.cycles.samples = samples; s.cycles.use_adaptive_sampling = True; s.cycles.adaptive_threshold = .02; s.cycles.use_denoising = True; s.cycles.max_bounces = 6
    s.cycles.sample_clamp_indirect = 5; s.cycles.caustics_reflective = s.cycles.caustics_refractive = False
    s.render.film_transparent = True; s.render.resolution_x, s.render.resolution_y = res; s.render.use_persistent_data = True
    s.render.image_settings.file_format = "PNG"; s.render.image_settings.color_mode = "RGBA"
    s.view_settings.view_transform = "Khronos PBR Neutral"; s.view_settings.exposure = exposure
    w = bpy.data.worlds.new("w"); s.world = w; w.use_nodes = True; bg = w.node_tree.nodes["Background"]; bg.inputs[0].default_value = lin(ambient[0]); bg.inputs[1].default_value = ambient[1]


def spot(p):
    s = bpy.context.scene; v = world_to_camera_view(s, s.camera, Vector(p)); return [round(v.x, 5), round(1 - v.y, 5)]


def render(path):
    s = bpy.context.scene; s.render.filepath = os.path.abspath(path); bpy.ops.render.render(write_still=True)
