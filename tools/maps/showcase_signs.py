"""Physical exhibit labels for specter_showcase.

Stock plates and signposts carry the labels. Only the lettering and its
faceplate are compiled here, as static mesh geometry. No text is rasterised.
"""

from dataclasses import dataclass
from functools import lru_cache
import math
from pathlib import Path
import subprocess

if __package__:
    from . import showcase_quay, showcase_echo, showcase_flight, showcase_materials
else:
    import showcase_quay, showcase_echo, showcase_flight, showcase_materials


@dataclass(frozen=True)
class Sign:
    x: int
    y: int
    z: int
    yaw: int
    title: str
    first: str
    second: str
    mount: str = "posts"


# Coordinates are the centre of the stock plate, yaw points towards the reader.
# Keep the exhibits themselves clear, especially both beams, the audio paths,
# the time buttons and the narrow entrances to the two dark rooms.
SIGNS = [
    Sign(-134, -670, 61, -58, "Specter tour", "Glass garden ahead.", "Turn right for sound."),
    Sign(127, -820, 127, 180, "Time controls", "USE sets time or speed.", "Watch shadows move.", "top"),
    Sign(127, -1030, 127, 180, "Moon phases", "Set midnight. Try FULL,", "then NEW. Look up.", "top"),
    Sign(-514, -310, 48, -90, "Prism bench", "Compare the prisms.", "Which bends light most?"),
    Sign(514, -310, 48, -90, "Glass samples", "Move a lens in sunlight.", "Watch its focus shift."),
    Sign(-1350, -598, 66, 90, "Two lamps", "Find the ball's bright dot", "and the prism's rainbow.", "wall"),
    Sign(-1334, -118, 62, -90, "Colour bounce", "Look for red and green", "on the white blocks."),
    Sign(-1216, 628, 52, -70, "Sun lens", "Find where the lens", "focuses sunlight on stone."),
    Sign(-1394, 1018, 48, -68, "Glass sphere", "Look beside the ball", "for an arc of sunlight."),
    Sign(-728, 683, 49, -90, "Smooth lens", "Compare its focus with", "the faceted lens at 07."),
    Sign(-565, 443, 48, -132, "Domes & tubes", "Lift a glass tube. Watch", "straight lines bend."),
    Sign(-587, 196, 43, -90, "Glass slab", "Sidestep. Watch the grid", "shift at the glass edge."),
    Sign(-464, 84, 34, -90, "Colour filters", "Compare the light under", "the three tinted panes."),
    Sign(-121, 186, 36, -90, "Glass cube", "Watch grid lines bend", "at the cube's corners."),
    Sign(163, 187, 36, -90, "Sun prism", "Find the rainbow where", "sunlight leaves the prism."),
    Sign(378, 220, 37, -90, "Cut gem", "Walk around the gem.", "Watch each face flash."),
    Sign(638, 100, 46, -90, "Glass bottles", "Lift a bottle. See lines", "bend around its neck."),
    Sign(357, 472, 62, -90, "Sun mirror", "Find the patch of sun", "the mirror casts below."),
    Sign(218, 914, 66, 0, "Newton's room", "Find the prism. Look for", "its rainbow on the wall.", "wall"),
    Sign(693, 1004, 55, -90, "Aquarium", "Look down at the stones.", "Do they seem closer?"),
    Sign(943, 866, 62, -90, "Blackout room", "Round the dark turns.", "Shine a light on the glass."),
    Sign(1124, 696, 60, 90, "Deep pool", "Dive and look up. Find", "the circle of sky."),
    Sign(706, -137, 55, -90, "Shallow pool", "Look for bright ripples", "of light on the tiles."),
    Sign(728, -570, 58, -90, "Facing mirrors", "Stand by the gem. Count", "its copies in each mirror."),
    Sign(929, -848, 65, 90, "Stained glass", "Step in. Match a pane", "to its colour on the floor.", "wall"),
    Sign(297, -1190, 63, 90, "Open echo hall", "Go in on the left. Fire", "once and count echoes.", "wall"),
    Sign(765, -856, 62, 180, "Brick path", "Turn right. The bricks", "lead to the music arches."),
    Sign(496, -1065, 65, 90, "Speaker arches", "USE toggles MUSIC.", "Pass under both horns."),
    Sign(718, -1915, 65, 90, "Sound gallery", "Try the MUSIC buttons.", "Rooms right. Pool left."),
    Sign(322, -1942, 60, 90, "Steel disc", "Start MUSIC. Tap the", "disc to hear it ring."),
    Sign(96, -1902, 152, 90, "Sliding door", "Play MUSIC. Press USE", "on the door. Listen again.", "wall"),
    Sign(-208, -1902, 152, 90, "Wood wall", "Stand on the stripe.", "Listen for high notes.", "wall"),
    Sign(-512, -1902, 152, 90, "Steel wall", "Play the tune here.", "Compare treble with 31.", "wall"),
    Sign(-864, -1934, 164, 90, "Carpeted room", "Stop MUSIC inside. Hear", "how fast the echo fades.", "wall"),
    Sign(-1362, -1914, 64, 90, "Concrete echo hall", "Stop MUSIC. Compare", "the echo with room 33."),
    Sign(256, -2614, 58, 90, "Moving speaker", "Play MUSIC. Hear pitch", "drop as the horn passes."),
    Sign(978, -2178, 58, 90, "Sound pool", "Play MUSIC. Dive below.", "Do high notes fade?"),
]


