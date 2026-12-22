"""An open paint yard. Model finishes and BSP reference coupons share artwork."""
import re
import struct

if __package__:
    from . import showcase_quay as quay
else:
    import showcase_quay as quay

NS = quay.NS
X, Y = -3136, 400
DISPLAY_X, DISPLAY_Y = -2432, Y+216
DISPLAY_W, DISPLAY_H = 192, 108
PITCH = 47.45
# The order here is also the order in the Material selector and around the yard.
# Exclude HUD/button text, volumetric water, particles, decals and tool brushes.
NAMES = """
granular_concrete stone_tile_wall concrete_wall_004 concrete_wall_005
brick_pavement_04 brick/brickwall001a long_white_tiles pooltile
plaster red green black checker
japanese_cedar_planks wood_plank_wall sheet_wood quay_deck
sheet_lining quay_velvet props/carpetfloor003a quay_sail
quay_chalk quay_red quay_tile quay_wet quay_whisper_stone
corrugated_iron_02 blue_metal_plate sheet_metal metal/metalroof005a
metal/metalfloor001a metal/metal_emergencystripe01a quay_iron quay_steel
quay_whisper_steel quay_chrome quay_plastic quay_lamp
glass glass_red glass_green glass_blue glass_amber quay_clear
quay_teal quay_gold quay_ruby quay_broken mirror quay_silver
""".split()
# Surface, base texture size and extra VMT parameters from the mounted HL2 materials.
METAL = ('"$bumpmap" "{name}_normal"\n "$normalmapalphaenvmapmask" "1"\n'
         ' "$envmap" "env_cubemap"\n "$envmapcontrast" "1"\n "$envmapsaturation" "1"\n')
MOUNTED = {
    "brick/brickwall001a": ("brick", 512, '"$detail" "detail/noise_detail_01" "$detailscale" "7.740" "$detailblendfactor" ".8"'),
    "props/carpetfloor003a": ("carpet", 256, ""),
    "metal/metalroof005a": ("metal", 512, METAL + ' "$envmaptint" "[.4 .4 .4]"'),
    "metal/metalfloor001a": ("metal", 512, METAL + ' "$envmaptint" "[.56 .56 .56]" "$detail" "detail/metal_detail_01" "$detailscale" "4.283" "$detailblendfactor" ".65"'),
    "metal/metal_emergencystripe01a": ("metal", 64, ""),
}
SIZES = {"phoenix_storms/grey_steel": 64, "phoenix_storms/chrome": 256,
         "phoenix_storms/white_brushes": 512, "phoenix_storms/plastic": 512,
         "models/debug/debugwhite": 64, "glass/glasswindow018a_cracked": 128}


def reference(name):
    if name in MOUNTED:
        return name
    # The gallery's sheet finishes already target models. Use the same image
    # and physical property with LightmappedGeneric on the reference wall.
    return NS + ("ref_" if name.startswith("sheet_") else "") + name


