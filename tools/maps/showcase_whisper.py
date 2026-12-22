"""The Whispering Gallery, west of Echo Yard's barrel vault.

Local x points east to the yard. The long axis is north/south. Keep the
whole wall at ear height intact, including the point above the stair.
"""

import math

if __package__:
    from .showcase_quay import (BRICK, CAST, CLEAR, CREAM, DARK, IRON,
                                NS, PAVERS, SKY, VOID, RED, loft)
else:
    from showcase_quay import (BRICK, CAST, CLEAR, CREAM, DARK, IRON,
                               NS, PAVERS, SKY, VOID, RED, loft)

STAIR_X = -3744
X, Y = -4156, -4412
A, C = 1664, 156
B = math.sqrt(A*A-C*C)
WALLS = 896
STEEL = NS+"quay_whisper_steel"


def signs(Sign):
    return [
        Sign(-1456, Y+136, 54, 0, "Whispering gallery",
             "Take the stairs under", "the steel oval."),
        # Face the landing and catch light from the east bell lamp above it.
        Sign(X+846, Y+142, 54, -35, "Two foci",
             "The oval sends sound", "red to white and back."),
        Sign(X+192, Y+C+72, 54, -38, "Listening focus",
             "Stand on white. Use", "RAM to stop or start."),
    ]


