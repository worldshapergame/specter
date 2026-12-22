"""Optical benches and local sun controls, using the showcase's existing finishes."""
import math


def exhibits(m, box, faced, own, glass, prism, plaster):
    def block(bounds, material=plaster):
        m.world.append(m.solid(box(*bounds), material))

    # The two original panels were only 144 units wide across a 196 unit gap.
    # Return the oblique paths with two real end mirrors, keeping daylight above
    # and a walk-in opening in the south wall. No virtual surfaces in the tracer.
    def silver(bounds, side):
        surface = faced(**{side: own("mirror")}, other="tools/toolsnodraw")
        m.entity({"classname": "func_reflective_glass", "renderamt": "255", "Solidity": "2",
                  "rendercolor": "255 255 255", "StartDisabled": "0"}, [m.solid(box(*bounds), surface)])

    for x, back, face in ((800, 784, "east"), (998, 1000, "west")):
        block((back, -668, 0, back + 16, -332, 176))
        silver((x, -660, 4, x + 2, -340, 172), face)
    block((800, -340, 0, 1000, -332, 176))
    silver((802, -342, 4, 998, -340, 172), "south")
    for x0, x1, z in ((800, 864, 0), (864, 936, 100), (936, 1000, 0)):
        block((x0, -668, z, x1, -660, 176))
        silver((max(802, x0), -660, max(4, z), min(998, x1), -658, 172), "north")

    def spot(x, y, z, pitch, intensity, cone, yaw=0):
        m.entity({"classname": "light_spot", "origin": f"{x} {y} {z}",
                  "angles": f"{pitch} {yaw} 0", "pitch": str(pitch), "_light": f"255 255 255 {intensity}",
                  "_lightHDR": "-1 -1 -1 1", "_lightscaleHDR": "1", "_inner_cone": str(cone-1),
                  "_cone": str(cone), "_exponent": "1", "_quadratic_attn": "1"})

    # Smooth crown ball, finite conjugates. The paraxial focus is just over
    # 40 units from the centre. Leave it visible on the plinth below the ball.
    n, radius, source = 1.5168, 20, 104
    focal = n * radius / (2 * (n - 1))
    centre = round(40 + focal * source / (source - focal))
    block((-1356, -910, 2, -1244, -798, 40))
    m.entity({"classname": "specter_glass", "origin": f"-1300 -854 {centre}", "angles": "0 0 0",
              "shape": "5", "kind": "1", "frozen": "1", "size": str(radius/8)})
    spot(-1300, -854, centre + source, -90, 1500, 7)

    # A thin vertical slit and a static glass wedge. Send the centre ray
    # through the exit just below the critical angle, where the difference
    # between wavelengths is large. Aim the green band at the east wall.
    n, side = 1.5, 64
    incident = math.radians(31)
    internal = math.asin(math.sin(incident) / n)
    exit_angle = math.asin(n * math.sin(math.pi / 3 - internal))
    yaw = incident + exit_angle - math.pi / 3 - math.radians(36)
    base = yaw + math.pi / 6 - incident
    source_x, source_y, distance = -1420, -704, 131
    x = source_x + distance*math.cos(yaw) + side/4*math.cos(base) + side*math.sqrt(3)/12*math.sin(base)
    y = source_y + distance*math.sin(yaw) + side/4*math.sin(base) - side*math.sqrt(3)/12*math.cos(base)
    glass(prism(x, y, side, 3, 125, 90 + math.degrees(base)))
    spot(source_x, source_y, 65, 0, 36000, 7, math.degrees(yaw))
    slot = round(source_y + (-1317.5-source_x)*math.tan(yaw))
    for y0, y1 in ((slot-28, slot-1), (slot+1, slot+28)):
        block((-1318, y0, 2, -1317, y1, 115), own("black"))


# Set apart from the light paths and beside the corresponding tour signs.
STATIONS = {
    "sun_lens": (-1146, 630, 0), "smooth_lens": (-657, 674, 0),
    "sphere": (-1327, 1034, 0), "newton": (236, 860, 0),
    "prism": (216, 181, 4), "filters": (-536, 70, 4),
    "gem": (430, 210, 4), "sun_mirror": (290, 467, 4),
    "stained_glass": (862, -832, 0), "facing_mirrors": (670, -576, 0),
    "aquarium": (755, 995, 0), "pool": (704, -205, 0),
    "colour": (-1272, -153, 0), "samples": (-525, -377, 0),
}


def controls(m, box, plaster, keys):
    for name, (x, y, floor) in STATIONS.items():
        z = floor + 43
        m.entity({"classname": "func_detail"},
                 [m.solid(box(x-10, y-10, floor, x+10, y+10, z), plaster)])
        m.entity({"classname": "prop_dynamic_override", "model": "models/maxofs2d/button_02.mdl",
                  "solid": "0", "origin": f"{x} {y} {z}", "angles": "0 0 0"})
        switch = m.solid(box(x-10, y-10, z, x+10, y+10, z+7), "tools/toolsnodraw")
        m.entity(dict(keys, targetname="sun_align_" + name, sounds="3"), [switch],
                 [("OnPressed", "daytime,SetTime,day,0,-1")])