def materials(stage, scales):
    catalogue = []
    for name in NAMES:
        entry = name.split("/")[-1]
        if name in MOUNTED:
            surface, size, keys = MOUNTED[name]
            text = ('"VertexLitGeneric"\n{\n "$basetexture" "' + name +
                    '"\n "$surfaceprop" "' + surface + '"\n ' + keys.format(name=name) + '\n}')
        elif name in ("mirror", "quay_silver"):
            # Planar render targets require a brush entity. A model can
            # carry reflective glass, but cannot create that camera.
            text = ('"VertexLitGeneric"\n{\n "$basetexture" "phoenix_storms/chrome"\n'
                    ' "$color" "[.36 .39 .44]"\n "$surfaceprop" "glass"\n'
                    ' "$envmap" "env_cubemap"\n "$envmaptint" "[1 1 1]"\n}')
            surface, size = "glass", SIZES["phoenix_storms/chrome"]
        else:
            text = (stage / (name+".vmt")).read_text()
            if name.startswith("sheet_"):
                (stage / ("ref_"+name+".vmt")).write_text(
                    text.replace("VertexLitGeneric", "LightmappedGeneric"), newline="\n")
            text = text.replace("LightmappedGeneric", "VertexLitGeneric")
            if name == "quay_lamp":
                # The brush's unlit pass draws black on a studio model.
                text = text.replace("UnlitGeneric", "VertexLitGeneric").replace(
                    "{", '{\n "$selfillum" "1"\n "$selfillumtint" "[1 .79 .49]"', 1)
            # HL2 has no cloth surface definition. Carpet is the fabric
            # surface used by the yard's velvet and the sound gallery.
            text = text.replace('"cloth"', '"carpet"')
            surface = re.search(r'"\$surfaceprop"\s+"([^"]+)"', text)[1]
            texture = re.search(r'"\$basetexture"\s+"([^"]+)"', text)[1]
            if texture.startswith(NS):
                with (stage / (texture[len(NS):]+".vtf")).open("rb") as f:
                    header = f.read(48)
                    size = struct.unpack_from("<H", header, 16)[0]
                    if name.startswith("glass_"):
                        # The garden panes store their transmission colour in
                        # the image. Carry that same colour on the model too.
                        rgb = " ".join(f"{c:.4g}" for c in struct.unpack_from("<3f", header, 32))
                        text = text.replace("{", '{\n "$color" "['+rgb+']"', 1)
            else:
                size = SIZES[texture]
        # Hunter plates advance UV by one every 47.45 units. Centre the
        # texture on the 2x2 coupon at UV (1,1) and retain world scale.
        su, sv, *_ = quay.UV.get(reference(name), (scales.get(reference(name), .25),)*2)
        u, v = 47.45/(size*su), 47.45/(size*sv)
        transform = f'center 1 1 scale {u:.8f} {v:.8f} rotate 0 translate 0 0'
        text = text.replace("{", '{\n "$model" "1"\n "$basetexturetransform" "' + transform + '"', 1)
        key = "paint_" + entry
        (stage / (key+".vmt")).write_text(text+"\n", newline="\n")
        catalogue.append(f'    {{"{NS}{key}", "{surface}"}},')
    return "return {\n"+"\n".join(catalogue)+"\n}\n"


def signs(Sign):
    return [
        Sign(-1380, Y+114, 56, 0, "Paint yard", "Take the west gate.", "Bring the Material tool."),
        Sign(X+216, Y-84, 55, -64, "Sound strip", "Paint the floor and wall.", "Walk here. Hit the wall."),
        Sign(-1932, Y+112, 55, -55, "Matching finishes", "Left is the real wall.", "Paint the right plate."),
        Sign(DISPLAY_X-354, DISPLAY_Y, 60, -90, "Full frame", "Wall left, plate right.", "Check all four edges."),
        Sign(DISPLAY_X+354, DISPLAY_Y, 60, -90, "Yard camera", "This screen looks back", "at the sound strip."),
    ]


def coupons():
    # Normal toward visitor. The sweep starts at the northwest corner.
    for i, name in enumerate(NAMES):
        if i < 13:
            dx, dy, yaw, nx, ny = (i-6)*202, 1300, -90, 0, -1
        elif i < 26:
            dx, dy, yaw, nx, ny = (19-i)*202, -1300, 90, 0, 1
        elif i < 38:
            dx, dy, yaw, nx, ny = -1350, (i-32)*202+101, 0, 1, 0
        else:
            delta = (43-i)*202+101
            dx, dy, yaw, nx, ny = 1350, delta+(104 if delta>0 else -104), 180, -1, 0
        yield i+1, name, X+dx, Y+dy, yaw, nx, ny