SIGNS.extend(showcase_quay.signs(Sign))
SIGNS.extend(showcase_echo.signs(Sign))
SIGNS.extend(showcase_flight.signs(Sign))
SIGNS.extend(showcase_echo.showcase_whisper.signs(Sign))
SIGNS.extend(showcase_materials.signs(Sign))


def place(m):
    def prop(model, x, y, z, angles, solid=False):
        m.entity({"classname": "prop_static", "model": "models/" + model + ".mdl",
                  "origin": f"{x:.3f} {y:.3f} {z}", "angles": angles, "skin": "0",
                  "solid": "6" if solid else "0", "fademindist": "-1", "fadescale": "1"})

    for number, s in enumerate(SIGNS):
        yaw = math.radians(s.yaw)
        dx, dy = math.cos(yaw), math.sin(yaw)
        if s.mount == "posts":
            # The station posts are 57 units high. Their tops meet the back
            # of both the low placards and the upright trail markers.
            for side in (-31, 31):
                prop("props_trainstation/trainstation_post001", s.x - 4.65*dx - side*dy,
                     s.y - 4.65*dy + side*dx, 0, f"0 {s.yaw} 0")
        # Flush wall mounts sit 1.5 units off the wall (the stock mesh's
        # half-depth). Signs 01 and 02 instead rest on top of the controls.
        inset = 0.5 if s.mount == "wall" else 0
        x, y = s.x - inset*dx, s.y - inset*dy
        prop("hunter/plates/plate1x2", x, y, s.z, f"90 {s.yaw} 0", True)
        # StudioMDL rotates the SMD axes a quarter turn on import.
        prop(f"specter_showcase/signs/stop{number:02}", x, y, s.z, f"0 {s.yaw - 90} 0")


def lettering(font_file):
    """Triangulate the installed typeface outlines once per character.
    Keep counters (such as the hole in 'o') clear and keep real font spacing.
    """
    from fontTools.pens.basePen import BasePen
    from fontTools.ttLib import TTFont
    import shapely

    if not hasattr(shapely, "constrained_delaunay_triangles"):
        raise SystemExit("Building sign meshes requires Shapely 2.1 or later.")

    font = TTFont(font_file)
    glyphs = font.getGlyphSet()
    cmap = font.getBestCmap()
    em = font["head"].unitsPerEm

    class Outline(BasePen):
        def __init__(self):
            super().__init__(glyphs)
            self.area = shapely.Polygon()

        def _moveTo(self, p):
            self.points = [p]

        def _lineTo(self, p):
            self.points.append(p)

        def _qCurveToOne(self, control, end):
            start = self.points[-1]
            for t in (0.25, 0.5, 0.75, 1.0):
                self.points.append(tuple((1-t)**2*a + 2*t*(1-t)*b + t*t*c
                                         for a, b, c in zip(start, control, end)))

        def _closePath(self):
            self.area = self.area.symmetric_difference(shapely.Polygon(self.points))

    @lru_cache(None)
    def glyph(char):
        g = glyphs[cmap[ord(char)]]
        pen = Outline()
        g.draw(pen)
        faces = shapely.constrained_delaunay_triangles(pen.area.simplify(em*0.004))
        triangles = [list(tri.exterior.coords)[:3] for tri in faces.geoms]
        return g.width / em, [[(x/em, y/em) for x, y in tri] for tri in triangles]

    return glyph