def build(m, box, faced, model, switch):
    details = []
    x_base = STAIR_X

    def cube(x0, y0, z0, x1, y1, z1):
        assert x0 < x1 and y0 < y1 and z0 < z1
        return box(x_base+x0, Y+y0, z0, x_base+x1, Y+y1, z1)

    def wall(mat, *bounds):
        m.world.append(m.solid(cube(*bounds), mat))

    def trim(mat, *bounds):
        details.append(m.solid(cube(*bounds), mat))

    def entity(kind, x, y, z, **props):
        m.entity(dict(classname=kind, origin=f"{x_base+x} {Y+y} {z}", **props))

    def fixture(x, y, z, power):
        entity("prop_static", x, y, z, model="models/props_c17/light_industrialbell01_on.mdl",
               solid=0, angles="0 90 0", fademindist=-1)
        entity("light", x, y, z-30, _light=f"255 226 185 {power}",
               _lightHDR="-1 -1 -1 1", _lightscaleHDR=1, _quadratic_attn=1)

    def slab(mat, points, bottom, top):
        def face(z):
            return [(X+x, Y+y, z) for x, y in points]
        details.append(m.solid(loft(face(bottom), face(top)), mat))

    def oval(rx, ry, count, y=0):
        # Endpoints lie on intersections of successive tangents, not on
        # a sampled chord. Every facet touches the true ellipse at its
        # midpoint and has the exact specular normal there, including the
        # four cardinal faces. Share endpoints to avoid gaps at the joins.
        scale = 1/math.cos(math.pi/count)
        return [(round(rx*scale*math.cos((2*i-1)*math.pi/count), 3),
                 round(y+ry*scale*math.sin((2*i-1)*math.pi/count), 3))
                for i in range(count)]

    def band(mat, inside, outside, z0, z1):
        for i in range(len(inside)):
            slab(mat, (inside[i-1], outside[i-1], outside[i], inside[i]), z0, z1)

    # A short brick throat through the existing western sky wall. The
    # floor of the new court is sealed below the entire stairwell.
    west, east, extent = X-STAIR_X-1830, 1904, 1760
    wall(SKY, west-16, -extent, -272, west, extent, 1040)
    for y in (-extent-16, extent):
        wall(SKY, west-16, y, -272, east+16, y+16, 1040)
    wall(SKY, west, -extent, 1024, east, extent, 1040)
    for front, back in ((-extent, -112), (112, extent)):
        wall(SKY, east, front, -272, east+16, back, 1040)
    wall(SKY, east, -112, 176, east+16, 112, 1040)
    wall(PAVERS, east, -112, -272, 2080, 112, 0)
    for y in (-140, 112):
        wall(BRICK, east, y, 0, 2080, y+28, 176)
    wall(CAST, east, -140, 176, 2080, 140, 204)
    fixture(1992, 0, 176, 200)
    for x in (1868, 2080):
        for y in (-142,110):
            trim(IRON, x, y, 0, x+32, y+32, 211)
            trim(CREAM, x-2, y-2, 182, x+34, y+34, 196)
            trim(RED, x-1, y-1, 34, x+33, y+33, 54)
        trim(DARK, x, -152, 176, x+32, 152, 218)

    # An automatic steel shutter closes the only way out below the floor.
    # Neither the moving door nor its trigger interrupts the reflector.
    tile = NS+"quay_whisper_stone"
    wall(faced(up=CAST, other=VOID), west, -extent, -272, east, extent, -144)
    for front, back in ((-extent,-80), (80,extent)):
        wall(faced(up=tile, north=CAST, south=CAST), west, front, -144, east, back, 0)
    wall(faced(up=tile, east=CAST), west, -80, -144, 760, 80, 0)
    wall(PAVERS, 1624, -80, -144, east, 80, 0)
    wall(faced(up=tile, other=CAST), 1048, -80, -16, 1336, 80, 0)
    for i in range(18):
        z = -8*(i+1)
        if z > -144:
            for x in (760+16*i, 1608-16*i):
                trim(CAST, x, -80, -144, x+16, 80, z)
                trim(CREAM, x, -80, z, x+16, 80, z+1)
    for x in (1076, 1310):
        fixture(x, 0, -16, 265)
    for y in (-90, 80):
        for l, r in ((752,1056), (1328,1632)):
            trim(DARK, l, y, 0, r, y+10, 9)
            trim(RED, l, y, 37, r, y+10, 43)
            for x in (l+4, (l+r)//2, r-10):
                trim(IRON, x, y+2, 9, x+6, y+8, 37)
    door = [m.solid(cube(1200,-80,-144,1212,80,-16), STEEL)]
    m.entity(dict(classname="func_door", targetname="whisper_shutter", speed=240,
                  movedir="0 90 0", wait=-1, lip=-4, spawnflags=0, dmg=0, noise1="", noise2=""), door)
    trigger = m.solid(cube(964,-80,-144,1420,80,-18), "tools/toolstrigger")
    m.entity(dict(classname="trigger_multiple", spawnflags=1, wait=0.1), [trigger],
             [("OnStartTouchAll","whisper_shutter,Open,,0,-1"),
              ("OnEndTouchAll","whisper_shutter,Close,,0.25,-1")])

    # The long smooth inner faces are uninterrupted from paving to cornice.
    # The outside of the old signal tank has blue steel ribs and a red cap.
    # Keep the underpass at the old coordinates. The wider oval grows west.
    x_base = X
    inner = oval(B, A, WALLS)
    outer = oval(B+40, A+40, WALLS)
    band(STEEL, inner, outer, 0, 384)
    band(DARK, oval(B-4,A-4,64), oval(B+58,A+58,64), 0, 22)
    band(RED, oval(B-4,A-4,64), oval(B+55,A+55,64), 342, 357)
    band(IRON, oval(B-30,A-30,64), oval(B+74,A+74,64), 362, 384)
    for i in range(0, WALLS, WALLS//32):
        x,y = outer[i]
        x,y = round(x),round(y)
        trim(IRON, x-12,y-12,22, x+12,y+12,362)
        trim(CREAM, x-14,y-14,296, x+14,y+14,314)
    # A continuous solid skylight over the central floor admits sun through
    # the trusses. The upper glass keeps the room closed even at the crown.
    opening = oval(760,1350,48)
    band(CAST, opening, oval(B+78,A+78,48), 384, 412)
    slab(CLEAR, opening, 384, 400)
    band(DARK, oval(748,1338,48), oval(796,1386,48), 363, 384)
    for k in range(-6,7):
        y = 206*k
        span = round(760*math.sqrt(1-(y/1350)**2))+40
        trim(DARK, -span,y-5,370, span,y+5,384)
    for x in (-364,0,364):
        extent_y = 1380 if x == 0 else 1220
        trim(IRON, x-5,-extent_y,356, x+5,extent_y,370)
    for x,y in oval(946,1400,12):
        fixture(round(x),round(y),384,540)
    for y in (0,-C,C):
        entity("env_cubemap", 0,y,68, cubemapsize=0)

    # Stock finishes on solid inlays. Both cross centres are at z=2, so the
    # standing player's ears and the centre of the strike coincide in height.
    for y,paint in ((-C,RED),(C,CREAM)):
        slab(DARK, oval(106,106,32,y), 0, 1)
        band(paint, oval(81,81,32,y), oval(99,99,32,y), 1, 2)
        trim(paint, -58,y-7,1, 58,y+7,2)
        for h in (y-58,y+7):
            trim(paint, -7,h,1, 7,h+51,2)
        for x in (-132,132):
            trim(DARK, x-14,y-5,0, x+14,y+5,1)
    # A recessed button beside the listening mark leaves ear-height rays clear.
    trim(DARK, -79,C-15,1, -70,C+15,55)
    trim(RED, -80,C-16,55, -66,C+16,58)
    switch("ram", X-68, Y+C, label="ram", z=30, yaw=0)

    # Stock ceramic clappers on an enamelled carriage. Source locates
    # the impact at the moving cup. Its origin reaches red on contact.
    y = -C
    for x in (-5,56):
        trim(DARK, x-10,y-16,2, x+10,y+16,6)
        trim(IRON, x-6,y-12,6, x+6,y+12,26)
    trim(DARK, -16,y-16,26, 70,y+16,31)
    for j in (-13,8):
        trim(IRON, -16,y+j,31, 70,y+j+5,54)
        trim(RED, -16,y+j,54, 70,y+j+5,58)
    for x in (-15,61):
        trim(IRON, x,y-8,31, x+8,y+8,58)
    trim(DARK, -8,y-8,52, 62,y+8,62)
    for j in (-2,1):
        trim(CREAM, -8,y+j,62, 62,y+j+1,62.75)
    for tag, x in (("face",-5),("ram",54)):
        entity("prop_physics", x,y,66, model="models/props_junk/garbage_coffeemug001a.mdl",
               angles="0 0 0", targetname="gallery_whisper_"+tag, spawnflags=8,
               solid=6, physdamagescale=0, fademindist=-1)
    m.entity({"classname":"func_detail"}, details)
