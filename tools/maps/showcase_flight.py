"""Slipstream Rail. The track is shared with the brick walk to Echo Yard.

A clear horizontal corridor through the middle of the console is important.
Keep vertical structures north of -3010 or south of -3310, well outside
both the ear-height pass and the overhead pass.
"""

if __package__:
    from .showcase_quay import CAST, CREAM, DARK, GLOW, IRON, OAK, RED, ZINC
else:
    from showcase_quay import CAST, CREAM, DARK, GLOW, IRON, OAK, RED, ZINC


# Trigger, face caption, stop, x, y, facing. All 15 can be reached from the
# one cross. Facing south, positive x is on the left.
CONTROLS = [
    ("steel", "STEEL", 88, 50, -3162, 90),
    ("plastic", "POLY", 88, 25, -3162, 90),
    ("slow", "SLOW", 89, 0, -3162, 90),
    ("fast", "FAST", 89, -25, -3162, 90),
    ("rope", "ROPE", 90, -50, -3162, 90),
    ("spin", "SPIN", 91, -72, -3140, 0),
    ("right", "TO R", 92, -72, -3115, 0),
    ("left", "TO L", 92, -72, -3090, 0),
    ("up_right", "HIGH R", 93, -72, -3065, 0),
    ("up_left", "HIGH L", 93, -72, -3040, 0),
    ("ball15", "15 m/s", 94, 72, -3140, 180),
    ("ball30", "30 m/s", 94, 72, -3115, 180),
    ("saw", "SAW", 95, 72, -3090, 180),
    ("crate", "CRATE", 95, 72, -3065, 180),
    ("plate", "PLATE", 95, 72, -3040, 180),
]


def signs(Sign):
    rows = [
        ("Steel / plastic", "Same size and speed.", "Which strip rings?"),
        ("Slow / fast bend", "Try both swings. Hear", "the tapered tip crack."),
        ("Even rope", "Compare ROPE to FAST.", "Does this line crack?"),
        ("Propeller", "Three blades spin.", "Listen for a low beat."),
        ("Across the lane", "Face the rail. Track", "the pitch as it passes."),
        ("Overhead", "Try both HIGH keys.", "Listen above your head."),
        ("Ball speed", "Try 15 then 30 m/s.", "How loud is the rush?"),
        ("Same path", "Compare saw, crate", "and plate at one speed."),
    ]
    posts = [Sign(0, -2930, 137, 90, "Slipstream Rail", "Stand on the cross.",
                  "Press E. Face the rail.", "wall")]
    for x, row in zip((112, 220, 328, -112, -220, -328, -436, 436), rows):
        posts.append(Sign(x, -2964, 54, 90, *row))
    return posts