def build(m, box, faced, scales):
    details = []
    sky, stone, iron = quay.SKY, quay.CAST, quay.DARK
    def solid(mat, x0, y0, z0, x1, y1, z1, *, world=False, projection=None):
        target = m.world if world else details
        target.append(m.solid(box(x0,y0,z0,x1,y1,z1), mat, projection=projection))

    # Entrance is flush with the existing garden paving west of the lenses.
    west, east, south, north = X-1504, -1664, Y-1456, Y+1456
    solid(faced(up=quay.CONCRETE), west,south,-64,east,north,0,world=True)
    for bounds in [(west-16,south,-64,west,north,1040),
                   (west-16,south-16,-64,east+16,south,1040),
                   (west-16,north,-64,east+16,north+16,1040),
                   (west,south,1024,east,north,1040),
                   (east,south,-64,east+16,Y-90,1040),
                   (east,Y+90,-64,east+16,north,1040),
                   (east,Y-90,156,east+16,Y+90,1040)]:
        solid(sky,*bounds,world=True)
    solid(quay.PAVERS,east,Y-90,-64,-1536,Y+90,0,world=True)
    for y in (Y-114,Y+90):
        solid(quay.BRICK,east,y,0,-1536,y+24,156,world=True)
    solid(iron,east,Y-114,156,-1536,Y+114,180,world=True)
    for x in (-1676,-1544):
        for y in (Y-114,Y+90):
            solid(iron,x,y,0,x+20,y+24,180)
            solid(quay.RED,x-1,y-1,36,x+21,y+25,52)
        solid(iron,x,Y-114,156,x+20,Y+114,180)
    for y in (Y-60,Y+56):
        solid(quay.PAVERS,X+150,y,0,east,y+4,1)

    def plate(key, model, x, y, z, angles):
        m.entity(dict(classname="prop_physics", targetname="paint_"+key,
                      model=f"models/hunter/plates/plate{model}.mdl",
                      origin=f"{x} {y} {z}", angles=angles, solid=6,
                      spawnflags=8, physdamagescale=0, fademindist=-1))

    # Large isolated target and walkable runway. No backing brush between
    # either plate and the visitor. The acoustic paths see the painted body.
    plate("wall","8x8",X,Y+290,191,"90 -90 0")
    plate("floor","4x8",X,Y+94,2,"0 0 0")
    for x in (X-204,X+192):
        solid(iron,x,Y+283,0,x+12,Y+299,392)
        solid(quay.RED,x-1,Y+282,42,x+13,Y+300,62)
        solid(quay.CREAM,x-1,Y+282,346,x+13,Y+300,362)
    solid(iron,X-204,Y+282,383,X+204,Y+300,395)
    for x in (X-105,X+96):
        solid(iron,x,Y-96,0,x+9,Y+284,4)
        for j in range(5):
            solid(quay.RED,x,Y-96+90*j,4,x+9,Y-85+90*j,5)
    for y in (Y,Y+288):
        m.entity(dict(classname="env_cubemap",origin=f"{X} {y} 96",cubemapsize=0))

    # Three matching bezels looking south across the west-gate walk.
    # Fronts coincide at y=DISPLAY_Y. The red sill marks the tool target.
    for offset, key in ((-200, None), (0, "display_screen"), (200, "display_camera")):
        x, y = DISPLAY_X+offset, DISPLAY_Y
        left, right = x-DISPLAY_W//2, x+DISPLAY_W//2
        bottom, top = 64-DISPLAY_H//2, 64+DISPLAY_H//2
        solid(iron, left-4,y-2,0, right+4,y+11,bottom)
        solid(iron, left-4,y-2,top, right+4,y+11,top+5)
        solid(iron, left-4,y-2,bottom, left,y+11,top)
        solid(iron, right,y-2,bottom, right+4,y+11,top)
        solid(iron, left,y+4,bottom, right,y+11,top)
        if key:
            plate(key,"2x2",x,y+1.25,64,"90 -90 0")
            solid(quay.RED if offset==0 else quay.CREAM, left+5,y-3,3, right-5,y-2,7)
        else:
            # The live buffer is a model material. Mount its fixed face
            # on a real wall, independent of the Material tool override.
            solid(iron, left,y+1,bottom, right,y+4,top)
            m.entity(dict(classname="prop_dynamic_override", targetname="yard_screen_wall",
                          model="models/specter_showcase/paint/reference_tile.mdl",
                          origin=f"{x} {y+1.25} 64", angles="90 -90 0",
                          solid=0, fademindist=-1))

    for idx, name, x, y, yaw, nx, ny in coupons():
        rx, ry = -ny, nx
        def rail(mat, start, end, depth, front, lo, hi, projection=None):
            a,b = x+rx*start+nx*depth, y+ry*start+ny*depth
            c,d = x+rx*end+nx*front, y+ry*end+ny*front
            solid(mat,min(a,c),min(b,d),lo,max(a,c),max(b,d),hi,projection=projection)
        rail(iron,-101,101,-22,5,0,8)
        rail(iron,-101,101,-22,5,104,111)
        rail(iron,-101,-99,-22,5,8,104)
        rail(iron,-2,2,-22,4,8,104)
        rail(quay.RED,6,94,0,6,4,7)
        # A contrast strip behind both panes makes clear tints visible.
        rail(quay.CREAM,-99,101,-42,-37,0,111)
        rail(iron,-99,101,-37,-36,38,53)
        rail(quay.RED,-99,101,-37,-36,70,78)
        ref = reference(name)
        # Align the front of the BSP wall to the same patch of the scan
        # as the Hunter plate. Only the test piece has a local UV origin.
        su, sv, *_ = quay.UV.get(ref, (scales.get(ref,.25),)*2)
        projection = {(nx, ny, 0): (f"{rx} {ry} 0", "0 0 -1", su, sv,
                                    (50.5-x*rx-y*ry)/su, 55.5/sv)}
        rail(ref,-98,-3,-3,0,8,103,projection)
        plate(f"sample_{idx:02}","2x2",x+50.5*rx-1.5*nx,y+50.5*ry-1.5*ny,55.5,f"90 {yaw} 0")
    m.entity({"classname":"func_detail"},details)


