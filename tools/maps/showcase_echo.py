"""Echo Yard, the old harbour signal range south of the gallery railway.

Local x goes east, d goes south from the gate. The arcs are convex brush
wedges. VBSP merges func_detail into world geometry without splitting the
visibility tree on every rib. Both sides of a reflector have real faces.
"""

import math

if __package__:
    from . import showcase_whisper
    from .showcase_quay import (BRICK, CAST, CEDAR, CONCRETE, CREAM, DARK, DECK, GLOW,
                                IRON, LIME, OAK, PAVERS, RED, SKY, STONE, VOID,
                                ZINC, loft)
else:
    import showcase_whisper
    from showcase_quay import (BRICK, CAST, CEDAR, CONCRETE, CREAM, DARK, DECK, GLOW,
                               IRON, LIME, OAK, PAVERS, RED, SKY, STONE, VOID,
                               ZINC, loft)

X, Y = 640, -3808
STRIPE = "metal/metal_emergencystripe01a"

# Centreline, depth of emitter, height of emitter. The paired horns have
# equal distance to the centre of the comparison stripe, including height.
SOURCES = {
    "bowl": (-620, 1104, 112),
    "shell": (620, 1104, 112),
    "knock": (1600, 1304, 84),
    "bell": (2600, 1112, 88),
    "clap": (-1744, 1032, 112),
}


def signs(Sign):
    def plate(x, d, title, first, second):
        return Sign(X+x, Y-d, 54, 90, title, first, second)

    return [
        plate(-132, -1196, "Echo Yard", "Go under the rail.", "Follow the brick path."),
        # Beyond the east gatepost and turned towards the walk through the arch.
        Sign(X+132, Y-204, 54, 118, "Signal trials", "USE starts a pulse.", "Press again to stop."),
        Sign(X, Y-872, 113, 90, "Bowl or shell?", "Switch horns here.",
             "Which echo comes first?", "top"),
        plate(-810, 792, "Stone bowl", "Try all three stripes.", "Where do echoes meet?"),
        plate(430, 792, "Steel shell", "Cross the back stripe.", "Where is it loudest?"),
        plate(1410, 792, "Timber bends", "Hide behind a fin. Hear", "the knock round its edge."),
        plate(2410, 792, "Split rock", "Walk past the gaps.", "Does the bell fade faster?"),
        plate(-1934, 792, "Barrel vault", "Follow the arch. Listen", "for a long, fading clap."),
        plate(-1078, 730, "Ball run", "Roll a ball at the curve.", "Listen for each bounce."),
    ]