def build(m, box, model, switch):
    trim = []
    stripe = "metal/metal_emergencystripe01a"

    def part(mat, *bounds):
        trim.append(m.solid(box(*bounds), mat))

    def lamp(x, y, z, intensity=150):
        model("props_c17/light_industrialbell01_on", x, y, z)
        m.entity({"classname": "light", "origin": f"{x} {y} {z-25}",
                  "_light": f"255 217 169 {intensity}", "_lightHDR": "-1 -1 -1 1",
                  "_lightscaleHDR": "1", "_quadratic_attn": "1"})

    # The low U-shaped bench fits between the launch bays. The front and
    # side panels face inwards and the open north end is wide enough to walk.
    part(DARK, -82, -3172, 0, 82, -3020, 1)
    part(CREAM, -40, -3096, 1, 40, -3084, 2)
    for y in (-3130, -3084):
        part(CREAM, -6, y, 1, 6, y+34, 2)
    for x in (-82, 63):
        part(IRON, x, -3160, 1, x+19, -3024, 4)
    part(IRON, -82, -3172, 1, 82, -3160, 4)
    part(DARK, -82, -3172, 4, 82, -3164, 52)
    part(RED, -82, -3172, 52, 82, -3160, 55)
    for x in (-82, 74):
        part(DARK, x, -3164, 4, x+8, -3024, 52)
        part(RED, x-2, -3160, 52, x+10, -3024, 55)
    for key, _, _, x, y, yaw in CONTROLS:
        switch("air_"+key, x, y, label="air_"+key, z=28, yaw=yaw)

    # Paired stores flank the entrance. Stationary originals on the rack
    # make it possible to inspect even the fastest shape up close.
    part(DARK, -52, -2948, 109, 52, -2932, 165)
    for x in (-48, 42):
        part(RED, x, -2944, 165, x+6, -2936, 194)
    part(IRON, -52, -2990, 194, 52, -2928, 205)
    part(stripe, -52, -2930, 194, 52, -2926, 205)
    for a, b in ((-496, -52), (52, 496)):
        part(IRON, a, -3006, 0, b, -2990, 194)
        part(OAK, a, -2990, 82, b, -2930, 88)
        part(DARK, a, -2990, 194, b, -2928, 205)
        part(stripe, a, -2930, 194, b, -2926, 205)
        for x in (a, b-10):
            part(DARK, x, -2990, 0, x+10, -2950, 194)
            part(RED, x, -2950, 23, x+10, -2948, 66)
        for x in (a+140, b-140):
            lamp(x, -2947, 194)
    model("props_phx/misc/propeller3x_small", -127, -2966, 139, "0 0 -90")
    model("props_phx/misc/soccerball", -434, -2960, 98)
    model("props_junk/wood_crate001a", 404, -2962, 108, "0 9 0")
    model("props_junk/sawblade001a", 457, -2988, 151, "90 90 0")
    model("hunter/plates/plate1x1", 398, -2987, 156, "90 90 0")
    part(CREAM, 72, -2990, 110, 108, -2987, 166)
    model("props_lab/cleaver", 90, -2985, 133, "90 0 0")
    model("props_phx/construct/plastic/plastic_panel1x2", 137, -2989, 139, "0 0 -90")
    # Cable drums, measuring rods, and the two blade supports.
    for x in (220, 328):
        part(CREAM, x-44, -2990, 89, x+44, -2988, 161)
        model("props_canal/winch02", x, -2961, 88.5, "0 90 0")
    for x in (-344, -320, -232, -208):
        model("hunter/plates/plate025x1", x, -2987, 140, "0 0 -90")
        part(RED, x-8, -2990, 110, x+8, -2976, 116)

    # A bridge behind the air line gives a stationary contrast edge. Its
    # near side is 110 units clear of the track. Stop short of the walkway
    # and the entrance to the concrete hall. No collision rail across either.
    part(CAST, -808, -3364, 0, 516, -3332, 22)
    part(ZINC, -802, -3358, 22, 510, -3346, 134)
    part(DARK, -810, -3366, 134, 518, -3338, 146)
    for x in range(-768, 481, 96):
        part(IRON, x-4, -3346, 22, x+4, -3339, 134)
        part(CREAM, x-3, -3339, 26, x+3, -3337, 40 if x % 192 else 56)
    for x in (-800, -387, 0, 387, 512):
        part(DARK, x-7, -3356, 146, x+7, -3342, 151)
        part(GLOW, x-4, -3354, 151, x+4, -3344, 165)
    part(RED, -4, -3337, 56, 4, -3336, 134)
    part(CREAM, -36, -3338, 62, 36, -3335, 70)
    for x in (-824, 824):
        for y in (-3300, -3148):
            part(DARK, x-11, y-11, 0, x+11, y+11, 192)
            for z in (16, 92):
                part(RED, x-12, y-12, z, x+12, y+12, z+42)
        part(IRON, x-16, -3315, 192, x+16, -3133, 212)
        part(stripe, x-17, -3316, 192, x+17, -3132, 202)
        lamp(x, -3220, 192, 230)
    # Keep both the floor and the footway at x=640 continuous.
    for a, b in ((-806, 552), (728, 806)):
        for y in (-3304, -3182):
            part(DARK, a, y, 0, b, y+10, 2)
        for y in (-3270, -3198):
            for x in range(-768, 769, 96):
                if a <= x-18 and x+18 <= b:
                    part(CREAM, x-18, y, 0, x+18, y+6, 2)
    for x in (-792, 782):
        part(stripe, x, -3294, 0, x+10, -3182, 2)
    m.entity({"classname": "func_detail"}, trim)
    m.entity({"classname": "env_cubemap", "origin": "0 -3090 66", "cubemapsize": "0"})