# Source uses the studio model's surface for traces and footsteps, even when
# VPhysics has a different material. A screen changes only the UVs.
# Local X runs down the installed upright panel, Y runs to the right.
PANEL = {"sample": (2,2), "wall": (8,8), "floor": (4,8),
         "display": (DISPLAY_H/PITCH, DISPLAY_W/PITCH)}
SURFACES = "brick carpet computer concrete flesh glass ice metal paper plaster plastic tile wood".split()


def panel_smd(w, h, frame=False):
    # Same footprint and 47.45-unit UV pitch as the stock Hunter jig.
    # StudioMDL pads each side of the hull by 0.25 units. This leaves an
    # acoustic thickness of exactly 3 units, like the reference brush.
    x, y, z = w*PITCH/2, h*PITCH/2, 1.25
    lines = ["version 1", "nodes", '0 "root" -1', "end", "skeleton",
             "time 0", "0 0 0 0 0 0 0", "end", "triangles"]
    for axis, a, b in ((2,0,1),(0,1,2),(1,2,0)):
        for sign in (-1,1):
            normal = [0]*3
            normal[axis] = sign
            points = []
            for u, v in ((-1,-1),(1,-1),(1,1),(-1,1)):
                pos = [x,y,z]
                pos[axis] *= sign
                pos[a] *= u
                pos[b] *= v
                # The SMD loader stores V as 1-v. Keep the normal material
                # pitch, but map one complete live image onto either broad
                # face of a display. The thin edges inherit the border UV.
                if frame:
                    uv = (.5+pos[1]/(2*y), .5-pos[0]/(2*x))
                else:
                    uv = (1+pos[b]/PITCH, -pos[a]/PITCH)
                # StudioMDL turns this SMD basis a quarter turn on import.
                coords = (pos[1],-pos[0],pos[2],normal[1],-normal[0],normal[2])
                points.append("0 " + " ".join(f"{n:g}" for n in (*coords,*uv)))
            for tri in ((0,1,2),(0,2,3)):
                lines.append("myplastic")
                lines.extend(points[i] for i in (tri if sign==1 else reversed(tri)))
    return "\n".join(lines+["end",""])


def compile_panels(game, out):
    import subprocess
    work = out / "paint_panels"
    work.mkdir(parents=True, exist_ok=True)
    models = game / "garrysmod/models/specter_showcase/paint"
    outputs = []
    # All the Hunter fixtures start on tile. The two stock screen effects
    # preserve that substrate, so they need just one extra mesh per shape.
    variants = [(key, dims, False) for key,dims in PANEL.items()]
    variants += [("frame_"+key, dims, True) for key,dims in PANEL.items()]
    variants.append(("reference", PANEL["display"], True))
    for shape, dims, frame in variants:
        smd = work / f"{shape}.smd"
        mesh = panel_smd(*dims, frame=frame)
        if shape=="reference":
            mesh = mesh.replace("\nmyplastic\n", "\nscreenspace\n")
        if not smd.exists() or smd.read_text()!=mesh:
            smd.write_text(mesh,newline="\n")
        for surface in (["tile"] if frame else SURFACES):
            stem = f"{shape}_{surface}"
            qc = work / f"{stem}.qc"
            commands = f'''$modelname "specter_showcase/paint/{stem}.mdl"
$staticprop
$body plate "{shape}.smd"
$cdmaterials "{"models" if shape=="reference" else "hunter"}/"
$surfaceprop "{surface}"
$sequence idle "{shape}.smd"
$collisionmodel "{shape}.smd"
{{
    $mass 150
}}
'''
            required = [models/f"{stem}.{ext}" for ext in ("mdl","phy","vvd","dx90.vtx")]
            if (not qc.exists() or commands!=qc.read_text() or not all(p.is_file() for p in required)
                    or min(p.stat().st_mtime for p in required)<smd.stat().st_mtime):
                qc.write_text(commands,newline="\n")
                subprocess.run([game/"bin/studiomdl.exe","-quiet","-game",game/"garrysmod",qc],
                               cwd=work,check=True)
            if not all(p.is_file() for p in required):
                raise SystemExit(f"Incomplete physical plate for {stem}")
            outputs.extend(p for p in models.glob(stem+".*") if p.suffix in (".mdl",".phy",".vvd",".vtx"))
    return outputs
