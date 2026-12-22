"""Lantern Quay, a working harbour east of the optical garden.

All the dimensions below are in Source units, relative to the inner face of
the gate. North is the water, south is the machinery wing. Only the shell,
floors, retaining walls and major partitions cut the visibility tree.
"""

import math


X, Y = 1792, -752
NS = "specter_showcase/"
SKY, VOID = "tools/toolsskybox", "tools/toolsnodraw"
STONE, CONCRETE = NS + "stone_tile_wall", NS + "granular_concrete"
CAST, LIME = NS + "concrete_wall_004", NS + "concrete_wall_005"
CEDAR, OAK = NS + "japanese_cedar_planks", NS + "wood_plank_wall"
PAVERS, DECK = NS + "brick_pavement_04", NS + "quay_deck"
IRON, ZINC = NS + "blue_metal_plate", NS + "corrugated_iron_02"
BRICK, ROOF = "brick/brickwall001a", "metal/metalroof005a"
DARK, CREAM, RED = (NS + "quay_" + s for s in ("iron", "chalk", "red"))
CLEAR, TEAL, GOLD, RUBY = (NS + "quay_" + s for s in ("clear", "teal", "gold", "ruby"))
GLOW, STEEL = NS + "quay_lamp", NS + "quay_steel"

# These HL2 models carry physics data that VBSP rejects on prop_static.
# Keep them fixed without creating a pile of awake physics objects.
FIXED_MODELS = frozenset("""
    props_c17/bench01a props_junk/wood_crate001a props_c17/oildrum001
    props_canal/boat001a props_canal/boat001b props_docks/channelmarker01a
    props_junk/wood_pallet001a props_borealis/bluebarrel001 props_junk/trafficcone001a
    props_junk/gascan001a props_junk/propane_tank001a props_junk/glassjug01
    props_junk/wood_crate002a props_c17/canister01a props_c17/tools_wrench01a
    props_junk/metalbucket01a props_junk/sawblade001a props_c17/furnituretable002a
    props_lab/reciever01b props_lab/monitor01b props_c17/consolebox01a
""".split())

# Continue the tour after stop 36. Coordinates are relative to the quay gate.
def signs(Sign):
    rows = []

    def add(x, y, angle, title, first, second, *, wall=None):
        rows.append(Sign(x + X, y + Y, wall or 54, angle, title, first, second,
                         "wall" if wall else "posts"))

    add(-274, 146, 180, "Lantern Quay", "Walk through the arch.", "Find the striped beacon.", wall=67)
    add(20, -136, 0, "Brickwork", "Follow the brick rows", "up to the stone arch.", wall=67)
    add(195, -170, 72, "Sun & shade", "Trace a rafter's shadow.", "Where does it soften?")
    add(482, -168, 112, "Leaf edges", "Look through the ivy.", "Find sky between leaves.")
    add(553, 156, -90, "Still basin", "Find the upside-down", "tower in the water.")
    add(1002, 158, -100, "Dressed stone", "Trace the joints along", "the stone rim of the pool.")
    add(1382, 271, -90, "Pier timber", "Follow the wood grain", "to a mooring cleat.")
    add(1513, 558, 180, "Tidal water", "Watch the dinghy bob", "over the shallow tiles.")
    add(1724, 150, -90, "Shallows", "Trace the tiles below.", "Climb out at 46.")
    # Keep the whole 96-unit landing clear for swimmers coming up the steps.
    add(2124, 141, -90, "Dive stairs", "Swim past the posts.", "See stripes fade to blue.")
    add(3038, 449, -90, "Spillway", "Follow the falling water", "to the foam at its base.")
    add(3190, 917, 180, "Sea haze", "Look along the channel.", "Which posts fade first?")
    add(3130, -315, 145, "Wet apron", "Find where the bricks", "stop reflecting the sky.")

    add(2650, -859, 90, "Clear plate", "Step sideways. Watch", "the ribs shift in the glass.")
    add(2472, -859, 90, "Tinted pane", "Compare the cans behind", "clear and amber glass.")
    add(2472, -1003, -90, "Two sides", "Walk round the case.", "Find the same fuel can.")
    add(2708, -493, -90, "Storm damage", "Focus on the grime,", "then the roofs beyond.")
    add(2416, -493, -90, "Frosted glass", "Which pane blurs the", "roofs across the water?")
    add(2100, -848, 90, "Round lens", "Follow a stripe through", "the ball. See it curve.")
    add(1724, -1090, 90, "Signal window", "Match the coloured light", "to the panes above.")
    add(1890, -489, -90, "Signal blade", "Look through the red fin,", "then past its edge.")
    add(1520, -489, -90, "Sail curtain", "Look for the window", "through the fabric folds.")
    add(1418, -919, 65, "Velvet", "Look along the velvet.", "See its fibres catch light.")

    add(1154, -586, -90, "Glazed tile", "Follow a grout line", "around the tiled counter.")
    add(1018, -489, -90, "Polished floor", "Look down. Find the", "windows in the floor.")
    add(1232, -1138, 90, "Silver mirror", "Compare the crate", "with its mirror image.")
    add(825, -1124, 90, "Moving hoist", "Follow the crate and", "its moving shadow.")
    add(690, -560, -90, "Brushed steel", "Look along the steel.", "Find fine brush marks.")
    add(473, -560, -90, "Chrome", "Find a strip of sky", "on each curved tank.")
    add(355, -797, 0, "Round reflector", "Move past the ball. See", "the room bend around it.")
    add(345, -1110, 33, "Glossy plastic", "Sidestep. Watch a glint", "cross the red bottle.")
    # Keep the centre drum reachable with the physics gun from the aisle.
    add(459, -1196, 76, "Loose cargo", "Lift a drum. Track its", "shadow on the floor.")

    add(700, -1552, -15, "Colour bounce", "Find the shaded block.", "Look for a red tint.")
    add(1050, -2124, 90, "Point light", "See how the wall dims", "away from the lamp.")
    add(1510, -1690, -90, "Colour mix", "Find the purple patch", "where red meets blue.")
    add(1638, -2113, 90, "Spotlight", "Trace the edge of the", "light around the winch.")
    # West of the brick return, clear of the projected pattern. Keep the two
    # following boards on the approach side of the light shafts.
    add(1819, -1679, -102, "Grate shadow", "Look up from the grid", "to the grate casting it.")
    add(2240, -1927, 111, "Boiler dust", "Look across the beams.", "See dust catch the light.")
    add(2483, -1993, 104, "Single beam", "Follow the blue beam", "to the valve below.")
    add(3180, -2122, 132, "Sky terrace", "Compare the skyline", "by day and at midnight.")
    add(3310, -1836, 180, "Moon watch", "Set a full moon at spawn.", "Find it above the quay.")
    return rows