def sign_mesh(number, s, glyph, caption="MUSIC", stop=None):
    """A metal insert just proud of the stock plate, with an orange index tab
    and separately meshed white letters. StudioMDL turns the input triangles clockwise for Source.
    """
    steel, white, amber = "metal_combinebridge001", "debugwhite", "orangebox"
    lines = ['version 1', 'nodes', '0 "root" -1', 'end', 'skeleton', 'time 0', '0 0 0 0 0 0 0',
             'end', 'triangles']

    def face(material, depth, a, b, c):
        if (b[0]-a[0])*(c[1]-a[1]) < (b[1]-a[1])*(c[0]-a[0]):
            b, c = c, b
        lines.append(material)
        for u, v in (a, b, c):
            lines.append(f"0 {depth} {u:.4f} {v:.4f} 1 0 0 {0.5+u/96:.6f} {0.5+v/48:.6f}")

    def strip(material, depth, l, b, r, t):
        face(material, depth, (l,b), (l,t), (r,t))
        face(material, depth, (r,t), (r,b), (l,b))

    def width(text):
        return sum(glyph(ch)[0] for ch in text)

    def label(text, left, baseline, size, material=white):
        for ch in text:
            advance, faces = glyph(ch)
            for tri in faces:
                face(material, 2.26, *((left + size*u, baseline + size*v) for u, v in tri))
            left += advance * size

    if s is None:
        # A stock half-width plate carries the button. Two interchangeable
        # inserts show its state in words as well as by colour, even at rest.
        on = number == "on"
        strip(steel, 1.94, -11.2, -23, 11.2, 23)
        strip(amber, 2.09, -10, 10.1, 10, 11)
        size = min(6, 21 / width(caption))
        label(caption, -width(caption) * size / 2, 14.2, size)
        if on:
            strip(amber, 2.09, -10.6, -22, 10.6, -10)
        word = str(stop) if stop else number.upper()
        label(word, -width(word) * 4.1, -19, 8.2, steel if on else (amber if stop else white))
        return "\n".join(lines + ["end", ""])

    strip(steel, 1.94, -46.6, -22.9, 46.6, 22.9)
    strip(amber, 2.09, -42, 5, -27, 18)
    strip(amber, 2.09, -42, 1.2, 42, 1.95)
    index = f"{number:02}"
    # Leave an orange margin around the three-digit Paint Yard numbers.
    tab_size = 7.3 if number >= 100 else 8.6
    label(index, -34.5 - width(index)*tab_size/2, 8.3+(8.6-tab_size)*.36, tab_size, steel)
    label(s.title, -23.6, 8.1, min(10.3, 65.6 / width(s.title)))
    size = min(7.5, 84 / max(width(s.first), width(s.second)))
    label(s.first, -42, -7, size)
    label(s.second, -42, -16.3, size)
    return "\n".join(lines + ["end", ""])


def compile_signs(game, out, font=None):
    """Build the static letter meshes before vbsp resolves prop_static.
    Return just the files that belong in this map's embedded archive.
    """
    if not font:
        font = game / "garrysmod/cache/workshop/resource/fonts/inter-bold.ttf"
    if not font.is_file():
        raise SystemExit("Pass --sign-font with the path to Inter Bold (TrueType).")
    glyph = lettering(font)
    source = out / "signs"
    source.mkdir(parents=True, exist_ok=True)
    models = game / "garrysmod/models/specter_showcase/signs"
    outputs = []
    inserts = [(f"stop{i:02}", i, sign, "", None) for i, sign in enumerate(SIGNS)]
    for label in ("music", "ram", *showcase_echo.SOURCES):
        inserts.extend((f"{label}_{state}", state, None, label.upper(), None) for state in ("off", "on"))
    for key, caption, stop, *_ in showcase_flight.CONTROLS:
        inserts.extend((f"air_{key}_{state}", state, None, caption, stop) for state in ("off", "on"))
    for name, number, sign, caption, stop in inserts:
        smd = source / f"{name}.smd"
        qc = source / f"{name}.qc"
        text = sign_mesh(number, sign, glyph, caption, stop)
        commands = f'''$modelname "specter_showcase/signs/{name}.mdl"
$staticprop
$body plate "{name}.smd"
$cdmaterials "models/props_combine/"
$cdmaterials "models/debug/"
$cdmaterials "squad/"
$sequence idle "{name}.smd"
'''
        required = [models / f"{name}.{ext}" for ext in ("mdl", "vvd", "dx90.vtx")]
        if (not all(p.is_file() for p in (qc, smd, *required)) or qc.read_text() != commands
                or smd.read_text() != text or min(p.stat().st_mtime for p in required)
                < max(smd.stat().st_mtime, qc.stat().st_mtime)):
            smd.write_text(text, newline="\n")
            qc.write_text(commands, newline="\n")
            subprocess.run([game / "bin/studiomdl.exe", "-quiet", "-game", game / "garrysmod", qc],
                           cwd=source, check=True)
            if not all(p.is_file() for p in required):
                raise SystemExit(f"Incomplete sign model for {name}")
        outputs.extend(p for p in models.glob(f"{name}.*") if p.suffix in (".mdl", ".vvd", ".vtx"))
    return outputs