def build(m, box, faced, model, switch):
    details = []

    def block(mat, x0, d0, z0, x1, d1, z1, *, world=False):
        assert x0 < x1 and d0 < d1 and z0 < z1
        sides = box(X+x0, Y-d1, z0, X+x1, Y-d0, z1)
        (m.world if world else details).append(m.solid(sides, mat))

    def solid(mat, x0, d0, z0, x1, d1, z1):
        block(mat, x0, d0, z0, x1, d1, z1, world=True)

    def wedge(mat, a, b):
        ends = [[(X+x, Y-d, z) for x, d, z in face] for face in (a, b)]
        details.append(m.solid(loft(*ends), mat))

    def entity(kind, x, d, z, **props):
        m.entity(dict(classname=kind, origin=f"{X+x} {Y-d} {z}", **props))

    def prop(name, x, d, z, yaw=90, collision=False):
        entity("prop_static", x, d, z, model="models/"+name+".mdl",
               angles=f"0 {yaw} 0", solid=6 if collision else 0, fademindist=-1)

    def lamp(x, d, z, power):
        prop("props_c17/light_industrialbell01_on", x, d, z)
        entity("light", x, d, z-27, _light=f"255 212 158 {power}",
               _lightHDR="-1 -1 -1 1", _lightscaleHDR=1, _quadratic_attn=1)

    def arc(x, d, count, angle, start=None):
        """A ring function with identical rounded corners at shared joints."""
        first = -angle if start is None else start

        def point(i, r):
            a = math.radians(first + (angle-first)*i/count)
            return x+round(r*math.sin(a)), d+round(r*math.cos(a))
        return point

    def panel(mat, point, i, r0, r1, bottom, top):
        def ring(z):
            return [(*point(j, r), z) for j, r in (
                (i, r0), (i, r1), (i+1, r1), (i+1, r0))]
        wedge(mat, ring(bottom), ring(top))

    # A short covered brick passage joins matching apertures in the sky
    # hulls. The walk passes *under* the existing travelling speaker.
    w, e, end = -2304, 3200, 2560
    # A branch of the brick crosswalk reaches the gallery west of the vault.
    for front, back in ((-16, 492), (716, end+16)):
        solid(SKY, w-16, front, -272, w, back, 1040)
    solid(SKY, w-16, 492, 176, w, 716, 1040)
    solid(SKY, e, -16, -272, e+16, end+16, 1040)
    solid(SKY, w, -16, -272, -112, 0, 1040)
    solid(SKY, 112, -16, -272, e, 0, 1040)
    solid(SKY, -112, -16, 176, 112, 0, 1040)
    solid(SKY, w, end, -272, e, end+16, 1040)
    solid(SKY, w, 0, 1024, e, end, 1040)
    solid(faced(up=CONCRETE, other=VOID), w, 0, -272, e, end, 0)
    solid(PAVERS, -112, -272, -272, 112, 0, 0)
    solid(BRICK, -140, -272, 0, -112, 0, 176)
    solid(BRICK, 112, -272, 0, 140, 0, 176)
    solid(CAST, -140, -272, 176, 140, 0, 208)
    block(PAVERS, -88, -1024, 0, 88, -272, 2)
    block(PAVERS, -88, -272, 0, 88, 528, 2)
    for d in (-256, -136, -16):
        block(DARK, -112, d-5, 164, 112, d+5, 176)
        lamp(0, d, 164, 175)
    for l, r in ((-644, -160), (160, 644)):
        block(BRICK, l, -298, 0, r, -274, 76)
        block(CREAM, l, -302, 76, r, -274, 84)
        x = l+100 if l < 0 else r-100
        prop("props_docks/piling_cluster01a", x, -356, -28, 16, True)
        prop("props_canal/winch02", x//2, -336, 31, 90)
        model("props_junk/wood_crate002a", X+x+74, Y+359, 20, "0 9 0", solid=True)
    for d in (-292, 20):
        for x in (-136, 136):
            block(BRICK, x-24, d-20, 0, x+24, d+20, 224)
            block(CREAM, x-28, d-24, 0, x+28, d+24, 28)
            block(CREAM, x-29, d-24, 201, x+29, d+24, 218)
            block(RED, x-22, d-22, 132, x+22, d+22, 148)
            model("props_docks/channelmarker01a", X+x, Y-d, 266,
                  "0 90 0" if d < -100 else "0 -90 0")
        block(IRON, -176, d-24, 176, 176, d+24, 200)
        block(STRIPE, -177, d-25, 176, 177, d+25, 184)
        for x in (-63, 63):
            prop("props_wasteland/speakercluster01a", x, d+(-40 if d < -100 else 40),
                 192, 90 if d < -100 else -90)

    # Breakwater coping, cargo and the brick crosswalk. Keep the centre
    # of each approach open for walking and the two comparison paths.
    for l, r in ((w, -160), (160, e)):
        solid(BRICK, l, 0, 0, r, 24, 118)
        block(LIME, l, 0, 118, r, 28, 126)
    for x, front, back in ((w,24,492), (w,716,end), (e-24,24,end)):
        solid(CAST, x, front, 0, x+24, back, 136)
        block(CREAM, x, front, 136, x+24, back, 144)
    block(PAVERS, w, 528, 0, -1984, 680, 2)
    solid(LIME, w+24, end-24, 0, e-24, end, 180)
    block(PAVERS, -1984, 528, 0, 2832, 680, 2)
    for l, r in ((-2000, -1376), (-1040, -144), (144, 980), (1220, 1944), (2176, 2864)):
        block(CREAM, l, 518, 0, r, 528, 3)
    for x in (-2056, -1320, -326, 350, 1104, 2096, 2952):
        prop("props_c17/lamppost03a_on", x, 296, 0, 180)
        model("props_c17/bench01a", X+x+80, Y-320, 20, "0 -90 0", solid=True)
        for dx in (-76, 80):
            prop("props_foliage/shrub_01a", x+dx, 196, 0, x+dx)
        prop("props_foliage/tree_deciduous_03a", x, 174, 0, x)
    for x in (-2020, -930, 886, 1808, 2832):
        model("props_junk/wood_crate001a", X+x, Y-95, 20, "0 8 0", solid=True)
        model("props_junk/wood_crate001a", X+x+48, Y-100, 20, "0 -4 0", solid=True)
        model("props_borealis/bluebarrel001", X+x-42, Y-96, 35, solid=True)
    for x in (-1312, 0, 1104, 2072):
        solid(BRICK, x-16, 1040, 0, x+16, 2024, 198)
        block(CREAM, x-20, 1036, 198, x+20, 2028, 212)
        block(IRON, x-27, 1018, 0, x+27, 1060, 216)
        for z in (44, 142):
            block(RED, x-28, 1017, z, x+28, 1061, z+28)
        prop("props_docks/dock01_cleat01a", x, 1040, 216)

    # A matched pair on the stripe plus five local switches. Only the
    # switches are duplicated. The sound always comes from the same head.
    block(PAVERS, -88, 680, 0, 88, 892, 2)
    block(STRIPE, -75, 806, 2, 75, 838, 3)
    # Keep both ear-height sightlines clear beneath the comparison plate.
    block(DARK, -90, 869, 81, 90, 879, 90)
    for label, x in (("bowl", -68), ("shell", 68)):
        block(IRON, x-4, 875, 0, x+4, 883, 88)
        switch("compare_"+label, X+x, Y-872, post=True, label=label)
    for label, (x, d, z) in SOURCES.items():
        # The sign belongs to the outside of the switch so that it cannot
        # shadow the first sound at the player's ear.
        switch(label, X+x-120, Y-792, post=True, label=label)
        # A downward work light on the outer edge leaves the control
        # reachable, including in the shadow of the vault entrance.
        a = x-246
        block(DARK, a-3, 789, 0, a+3, 795, 134)
        block(IRON, a-4, 750, 128, a+4, 796, 136)
        block(IRON, a+4, 750, 128, a+84, 758, 136)
        lamp(a+72, 754, 128, 120)
        bell = label == "bell"
        if bell:
            for a in (-48, 48):
                block(OAK, x+a-6, d-7, 0, x+a+6, d+7, 145)
                block(DARK, x+a-8, d-9, 0, x+a+8, d+9, 22)
            block(CEDAR, x-62, d-9, 133, x+62, d+9, 148)
            block(DARK, x-3, d-3, 118, x+3, d+3, 133)
        else:
            block(DARK, x-14, d-10, 0, x+14, d+10, 10)
            block(IRON, x-4, d-4, 10, x+4, d+4, z-13)
            for h in (24, 46):
                block(RED, x-5, d-5, h, x+5, d+5, h+10)
        model("props/de_inferno/bell_large" if bell else "props_wasteland/speakercluster01a",
              X+x, Y-d, z, tag="pulse_"+label)
        if label not in ("shell", "bowl"):
            block(STRIPE, x-60, 922, 0, x+60, 949, 2)
        entity("env_cubemap", x, 950, 68, cubemapsize=0)

    # Carry the outer lip of each curve forward. These two tangents face
    # across the paired horns, so both can send a lateral reflection back
    # to the same stripe. Keep the centre path between them unobstructed.
    block(STONE, -1188, 776, 0, -1150, 1252, 204)
    block(CREAM, -1192, 772, 204, -1146, 1256, 220)
    block(ZINC, 972, 776, 0, 1004, 1144, 252)
    block(RED, 970, 776, 252, 1006, 1144, 276)
    for x, h in ((-1169, 222), (988, 278)):
        block(DARK, x-24, 748, 0, x+24, 784, h)
        for z in (44, h-66):
            block(RED, x-25, 747, z, x+25, 785, z+24)
        block(CREAM, x-26, 746, h, x+26, 786, h+12)

    # A wide stone amphitheatre. The two lower arcs are climbable seating.
    # Leave the centre of the back wall full height down to the paving.
    bowl = arc(-620, 1236, 15, 86)
    for i in range(15):
        panel(STONE, bowl, i, 530, 568, 0, 288)
        panel(CREAM, bowl, i, 522, 576, 288, 306)
        if i not in (6, 7, 8):
            panel(LIME, bowl, i, 492, 530, 0, 32)
            panel(CEDAR, bowl, i, 491, 531, 32, 36)
            panel(CAST, bowl, i, 454, 492, 0, 16)
            panel(CEDAR, bowl, i, 453, 492, 16, 18)
        if i % 2 == 0:
            x, d = bowl(i, 550)
            block(IRON, x-10, d-10, 306, x+10, d+10, 329)
            block(GLOW, x-7, d-7, 329, x+7, d+7, 343)
    for side in (-1, 1):
        a = -620+side*548
        block(BRICK, a-30, 1242, 0, a+30, 1286, 313)
        block(CREAM, a-36, 1236, 313, a+36, 1292, 332)
        for z in (44, 228):
            block(RED, a-32, 1240, z, a+32, 1288, z+30)
    # Position marks across the width of the bowl. Stand either side of
    # the mast, clear of the line of sight to the centre of the stone arc.
    for x in (-824, -620, -416):
        block(STRIPE, x-40, 1218, 0, x+40, 1252, 2)

    # Narrow steel parabola d = 1616 - x²/256. An odd number of chords
    # gives a true centre panel. The seams are structural uprights.
    def parabola(i, extra):
        u = 64*i-352
        return 620+u, 1616-u*u//256+extra

    for i in range(11):
        panel(ZINC if i % 2 == 0 else IRON, parabola, i, 0, 32, 0, 412)
        panel(RED, parabola, i, 0, 32, 412, 448)
        panel(DARK, parabola, i, -4, 36, 448, 461)
    for i in range(12):
        x, d = parabola(i, 0)
        block(DARK, x-5, d-7, 0, x+5, d+15, 461)
        if i in (0, 11):
            block(IRON, x-16, d-18, 0, x+16, d+18, 474)
            for z in (30, 328):
                block(CREAM, x-17, d-19, z, x+17, d+19, z+44)
    block(STRIPE, 420, 1394, 0, 820, 1418, 2)

    # Nested timber reflectors. The end of the front fin is 32 units past
    # the centreline. A single sidestep reveals the source. Keep the next
    # edge beyond the emitter so the first obstructed path has one corner.
    for x, d, r, a, b, count, h, finish in (
            (1600, 1272, 384, -84, 84, 11, 258, OAK),
            (1584, 1200, 254, -12, 88, 6, 196, CEDAR),
            (1632, 920, 208, -82, 0, 5, 144, OAK)):
        ribs = arc(x, d, count, b, a)
        for i in range(count):
            panel(finish, ribs, i, r, r+16, 0, h)
            panel(RED, ribs, i, r-2, r+18, h, h+12)
        for i in range(0, count+1):
            u, v = ribs(i, r+9)
            block(DARK, u-5, v-5, 0, u+5, v+5, h+15)
    for x in (1600, 1756):
        block(CREAM, x-24, 1018, 0, x+24, 1040, 2)

    # Abandoned stone-cutting bay. Three separate scoops with chipped
    # profiles, oblique gaps and remnants of the old quarry face behind.
    for x, d, a, b, radii, heights in (
            (2468, 1232, -110, -8, [236, 224, 253, 201, 202], [110, 251, 224, 166]),
            (2632, 1364, -48, 47, [213, 232, 210, 213, 186], [198, 288, 302, 230]),
            (2696, 1172, 17, 119, [218, 234, 212, 252, 208], [142, 189, 226, 130])):
        edge = arc(x, d, 4, b, a)

        def broken(j, offset):
            return edge(j, radii[j]+offset)
        for i, h in enumerate(heights):
            panel((LIME, STONE, CAST, LIME)[i], broken, i, 0, 72, 0, h)
            u, v = broken(i, 102)
            prop("props_wasteland/rockcliff07b", u, v, h-136, a+i*77, True)
    for x, d, z in ((2200, 760, -15), (3040, 942, 67), (2820, 1750, 54),
                    (2260, 1830, 110), (2470, 2030, 90), (3024, 1880, 136)):
        prop("props_wasteland/rockcliff_cluster03a", x, d, z, d, True)
    for x, d in ((2290, 1020), (2790, 920), (2670, 1508), (2300, 1316)):
        prop("cliffs/rocks_small01_veg", x, d, 0, x, True)

    # A barrel vault over the old slip. True curved soffit with transverse
    # stone ribs. The end wall is 36 m beyond the loudspeaker.
    vx = -1744
    for a in (-202, 172):
        solid(BRICK, vx+a, 882, 0, vx+a+30, 2456, 132)
        block(CREAM, vx+a-4, 882, 118, vx+a+34, 2456, 132)
    solid(BRICK, vx-202, 2456, 0, vx+202, 2496, 332)

    def arch(d, length, inner, outer, mat):
        def point(i, r, depth):
            angle = math.pi*i/11
            return vx+round(r*math.cos(angle)), depth, 132+round(r*math.sin(angle))
        for i in range(11):
            def face(depth):
                return [point(j, r, depth) for j, r in (
                    (i, inner), (i, outer), (i+1, outer), (i+1, inner))]
            wedge(mat, face(d), face(d+length))

    arch(882, 1574, 172, 202, BRICK)
    for d in (884, 1272, 1660, 2048, 2436):
        arch(d, 18, 154, 172, CREAM)
        for x in (vx-163, vx+163):
            block(STONE, x-9, d, 0, x+9, d+18, 132)
        block(DARK, vx-2, d+7, 217, vx+2, d+11, 286)
        lamp(vx, d+9, 217, 420)
    for x in (vx-152, vx+116):
        block(DECK, x, 882, 0, x+36, 2456, 4)
    for d in (1460, 2050):
        entity("env_cubemap", vx, d, 94, cubemapsize=0)

    # Dockside ball racks. The PHX footballs have their original physics
    # bodies and collision sounds. No scripted motion or contact effects.
    for centre in (-960, 844):
        block(OAK, centre-52, 702, 0, centre+52, 758, 20)
        for x in (centre-30, centre+30):
            for dx in (-12, 10):
                block(DARK, x+dx, 714, 20, x+dx+2, 746, 24)
            entity("prop_physics", x, 730, 32, model="models/props_phx/misc/soccerball.mdl",
                   targetname="yard_ball", solid=6)
        for d in (712, 746):
            block(IRON, centre-52, d, 20, centre+52, d+2, 24)

    m.entity({"classname": "func_detail"}, details)
    showcase_whisper.build(m, box, faced, model, switch)