# All VMTs reference mounted game art or the unmodified scans in assets/.
# Nothing here rasterises an albedo, mask, normal, lettering or light cookie.
FINISH = {
    # texture, scale, surface, tint, reflection strength, opacity
    "iron": (IRON, .25, "metal", ".22 .26 .29", .16, 1),
    "chalk": (LIME, .34, "concrete", "1.5 1.48 1.38", 0, 1),
    "red": (CAST, .32, "concrete", "1.28 .19 .09", 0, 1),
    "deck": (NS+"hinoki_planks", .22, "wood", ".69 .62 .56", .065, 1),
    "lamp": ("models/debug/debugwhite", .25, "glass", "1 .79 .49", 0, 1),
    "clear": ("models/debug/debugwhite", .25, "glass", "1 1 1", .14, .035),
    "teal": ("models/debug/debugwhite", .25, "glass", ".005 .32 .82", .2, .79),
    "gold": ("models/debug/debugwhite", .25, "glass", "1 .38 .009", .2, .62),
    "ruby": ("models/debug/debugwhite", .25, "glass", ".84 .009 .01", .2, .79),
    "broken": ("glass/glasswindow018a_cracked", 1.21, "glass", ".52 .65 .75", .24, 1),
    "grime": ("decals/proddirta", .52, "default", ".42 .33 .2", 0, .74),
    "plastic": ("phoenix_storms/plastic", .18, "plastic", "1.4 .064 .025", .91, 1),
    "velvet": (NS+"velour_velvet", .12, "carpet", "1 1 1", 0, 1),
    "sail": (NS+"velour_velvet", .28, "cloth", "1.6 1.34 .86", 0, .88),
    "wet": (PAVERS, .1875, "concrete", ".5 .57 .63", .84, 1),
    "tile": (NS+"long_white_tiles", .22, "tile", ".49 .62 .7", .72, 1),
    "steel": ("phoenix_storms/white_brushes", .34, "metal", ".84 .89 .92", .61, 1),
    "whisper_steel": ("phoenix_storms/grey_steel", .4, "metal", "1.12 1.18 1.24", .56, 1),
    "whisper_stone": (NS+"concrete_wall_005", .43, "concrete", ".74 .77 .82", .045, 1),
    "chrome": ("phoenix_storms/chrome", .25, "metal", ".36 .39 .44", 1, 1),
    "foam": ("effects/splashwake4", .55, "default", "1.5 2 2.4", 0, .68),
    "spray": ("models/debug/debugwhite", .19, "glass", ".45 .78 .89", .25, .48),
    "mist": ("particle/particle_smokegrenade", 90, "default", "2.9 3.8 4.5", 0, .24),
    "shaft": ("particle/particle_smokegrenade", 2, "default", ".83 .66 .41", 0, .023),
    "beam": ("particle/particle_smokegrenade", 2, "default", ".37 .57 .87", 0, .025),
}
SCALES = {NS+"quay_"+name: values[1] for name, values in FINISH.items()}
SCALES.update({BRICK: .25, ROOF: .4, NS+"still": .25, NS+"tide": .25})

# Align the premade alpha masks with their physical extents. A single mist
# sprite stretches along the whole breakwater, fading out above the horizon.
UV = {
    NS+"quay_mist": (90, 12, 43, 32),
    NS+"quay_grime": (.55, .28, -105, 75),
    NS+"quay_broken": (1.1, 1.08, -88, 27),
    NS+"quay_foam": (.53, .59, -62, 227),
    NS+"quay_shaft": (8.7, 5.4, 25, 50),
    NS+"quay_beam": (6, 5.4, 33, 50),
}


def materials(stage, base):
    for name, (tex, _, surface, tint, gloss, alpha) in FINISH.items():
        shader = "UnlitGeneric" if name in ("lamp", "shaft", "beam", "mist", "foam") else "LightmappedGeneric"
        pairs = {"$basetexture": tex, "$color": f"[{tint}]", "$surfaceprop": surface}
        if gloss:
            pairs.update({"$envmap": "env_cubemap", "$envmaptint": f"[{gloss} {gloss} {gloss}]"})
        if alpha < 1 or name == "broken":
            pairs.update({"$translucent": 1, "$alpha": alpha})
        if name == "spray":
            pairs["$bumpmap"] = "particle/water/watersplash_001a_normal"
        if name in ("mist", "shaft", "beam", "foam", "sail", "grime"):
            pairs["$nocull"] = 1
        if name in ("shaft", "beam"):
            pairs["$additive"] = 1
            pairs["%compilenonsolid"] = 1
        contents = "".join(f'\t"{k}" "{v}"\n' for k, v in pairs.items())
        if name == "foam":
            contents += ('\t"Proxies"\n\t{\n\t\t"TextureScroll"\n\t\t{\n'
                         '\t\t\t"texturescrollvar" "$basetexturetransform"\n'
                         '\t\t\t"texturescrollrate" "-0.54"\n\t\t\t"texturescrollangle" "90"\n\t\t}\n\t}\n')
        (stage / f"quay_{name}.vmt").write_text(f'"{shader}"\n{{\n{contents}}}\n')
    (stage / "quay_silver.vmt").write_text(base["mirror"].replace(NS+"mirror", "dev/flat_normal"))
    # Live refracting water for the spillway and its wake. The waves are
    # stock animated normals, the streaks are Valve's splash texture.
    (stage / "quay_fall.vmt").write_text('''"Refract"
{
    "$model" 1
    "$normalmap" "dev/water_normal"
    "$refractamount" ".08"
    "$refracttint" "[.58 .86 .94]"
    "$surfaceprop" "water"
    "$nocull" 1
    "Proxies"
    {
        "AnimatedTexture"
        {
            "animatedtexturevar" "$normalmap"
            "animatedtextureframenumvar" "$bumpframe"
            "animatedtextureframerate" "30"
        }
        "TextureScroll"
        {
            "texturescrollvar" "$bumptransform"
            "texturescrollrate" "-1.08"
            "texturescrollangle" "90"
        }
    }
}
''')
    for kind in ("still", "tide"):
        for suffix in ("", "_beneath"):
            vmt = base["water"+suffix].replace(NS+"water_beneath", NS+kind+"_beneath")
            if kind == "still":
                vmt = vmt.split('\t"Proxies"')[0].replace("dev/water_normal", "dev/flat_normal") + "}\n"
            else:
                vmt = vmt.replace("1800", "815").replace("40 92 104", "25 109 129")
            (stage / f"{kind}{suffix}.vmt").write_text(vmt)


def position(x, y, z):
    return f"{X+x:g} {Y+y:g} {z:g}"


def loft(a, b):
    """Convex prism or frustum, with corresponding rings of corners."""
    return [a, b] + [[a[i-1], a[i], b[i], b[i-1]] for i in range(len(a))]


class Quay:
    def __init__(self, m, box, faced):
        self.map, self.box, self.faced = m, box, faced
        self.details = []

    def cube(self, l, s, b, r, n, t):
        assert l < r and s < n and b < t, (l, s, b, r, n, t)
        return self.box(X+l, Y+s, b, X+r, Y+n, t)

    def wall(self, mat, *bounds):
        self.map.world.append(self.map.solid(self.cube(*bounds), mat))

    def trim(self, mat, *bounds):
        self.details.append(self.map.solid(self.cube(*bounds), mat))

    def shape(self, mat, a, b):
        rings = [[(X+x, Y+y, z) for x, y, z in face] for face in (a, b)]
        self.details.append(self.map.solid(loft(*rings), mat))

    def column(self, mat, x, y, z0, z1, r0, r1=None, count=12):
        def ring(z, r):
            return [(x+round(r*math.cos(math.tau*(i+.5)/count), 2),
                     y+round(r*math.sin(math.tau*(i+.5)/count), 2), z) for i in range(count)]
        self.shape(mat, ring(z0, r0), ring(z1, r1 or r0))

    def entity(self, classname, x, y, z, **values):
        self.map.entity(dict(classname=classname, origin=position(x, y, z),
                             **{k: str(v) for k, v in values.items()}))

    def prop(self, name, x, y, z, yaw=0, solid=False, kind="prop_static", **extra):
        if kind == "prop_static" and name in FIXED_MODELS:
            kind = "prop_dynamic_override"
            extra["DisableBoneFollowers"] = 1
        self.entity(kind, x, y, z, model="models/"+name+".mdl",
                    angles=yaw if isinstance(yaw, str) else f"0 {yaw} 0", skin=0,
                    solid=6 if solid else 0, fademindist=-1, **extra)

    def lamp(self, x, y, z, colour, power, cone=None, pitch=90, yaw=0):
        data = {"_light": f"{colour} {power}", "_lightHDR": "-1 -1 -1 1",
                "_lightscaleHDR": 1, "_quadratic_attn": 1, "_linear_attn": 0}
        if cone:
            data.update(angles=f"{pitch} {yaw} 0", pitch=-pitch,
                        _cone=cone, _inner_cone=int(cone*.79), _exponent=2)
        self.entity("light_spot" if cone else "light", x, y, z, **data)

    def pendant(self, x, y, z, top, power, cone=None, colour="255 202 142"):
        self.trim(DARK, x-1, y-1, z, x+1, y+1, top)
        self.prop("props_c17/light_domelight02_on", x, y, z)
        self.column(GLOW, x, y, z-9, z-6, 7, count=8)
        self.lamp(x, y, z-13, colour, power, cone)

    def arch(self, x, y, spring, radius, depth, east=False, mat=CREAM):
        # Radial voussoirs over the doors and the lancet lights.
        def point(a, r, side):
            s, h = round(r*math.cos(a), 2), round(r*math.sin(a), 2)
            return (x+side, y+s, spring+h) if east else (x+s, y+side, spring+h)
        for i in range(9):
            def face(side):
                return [point(math.pi*j/9, r, side) for j, r in (
                    (i, radius), (i, radius+14), (i+1, radius+14), (i+1, radius))]
            self.shape(STONE if i == 4 else mat, face(-depth), face(depth))

    def gate(self):
        w, t, p = self.wall, self.trim, self.prop
        # The west wall of this sky volume and the east wall of the original
        # garden have matching openings. The passage itself seals the gap.
        for bounds in [
            (-16, -2768, -272, 0, -72, 1040), (-16, 72, -272, 0, 2192, 1040),
            (-16, -72, 176, 0, 72, 1040), (4608, -2768, -272, 4624, 2192, 1040),
            (0, -2768, -272, 4608, -2752, 1040), (0, 2176, -272, 4608, 2192, 1040),
            (0, -2752, 1024, 4608, 2176, 1040)
        ]:
            w(SKY, *bounds)
        w(VOID, 0, -2752, -272, 4608, 2176, -256)
        w(PAVERS, -256, -72, -272, 0, 72, 0)
        w(BRICK, -256, -96, 0, 0, -72, 176)
        w(BRICK, -256, 72, 0, 0, 96, 176)
        w(CAST, -256, -96, 176, 0, 96, 208)
        for x in (-264, 8):
            for a, b in ((-212, -72), (72, 212)):
                t(BRICK, x-8, a, 0, x+8, b, 230)
                t(STONE, x-11, a, 0, x+11, b, 23)
                t(CREAM, x-12, a, 210, x+12, b, 222)
            t(BRICK, x-8, -72, 176, x+8, 72, 230)
            t(DARK, x-16, -220, 230, x+16, 220, 239)
            self.arch(x, 0, 102, 72, 13, True)
            for y in (-80, 80):
                t(CREAM, x-13, y-8, 0, x+13, y+8, 102)
                t(STONE, x-16, y-12, 96, x+16, y+12, 106)
        self.pendant(-128, 0, 148, 176, 380)
        for x in (-208, -48):
            t(DARK, x-4, -72, 161, x+4, 72, 176)
            for y in (-68, 68):
                t(DARK, x-4, y-4, 0, x+4, y+4, 161)
        # Buttresses and coping continue around the land end of the quay.
        for y in (-206, -86, 86, 206):
            t(STONE, -288, y-9, 0, -273, y+9, 36)
            t(CREAM, -284, y-7, 36, -273, y+7, 213)
        for y in (248, 498, 748, 998):
            t(BRICK, 0, y-124, 0, 20, y+124, 103)
            t(CREAM, 0, y-125, 103, 23, y+125, 112)
            t(STONE, 0, y-125, 0, 29, y-99, 120)
            p("props_foliage/shrub_01a", 57, y-58, 0, y)
        for x, y, z in ((-275, -150, 114), (-275, 147, 114), (27, 150, 108)):
            p("props_c17/light_domelight02_on", x, y, z)
            self.lamp(x-12 if x<0 else x+12, y, z-15, "255 198 127", 96)
        # Work yard on the west boundary, portico and a tree-lined forecourt.
        for l, r in ((90, 258), (367, 535)):
            t(STONE, l, -374, 0, r, -230, 15)
            t(DECK, l+6, -368, 15, r-6, -236, 17)
            p("props_foliage/tree_deciduous_01a" if l == 90 else "props_foliage/tree_deciduous_03a",
              l+76, -306, 15, l)
            p("props_c17/bench01a", l+80, -210, 20, 90, True)
            for dx, dy in ((29, -333), (104, -310), (133, -259)):
                p("props_foliage/shrub_01a", l+dx, dy, 14, dx*5)
        p("props_foliage/ivy_01", 420, -184, 52, 90)
        p("props_foliage/ivy_01", 256, -187, 64, -90)
        for x in (74, 310, 550):
            t(CREAM, x-9, -195, 0, x+9, -177, 156)
            t(STONE, x-15, -201, 0, x+15, -171, 26)
            t(STONE, x-15, -201, 147, x+15, -171, 157)
        t(OAK, 50, -194, 157, 575, -178, 172)
        t(OAK, 50, -111, 157, 575, -95, 172)
        for x in range(60, 571, 42):
            t(CEDAR, x, -212, 172, x+9, -80, 183)
        for x, y, a in ((64, 155, -10), (118, 139, 17), (80, 105, 4), (92, 130, 8)):
            p("props_junk/wood_crate001a", x, y, 60 if x==92 else 20, a, True)
        p("props_c17/oildrum001", 146, 99, 0, 30, True)

    def coast(self):
        w, t, p = self.wall, self.trim, self.prop
        def pool(l, s, r, n, floor, mat, style="tide"):
            w(mat, l, s, -256, r, n, floor)
            w(self.faced(up=NS+style, other=VOID), l, s, floor, r, n, -8)
        # The promenade follows the inlet all the way round the boiler house.
        for l, r, mat in [(0, 608, PAVERS), (608, 1312, STONE), (1312, 1712, DECK),
                        (1712, 2456, CONCRETE), (2456, 2944, STONE)]:
            w(mat, l, -384, -256, r, 192, 0)
        for l, r, mat in [(0, 224, CAST), (224, 1328, NS+"quay_tile"), (1328, 2224, DECK),
                        (2224, 2832, NS+"long_white_tiles"), (2832, 2944, STONE)]:
            w(mat, l, -1408, -256, r, -384, 0)
        w(CAST, 0, -2256, -256, 2944, -1408, 0)
        w(PAVERS, 0, -2752, -256, 2944, -2256, 0)
        for s, n, mat in [(-2752, -2136, DECK), (-2136, -1328, STONE), (-1328, -896, PAVERS),
                        (-896, -176, NS+"quay_wet"), (-176, 192, PAVERS), (192, 1024, CAST)]:
            w(mat, 2944, s, -256, 3376, n, 0)
        w(STONE, 0, 192, -256, 384, 1024, 0)
        pool(384, 192, 1344, 1024, -112, STONE, "still")
        w(DECK, 1344, 192, -256, 1536, 1024, 0)
        pool(1536, 192, 1904, 1024, -40, NS+"long_white_tiles")
        pool(1904, 192, 2944, 1024, -200, STONE)
        w(CAST, 0, 1024, -256, 3376, 2176, 0)
        pool(3376, -2752, 4608, 2176, -208, CAST)
        for x in (384, 1344, 1944):
            for j in range(1, (8 if x != 1944 else 13)):
                left = x if x!=1344 else x-96
                t(STONE, left, 192+16*(j-1), -112 if x!=1944 else -200, left+96, 192+16*j, -14*j)
        for j in range(1, 14):
            t(STONE, 3376+(j-1)*16, -2064, -208, 3376+j*16, -1952, -14*j)
        # Three submerged distance references, plus a mooring pile at the lip.
        for i in range(4):
            xx, yy = 2144+i*185, 415+i*113
            self.column(DARK, xx, yy, -200, 46, 12, count=8)
            for z in (-154, -102, -50, 2):
                self.column(CREAM, xx, yy, z, z+12, 13, count=8)
            self.column(RED, xx, yy, 34, 48, 13, count=8)
            p("props_wasteland/rockcliff01c", xx+36, yy+22, -190, 95*i)
        for x in (495, 782, 1069, 1293, 1558, 1858, 2108, 2430, 2752):
            p("props_docks/dock01_cleat01a", x, 179, 0)
        for x in (1355, 1524):
            for y in (320, 520, 720, 920):
                p("props_docks/dock01_pole01a_128", x, y, -23)
                self.column(CREAM, x, y, 27, 34, 9, count=8)
        for x, y, a in [(885, 885, 20), (1234, 644, 75), (2676, 367, -12)]:
            p("props_canal/boat001b" if x==1234 else "props_canal/boat001a", x, y, -7, a, True)
        p("props_canal/boat001a", 1755, 678, -7, 68, kind="prop_dynamic_override",
          targetname="quay_dinghy", DisableBoneFollowers=1)
        for x, y, z in [(1596, 869, -2), (2409, 699, -21), (2850, 222, -5), (1074, 991, -6)]:
            p("props_wasteland/buoy01", x, y, z, 30)
        t(STONE, 524, 172, 0, 1248, 192, 7)
        for x in range(560, 1240, 164):
            t(CREAM, x-5, 179, 7, x+5, 191, 35)
        t(DARK, 536, 182, 35, 1248, 188, 39)
        for x, y, a in [(1364, 864, 175), (1378, 793, 3), (1468, 890, 15)]:
            p("props_c17/oildrum001", x, y, 0, a, True)
        p("props_canal/winch02", 1469, 995, 0, -90, True)
        self.beacon()
        self.sluice()
        self.breakwater()

    def pitched(self, x, y, width, length, eave, rise, mat):
        # Gable with bargeboards, exposed ridge and continuous sheet roofing.
        l, r, back = x-width/2, x+width/2, y+length
        self.trim(mat, l, y, 0, r, back, eave)
        for side in (-1, 1):
            edge = x+side*width/2
            def triangle(v):
                return [(edge, v, eave), (x, v, eave), (x, v, eave+rise)]
            self.shape(mat, triangle(y), triangle(back))
            def roof(v):
                return [(edge+side*12, v, eave-4), (x, v, eave+rise), (x, v, eave+rise+8),
                        (edge+side*12, v, eave+4)]
            self.shape(ROOF, roof(y-14), roof(back+14))
            self.trim(CREAM, edge-6, y-8, 0, edge+6, y, eave)
        self.trim(DARK, x-5, y-17, eave+rise+6, x+5, back+17, eave+rise+14)
        self.trim(CREAM, l, y-6, eave-14, r, y, eave-2)
        self.trim(IRON, x-42, y-4, 0, x+42, y, 95)
        for side in (-1, 1):
            a = x+side*width*.32
            self.trim(CREAM, a-29, y-5, 43, a+29, y, 105)
            self.trim(DARK, a-25, y-7, 47, a+25, y-5, 101)
            self.trim(GOLD, a-24, y-12, 48, a+24, y-9, 100)
            self.trim(CREAM, a-2, y-14, 48, a+2, y-12, 100)
        self.trim(BRICK, x+52, y+88, eave-8, x+86, y+122, eave+rise+54)
        self.trim(STONE, x+48, y+84, eave+rise+54, x+90, y+126, eave+rise+62)

    def beacon(self):
        t, p, c = self.trim, self.prop, self.column
        x, y = 800, 1312
        for z0, z1, a, b, mat in [(0, 43, 199, 186, STONE), (43, 72, 154, 144, DARK),
                (72, 216, 144, 122, CREAM), (216, 323, 122, 106, RED), (323, 440, 106, 88, CREAM),
                (440, 488, 88, 82, RED), (488, 509, 90, 125, DARK), (509, 520, 126, 126, CREAM),
                (520, 539, 76, 76, RED), (539, 636, 61, 61, GOLD), (636, 649, 91, 91, DARK),
                (649, 708, 94, 12, RED), (708, 733, 9, 7, DARK)]:
            c(mat, x, y, z0, z1, a, b)
        c(GLOW, x, y, 545, 629, 38)
        self.lamp(x, y-71, 580, "255 192 99", 750)
        for j in range(12):
            dx, dy = math.cos(j*math.pi/6), math.sin(j*math.pi/6)
            for radius, high, size in ((72, 636, 4), (116, 562, 2)):
                a, b = round(x+dx*radius), round(y+dy*radius)
                t(DARK, a-size, b-size, 520, a+size, b+size, high)
            a, b = math.pi*j/6, math.pi*(j+1)/6
            def rail(z):
                return [(x+math.cos(angle)*r, y+math.sin(angle)*r, z)
                        for angle, r in ((a, 114), (a, 118), (b, 118), (b, 114))]
            self.shape(DARK, rail(559), rail(564))
        for z, dist in [(132, 135), (249, 118), (366, 100)]:
            t(DARK, x-12, y-dist-5, z, x+12, y-dist+12, z+49)
            t(GLOW, x-8, y-dist-6, z+5, x+8, y-dist-5, z+44)
        self.pitched(1196, 1204, 332, 390, 131, 85, CEDAR)
        self.pitched(345, 1344, 384, 462, 152, 91, BRICK)
        for i, (l, r) in enumerate([(224, 1156), (544, 1110), (968, 1080), (1452, 1085), (1748, 1112)]):
            p("props_foliage/tree_deciduous_01a" if i%2==0 else "props_foliage/tree_deciduous_03a",
              l, r, 0, i*103)
        for l, r in [(450, 1067), (815, 1122), (1054, 1076), (172, 1370)]:
            p("props_wasteland/rockcliff01b", l, r, -26, l)
        p("props_wasteland/boat_fishing01a", 2259, 1425, 110, 87, kind="prop_dynamic_override",
          DisableBoneFollowers=1)
        for i in range(3):
            self.pitched(2070+i*509, 1700, 456, 390, 260+i*26, 121, (IRON, BRICK, CREAM)[i])
        for a, b in ((2375, 1965), (2512, 2040)):
            c(BRICK, a, b, 0, 730, 66, 33)
            for z in (450, 553, 656, 720):
                c(CREAM, a, b, z, z+19, 69-z*.045)

    def sluice(self):
        t, p = self.trim, self.prop
        # The sluice hangs off the east bank, with a pair of flanking pier
        # heads and a winch over the lip. The spray falls into the tide.
        t(BRICK, 2716, 704, -200, 2944, 1012, 142)
        t(STONE, 2696, 694, 142, 2944, 1024, 156)
        t(DARK, 2702, 683, -200, 2890, 704, 144)
        for a in (2716, 2856):
            t(CREAM, a-16, 662, -200, a+16, 711, 178)
            t(DARK, a-22, 654, 164, a+22, 716, 176)
            p("props_canal/winch02", a, 731, 156, -90)
        t(IRON, 2728, 654, 113, 2844, 682, 126)
        t(NS+"quay_spray", 2734, 650, -10, 2838, 657, 126)
        p("hunter/plates/plate3x3", 2786, 642, 57, "90 -90 0", kind="prop_dynamic_override",
          targetname="quay_fall", DisableBoneFollowers=1)
        for x in (2720, 2852):
            t(STONE, x-11, 632, -20, x+11, 661, 128)
        t(DARK, 2708, 629, 117, 2864, 654, 135)
        # Course of the current at the tail of the drop.
        p("hunter/plates/plate3x3", 2786, 565, -8, 0, kind="prop_dynamic_override",
          targetname="quay_fall", DisableBoneFollowers=1)
        # Stagger the short spray streaks below the lip. The Lua driver
        # recycles them underwater, with a separate arc for each outlet.
        for x in (2746, 2767, 2788, 2809, 2830):
            for z in (18, 93):
                p("hunter/plates/plate05x1", x, 636, z, "90 -90 90", kind="prop_dynamic_override",
                  targetname="quay_spray", DisableBoneFollowers=1)
        self.shape(NS+"quay_foam",
                   [(2728, 644, -6), (2728, 596, 4), (2728, 644, 22)],
                   [(2844, 644, -6), (2844, 596, 4), (2844, 644, 22)])
        for j in range(3):
            self.entity("env_steam", 2750+36*j, 616, 0, angles="-72 -90 0", InitialState=1,
                        Type=0, SpreadSpeed=29, Speed=67, StartSize=9, EndSize=42, Rate=18,
                        JetLength=56, rendercolor="208 237 244", renderamt=118, RollSpeed=5)
        self.arch(2786, 655, 155, 63, 8, mat=DARK)
        for a in (2714, 2858):
            t(DARK, a-6, 648, 129, a+6, 662, 164)
        p("props_pipes/valvewheel001", 2882, 661, 91, "90 -90 0")
        for x in (2740, 2832):
            p("props_pipes/valve002", x, 746, 156, 15)
        p("props_canal/generator01", 3109, 1211, 73, -130)

    def breakwater(self):
        t, p = self.trim, self.prop
        for i in range(7):
            a = 3610+(i%3)*94
            b = -2396+689*i
            p("props_docks/piling_cluster01a", a, b, -41, i*49)
            p("props_docks/channelmarker01a", a, b, 78, i*51)
            p("props_wasteland/buoy01", a-143, b-172, -12, i*17)
        p("props_wasteland/boat_fishing01a", 4076, -987, 104, 18, kind="prop_dynamic_override",
          DisableBoneFollowers=1)
        for y, z, a, model in [(-2580, -68, 12, "05a"), (-2270, -165, 74, "_cluster01b"),
                            (-1390, -104, 65, "_cluster03c"), (-127, -188, 103, "06i"),
                            (301, -79, 19, "_cluster02b"), (870, -129, 60, "_cluster03c"),
                            (1534, -92, 103, "_cluster01a"), (2010, -108, 142, "05a")]:
            p("props_wasteland/rockcliff"+model, 4470, y, z, a)
        # Fog controller for the native view. Haze layers sit out beyond the
        # navigation channel, off the playable quay and clear of the garden.
        self.entity("env_fog_controller", 3250, 1100, 184, spawnflags=1, fogenable=1,
                    fogcolor="168 192 207", fogcolor2="185 198 220", fogstart=1800,
                    fogend=7000, fogmaxdensity=.45, farz=-1)
        for x in (3912, 4298, 4400):
            t(self.faced(west=NS+"quay_mist"), x, -2740, -7, x+1, 2160, 382)
        for y in range(-2660, 1900, 260):
            if -2180 <= y <= -1920:
                continue
            t(DARK, 3344, y, 0, 3351, y+7, 42)
            t(DARK, 3345, y, 38, 3350, y+260, 42)
            t(CREAM, 3344, y, 32, 3351, y+7, 37)
        for x, y, a in ((3272, -1000, 0), (3260, -1580, 0), (3010, -2020, 0), (3210, -2430, 90)):
            p("props_c17/bench01a", x, y, 20, a, True)
        for y in (-2412, -1300, -208, 928):
            self.column(DARK, 3310, y, 0, 190, 5, 4, 8)
            self.column(DARK, 3310, y, 0, 32, 12, 9, 8)
            self.column(GLOW, 3310, y, 191, 219, 10, count=8)
            self.column(DARK, 3310, y, 218, 231, 20, 3, 8)
            self.lamp(3290, y, 203, "255 195 104", 290)
        for y in (-686, -416):
            p("props_junk/wood_pallet001a", 3220, y, 5, 13, True)
            for x, dy in ((3209, -15), (3236, 9), (3207, 17)):
                p("props_borealis/bluebarrel001", x, y+dy, 35, 19, True)
        p("props_junk/trafficcone001a", 3178, -755, 15, -9, True)
        p("props_junk/trafficcone001a", 3130, -712, 15, 12, True)

    def workshops(self):
        w, t, p = self.wall, self.trim, self.prop
        # Two adjoining sheds, clerestory bays, a long harbour window and
        # a south-facing gable for coloured light.
        w(BRICK, 224, -1408, 0, 248, -384, 248)
        w(BRICK, 2808, -1408, 0, 2832, -864, 248)
        w(BRICK, 2808, -624, 0, 2832, -384, 248)
        w(BRICK, 2808, -864, 168, 2832, -624, 248)
        w(BRICK, 1304, -1408, 0, 1328, -834, 240)
        w(BRICK, 1304, -606, 0, 1328, -384, 240)
        w(BRICK, 1304, -834, 168, 1328, -606, 240)
        w(BRICK, 248, -1408, 0, 739, -1384, 240)
        w(BRICK, 932, -1408, 0, 1556, -1384, 240)
        w(BRICK, 1956, -1408, 0, 2808, -1384, 240)
        w(BRICK, 739, -1408, 128, 932, -1384, 240)
        w(BRICK, 1556, -1408, 0, 1956, -1384, 20)
        w(BRICK, 1556, -1408, 209, 1956, -1384, 240)
        # Recess to give the signal glass a sun path above the boiler roof.
        for x in (1556, 1688, 1820):
            for i, mat in enumerate(((TEAL, GOLD, RUBY), (RUBY, TEAL, GOLD), (GOLD, RUBY, TEAL))[(x-1556)//132]):
                t(mat, x+4, -1399, 24+i*61, x+128, -1393, 81+i*61)
            t(DARK, x, -1402, 20, x+4, -1390, 209)
            t(DARK, x+128, -1402, 20, x+132, -1390, 209)
            for z in range(20, 208, 61):
                t(DARK, x+4, -1402, z, x+128, -1390, z+4)
            self.arch(x+66, -1380, 133, 57, 6, mat=CREAM)
        for x, y, r in [(2828, -744, 116), (1316, -720, 110)]:
            self.arch(x, y, 102, r, 12, True)
            for side in (-1, 1):
                a = y+side*(r+8)
                t(CREAM, x-12, a-8, 0, x+12, a+8, 106)
        # Window frames line up with the roof trusses, not the placards.
        for x, r in ((248, 1304), (1328, 2808)):
            w(OAK, x, -1384, 240, r, -384, 258)
            w(BRICK, x, -408, 0, r, -384, 32)
            w(BRICK, x, -408, 170, r, -384, 240)
            t(CREAM, x, -416, 29, r, -377, 36)
            t(CREAM, x, -416, 162, r, -377, 170)
            t(DARK, x, -428, 227, r, -351, 246)
            for y in (-1372, -1128, -884, -640):
                t(CEDAR, x, y, 220, r, y+11, 240)
            for a in range(x+86, r-12, 252):
                t(CEDAR, a, -1384, 208, a+13, -399, 225)
                t(DARK, a, -439, 172, a+13, -404, 208)
                if not (739 < a < 932 or 1556 < a < 1956):
                    t(DARK, a, -1384, 0, a+13, -1350, 208)
                t(IRON, a, -960, 257, a+13, -381, 273)
        for j, (a, b) in enumerate([(248, 490), (490, 765), (765, 1024), (1024, 1304),
                                  (1328, 1616), (1616, 1912), (1912, 2208), (2208, 2504), (2504, 2808)]):
            t(BRICK, a, -419, 0, a+23, -363, 226)
            t(CREAM, a-3, -423, 151, a+26, -359, 165)
            frame = NS+"quay_broken" if j==8 else CLEAR
            if j == 8:
                t(self.faced(south=NS+"quay_grime"), a+24, -407, 36, b, -405, 161)
            for l, r in [(a+23, (a+b)//2), ((a+b)//2+5, b)]:
                if j==7 and l==a+23:
                    p("hunter/plates/plate3x3", (l+r)//2, -396, 99, "90 -90 0", True,
                      "prop_dynamic_override", targetname="quay_frost", DisableBoneFollowers=1)
                else:
                    t(frame, l, -399, 36, r, -393, 162)
            t(DARK, (a+b)//2, -403, 36, (a+b)//2+5, -386, 162)
            t(DARK, a+23, -402, 123, b, -387, 128)
            t(STONE, a, -424, 0, a+23, -360, 24)
            if j in (0, 2, 4, 6, 8):
                p("props_c17/awning001a", (a+b)//2, -367, 156, 90)
                p("props_c17/bench01a", (a+b)//2, -330, 20, 90, True)
        for x in (504, 1138, 1580, 2196, 2710):
            p("props_rooftop/chimneypipe01a", x, -994, 329)
        # Loading canopy over the rain-darkened brick.
        t(IRON, 2830, -987, 189, 3044, -504, 202)
        for y in (-966, -534):
            t(DARK, 3011, y, 0, 3025, y+14, 189)
            t(CREAM, 3004, y-7, 0, 3032, y+21, 28)
            t(CEDAR, 2825, y-2, 172, 3048, y+16, 189)
        self.pendant(2942, -752, 166, 189, 650)
        self.glassworks()
        self.fitting_shop()

    def glassworks(self):
        t, p = self.trim, self.prop
        # Double-fronted case. Keep a clear walk entirely around it.
        t(IRON, 2370, -971, 0, 2660, -873, 30)
        t(CEDAR, 2365, -976, 30, 2665, -868, 36)
        for y in (-968, -880):
            t(GOLD, 2373, y, 38, 2505, y+8, 110)
            t(CLEAR, 2510, y, 38, 2656, y+8, 110)
            for x in (2368, 2505, 2656):
                t(DARK, x, y-1, 36, x+5, y+9, 113)
        t(DARK, 2366, -972, 110, 2663, -868, 117)
        for x in (2416, 2563):
            p("props_junk/gascan001a", x, -920, 51, -11)
            p("props_junk/propane_tank001a", x+44, -928, 54, 34)
            self.pendant(x, -921, 178, 220, 292)
        for x in range(2384, 2660, 28):
            t(CREAM, x, -957, 37, x+5, -952, 92)
        # Keep the painted fins beyond the crown sphere's focus. Otherwise
        # one magnified stripe fills almost the entire view through the ball.
        t(CEDAR, 2112, -1048, 0, 2302, -870, 29)
        t(STEEL, 2108, -1050, 29, 2306, -866, 35)
        self.entity("specter_glass", 2207, -910, 65, angles="0 0 0", shape=5, kind=1, size=3.75, frozen=1)
        t(CREAM, 2122, -1034, 35, 2292, -1024, 133)
        for i in range(14):
            x = 2125+i*12
            t(RED if i%2==0 else IRON, x, -1024, 35, x+6, -1021, 133)
        self.pendant(2207, -894, 188, 220, 450)
        # An actual thin filter, suspended by two straps in the sash.
        for x in (1948, 2108):
            t(DARK, x, -470, 36, x+4, -464, 211)
        t(RUBY, 1952, -468, 41, 2108, -464, 141)
        t(DARK, 1944, -473, 141, 2116, -463, 146)
        t(DARK, 1944, -473, 36, 2116, -463, 41)
        # A continuous pleated sheet on the harbour side of the sail loft.
        t(OAK, 1342, -463, 161, 1615, -454, 167)
        for i in range(13):
            def pleat(j):
                x, y = 1348+j*20, -459+13*(j%2)
                return [(x, y, 17), (x, y+4, 17), (x, y+4, 161), (x, y, 161)]
            self.shape(NS+"quay_sail", pleat(i), pleat(i+1))
        self.lamp(1437, -426, 88, "255 222 173", 480)
        t(OAK, 1366, -1160, 0, 1580, -972, 26)
        t(NS+"quay_velvet", 1362, -1164, 26, 1584, -968, 34)
        t(NS+"quay_velvet", 1440, -1133, 34, 1528, -989, 46)
        for x, y in [(1414, -1082), (1398, -1050), (1552, -1115)]:
            p("props_junk/glassjug01", x, y, 34, x)
        for x in (1634, 1946, 2066, 2272, 2434, 2658):
            if x>1956:
                p("props_junk/wood_crate002a", x, -1302, 20, 90, True)
                p("props_c17/canister01a", x+12, -1298, 70)
        for x in (1464, 1904, 2652):
            self.pendant(x, -688, 181, 240, 290)
        # Break up the long run of exposed brick with a timber dado,
        # shelves of blanks and two sets of moulding tools.
        t(CEDAR, 1956, -1384, 0, 2808, -1371, 71)
        t(STEEL, 1956, -1371, 65, 2808, -1356, 71)
        for x in (2100, 2352, 2604):
            t(OAK, x, -1383, 107, x+146, -1360, 112)
            for j in (20, 50, 98):
                p("props_junk/glassjug01", x+j, -1368, 112, x+j)
        for x in (2664, 2732):
            p("props_c17/tools_wrench01a", x, -1367, 71, 41)

    def fitting_shop(self):
        t, p = self.trim, self.prop
        # The overhead trolley carries the hook back and forth along a real
        # girder. Its reflection, floor shadow and payload can be seen together.
        mirror = self.faced(north=NS+"mirror")
        self.map.entity({"classname":"func_reflective_glass", "renderamt":"255",
                         "rendercolor":"255 255 255", "StartDisabled":"0", "Solidity":"2"},
                        [self.map.solid(self.cube(945, -1351, 10, 1288, -1348, 180), mirror)])
        t(CEDAR, 936, -1361, 0, 1297, -1351, 190)
        for z in (2, 180):
            t(DARK, 936, -1352, z, 1297, -1344, z+8)
        for x in (936, 1288):
            t(DARK, x, -1352, 10, x+9, -1344, 180)
        for z in (181, 200):
            t(IRON, 906, -1251, z, 1304, -1227, z+5)
        t(DARK, 906, -1242, 186, 1304, -1236, 200)
        for x in (913, 1263):
            t(IRON, x, -1251, 205, x+12, -1227, 240)
        p("props_c17/pulleyhook01", 1110, -1239, 41, 90, kind="prop_dynamic_override",
          targetname="quay_hoist", DisableBoneFollowers=1)
        self.lamp(1208, -1096, 175, "255 213 157", 1070, 42, 44, -126)
        # A low load is easier to follow in the reflection than the thin
        # lifting cable alone. It never crosses the public walk.
        p("props_junk/wood_crate001a", 1110, -1239, 21, 15, kind="prop_dynamic_override",
          targetname="quay_load", DisableBoneFollowers=1)
        # One continuous workbench under the windows. The legs, tools,
        # motors and reels are deliberately different finishes.
        t(STEEL, 286, -554, 34, 918, -440, 41)
        for x in (301, 582, 886):
            for y in (-540, -470):
                t(DARK, x, y, 0, x+12, y+12, 34)
        for x, y, a in ((815, -525, 20), (831, -509, 117), (709, -519, -89)):
            p("props_c17/tools_wrench01a", x, y, 41, a)
        p("props_canal/winch02", 865, -487, 41, -90)
        p("props_junk/metalbucket01a", 746, -459, 49, 60)
        p("props_junk/sawblade001a", 772, -512, 42, 0)
        def polished(name, x, y, z, finish):
            p(name, x, y, z, 0, True, "prop_dynamic_override", targetname="quay_"+finish,
              DisableBoneFollowers=1)
        for x in (328, 377, 549):
            self.column(NS+"quay_chrome", x, -507, 41, 103, 13, count=16)
            self.column(STEEL, x, -507, 103, 113, 13, 6, count=16)
            p("props_pipes/valvewheel001", x, -507, 113)
        polished("props_junk/propane_tank001a", 578, -503, 59, "chrome")
        self.lamp(547, -623, 137, "255 235 198", 798, 45, 36, 118)
        # Give the sphere bright verticals and differently coloured objects
        # to reflect on its left and right.
        self.column(IRON, 320, -686, 0, 35, 47, 37)
        self.column(STEEL, 320, -686, 35, 40, 44)
        # Polished domed binnacle. Each ring has the true local slope of
        # the reflector so off-axis reflections wrap round its silhouette.
        begin = len(self.details)
        surface = lambda n: NS+"quay_silver" if abs(n[2]) < .999 else VOID
        for i in range(12):
            a, b = (math.pi*(j/12-.5) for j in (i, i+1))
            self.column(surface, 320, -686, 70+30*math.sin(a), 70+30*math.sin(b),
                        max(2, 30*math.cos(a)), max(2, 30*math.cos(b)), 24)
        self.map.entity({"classname":"func_reflective_glass", "renderamt":"255",
                         "rendercolor":"255 255 255", "StartDisabled":"0", "Solidity":"2"},
                        self.details[begin:])
        del self.details[begin:]
        for y in (-617, -755):
            t(CREAM, 250, y, 0, 262, y+10, 151)
            t(GLOW, 262, y+1, 19, 264, y+9, 139)
        t(OAK, 272, -1048, 0, 373, -897, 28)
        t(STEEL, 269, -1051, 28, 376, -894, 33)
        for y in (-1019, -923):
            polished("hunter/misc/sphere075x075", 329, y, 51, "plastic")
        for b, t0, r, s in [(33, 39, 14, 18), (39, 64, 18, 18), (64, 74, 18, 7), (74, 81, 7, 7)]:
            self.column(NS+"quay_plastic", 329, -971, b, t0, r, s, 16)
        self.column(STEEL, 329, -971, 81, 85, 8, count=12)
        self.pendant(374, -958, 146, 224, 504)
        self.lamp(436, -966, 94, "255 227 197", 420, 38, 19, 180)
        self.pendant(429, -662, 167, 220, 670)
        self.pendant(714, -799, 192, 220, 314)
        for i, (x, y) in enumerate([(495, -1277), (562, -1297), (626, -1260)]):
            p("props_c17/oildrum001", x, y, 2, i*90, True, "prop_physics")
        p("props_junk/wood_crate002a", 364, -1280, 20, 19, True)
        p("props_junk/wood_crate001a", 359, -1279, 60, 8, True)
        p("props_junk/wood_pallet001a", 484, -892, 5, 33, True)
        p("props_borealis/bluebarrel001", 488, -898, 36, 21, True)
        p("props_c17/furnituretable002a", 1148, -468, 18, 90, True)
        p("props_lab/reciever01b", 1132, -468, 41, 90)
        p("props_lab/monitor01b", 1169, -468, 44, -90)
        t(NS+"long_white_tiles", 1228, -648, 0, 1298, -432, 111)
        t(STEEL, 1224, -651, 111, 1303, -428, 117)
        p("props_c17/consolebox01a", 1262, -485, 117, -90)
        for y in (-824, -1174):
            p("props_pipes/interiorpipecluster02a", 258, y, 98, 90)
        for y in (-950, -1190):
            p("props_pipes/interiorpipecluster01a", 1294, y, 109, 90)
        for y in (-581, -869, -1157):
            t(IRON, 252, y, 0, 269, y+14, 225)
            t(STONE, 249, y-3, 0, 275, y+17, 28)
        t(DARK, 249, -1380, 178, 262, -409, 186)

    def engine_room(self):
        w, t, p = self.wall, self.trim, self.prop
        # Dogleg light locks at entry and exit. Leave a sun court behind
        # the stained glass, with continuous shaded passage to the turbines.
        w(BRICK, 448, -2256, 0, 472, -1408, 244)
        w(BRICK, 472, -2256, 0, 2816, -2232, 244)
        w(CAST, 472, -2232, 224, 1072, -1408, 244)
        w(CAST, 1072, -2232, 224, 2816, -1648, 244)
        w(BRICK, 1072, -1648, 0, 2816, -1624, 244)
        w(BRICK, 1056, -1624, 0, 1072, -1408, 244)
        w(BRICK, 2816, -2256, 0, 2840, -2032, 244)
        w(BRICK, 2816, -1832, 0, 2840, -1624, 244)
        w(BRICK, 2816, -2032, 135, 2840, -1832, 244)
        w(BRICK, 1072, -1648, 0, 1136, -1552, 244)
        # Knock out sidelights from both doorways with staggered brickwork.
        w(BRICK, 788, -1744, 0, 1056, -1720, 224)
        w(BRICK, 2544, -2024, 0, 2564, -1648, 224)
        w(IRON, 2688, -2232, 0, 2708, -1820, 224)
        w(BRICK, 2072, -2232, 0, 2096, -1924, 224)
        w(BRICK, 1880, -1816, 0, 1904, -1648, 224)
        # Return surfaces are hidden from the source by the shadow board.
        t(RED, 472, -1928, 0, 488, -1484, 183)
        t(CREAM, 496, -1588, 0, 676, -1576, 149)
        t(CREAM, 582, -1706, 0, 604, -1614, 94)
        t(CREAM, 508, -1646, 0, 548, -1601, 52)
        self.lamp(604, -1756, 150, "255 242 219", 1950, 30, 26, 161)
        self.pendant(858, -1560, 154, 224, 97)
        t(CREAM, 680, -2229, 0, 1260, -2214, 184)
        for x in (731, 1225):
            t(DARK, x, -2214, 0, x+13, -2188, 221)
        self.pendant(898, -2132, 121, 224, 535)
        p("props_c17/furnituretable002a", 898, -2132, 18, 90, True)
        p("props_junk/metalbucket01a", 910, -2144, 45)
        for x in (767, 795, 1123):
            p("props_c17/canister01a", x, -2176, 30)
        # A matte white screen faces the coloured lamps.
        t(CREAM, 1120, -1670, 0, 1554, -1648, 202)
        for x, yaw, col in ((1250, 66, "255 27 19"), (1424, 114, "21 76 255")):
            self.lamp(x, -1824, 121, col, 730, 37, 13, yaw)
            p("props_wasteland/light_spotlight01_lamp", x, -1842, 126, f"13 {yaw} 0")
            t(DARK, x-3, -1845, 132, x+3, -1839, 224)
        self.pendant(1506, -2080, 189, 224, 1350, 27, "255 235 196")
        p("props_canal/winch02", 1506, -2080, 0, 29, True)
        p("props_junk/trafficcone001a", 1440, -2132, 15, 12)
        t(STONE, 1394, -2210, 0, 1625, -1980, 2)
        # A live Source projected texture shines through real grating.
        # The metal slats, not a painted grid or a decal, cut the beam.
        t(CREAM, 1648, -1920, 0, 1872, -1652, 2)
        for i in range(-3, 4):
            a = 1760+14*i
            t(DARK, a-2, -1843, 138, a+2, -1743, 142)
        for i in range(-2, 3):
            a = -1793+21*i
            t(DARK, 1712, a-2, 142, 1808, a+2, 146)
        for x in (1711, 1805):
            t(DARK, x, -1844, 138, x+4, -1742, 146)
            t(DARK, x, -1795, 146, x+4, -1791, 224)
        p("props_c17/light_domelight02_on", 1760, -1793, 218)
        self.entity("env_projectedtexture", 1760, -1793, 204, targetname="quay_projection",
                    angles="90 0 0", spawnflags=1, lightfov=62, nearz=6, farz=282,
                    lightcolor="255 228 162 1500", enableshadows=1, lightworld=1,
                    texturename="effects/flashlight001")
        for x in (1164, 1572, 2032, 2404):
            t(DARK, x, -2232, 208, x+12, -1648, 224)
            t(DARK, x, -2232, 0, x+12, -2216, 208)
        for x in (1270, 1490, 1720, 1950):
            p("props_pipes/interiorpipecluster01a", x, -2224, 101, 0)
        for x in (1083, 1250, 1456, 1612, 1835):
            self.column(IRON, x, -2193, 0, 199, 7, count=8)
            for z in (15, 144):
                self.column(STEEL, x, -2193, z, z+6, 10, count=8)
        for z in (181, 198):
            t(IRON, 830, -2202, z, 2056, -2190, z+10)
        for x in (2201, 2457):
            p("props_pipes/interiorpipecluster02a", x, -2216, 99, 180)
        # A partition masks the twin lights from the dark inspection bay.
        w(BRICK, 2296, -2232, 0, 2312, -1850, 224)
        # Two keyhole slits over the dusty plant and one isolated cone
        # over a stationary valve in the last, light-locked bay.
        for x in (2132, 2215):
            self.pendant(x, -2010, 212, 224, 810, 11, "255 182 96")
            self.shaft(x, -2010, 193, 35)
        p("props_canal/winch02", 2164, -2021, 0, -15, True)
        self.pendant(2424, -1938, 216, 224, 1180, 14, "191 223 255")
        self.shaft(2424, -1938, 201, 47)
        self.column(CREAM, 2424, -1938, 0, 20, 43, count=10)
        p("props_pipes/valvewheel001", 2424, -1938, 20)
        for x in (2142, 2240, 2394):
            self.column(IRON, x, -2170, 0, 174, 49)
            self.column(DARK, x, -2170, 174, 201, 50, 16)
            self.column(STEEL, x, -2170, 201, 224, 12, count=8)
            for z in (18, 132, 165):
                self.column(DARK, x, -2170, z, z+6, 53)
            p("props_pipes/valvewheel001", x, -2120, 92, "90 90 0")
        self.pendant(2644, -1784, 146, 224, 104)
        for i in range(4):
            x = 2250+i*119
            self.column(BRICK, x, -2100, 244, 426+(i%2)*89, 41, 30)
            self.column(CREAM, x, -2100, 413+(i%2)*89, 438+(i%2)*89, 35)
        # Coal yard and mooring end at the sky terrace.
        for x in (2864, 2930):
            p("props_junk/wood_crate001a", x, -1718, 20, x, True)
        for x in range(592, 2750, 456):
            p("props_foliage/tree_deciduous_03a", x, -2432, 0, x)
            p("props_c17/bench01a", x, -2302, 20, -90, True)
        for x in (2832, 3032, 3232):
            t(DARK, x, -2584, 0, x+9, -2575, 42)
            t(DARK, x-200, -2583, 38, x+8, -2576, 42)
        p("props_canal/winch02", 3206, -2450, 0, 90, True)

    def shaft(self, x, y, top, radius):
        # Non-solid translucent dust volumes. Native steam and genuine
        # spot shadows are independent of this visible scattering cue.
        material = NS+("quay_beam" if x==2424 else "quay_shaft")
        for fraction in (1, .72, .42):
            self.column(material, x, y, 4, top, radius*fraction, 3)
        self.entity("env_steam", x, y, 11, angles="-90 0 0", InitialState=1, Type=0,
                    SpreadSpeed=12, Speed=40, StartSize=8, EndSize=42, Rate=7, JetLength=151,
                    rendercolor="174 149 126", renderamt=47, RollSpeed=8)


def build(m, box, faced):
    q = Quay(m, box, faced)
    q.gate()
    q.coast()
    q.workshops()
    q.engine_room()
    for x, y, z in [(771, 109, 66), (1460, 630, 65), (2200, 343, -94), (2984, -664, 76), (2560, -721, 66),
                  (1010, -912, 66), (678, -1810, 64), (1540, -1920, 84), (2434, -1768, 66), (3180, -2140, 80)]:
        q.entity("env_cubemap", x, y, z, cubemapsize=0)
    m.entity({"classname":"func_detail"}, q.details)
