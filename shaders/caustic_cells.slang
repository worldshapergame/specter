// Light that water and clear solids bent, or mirrors turned, on its way from the sun: shaders/caustics.slang sends
// paths from the sun through them and lays the light they bring down here, on small patches of the surfaces they come
// to. The sun's light on a surface (rays.slang's sunOn) and on a patch of cells.slang (learn.slang) is read back from
// here. Patches are made only where the eye looks for that light, near where paths laid some down of late: so they are
// no more than a picture has, however far the paths go. The records match specter-render's caustics.rs.
//
// Paths are sent from the plane that faces the sun, in square tiles around where the eye is on it. A surface whose way
// to the sun goes through a face that bends light asks for paths from the tile it is in and those around it, as far as
// light can come from to it; once all those were sent paths for a few frames in a row, what they brought is all the
// sun's light there is for it, and a place none came to is dark. Until then, and where it asks for nothing, the light
// that goes straight through counts, as it did before: so no place gets darker than that for want of paths.
import scene;
import spectral;
import random;

// Where the light is kept: in rows of so many places, a patch in one of them.
static const uint CAUSTIC_SLOTS = 1 << 19;
static const uint CAUSTIC_ROW = 8;

// So many tiles across each level, the tiles of each level twice as wide as the one before; the first ones so many
// metres wide.
static const uint TILES_ACROSS = 16;
static const uint TILE_LEVELS = 10;
static const uint TILE_SLOTS = TILES_ACROSS * TILES_ACROSS * TILE_LEVELS;
static const float TILE_LEAST = 1.25;
// A tile a surface asked for light from goes on being sent paths for so many frames after that.
static const uint LINGERS = 32;
// Light may come to a place from so many tiles around the one it is in, at most: from further, the light that comes
// straight through is taken there.
static const uint REACH_MOST = 3;
// In so many frames in a row all the tiles light may come from were sent paths, before what came is trusted.
static const uint TRUSTED_AFTER = 4;
// Of all tiles, one in so many is looked over for what mirrors the sun in each frame the passes run in, by so many paths
// across each: so many paths in all.
static const uint CAUSTIC_LOOKS_EVERY = 8;
static const uint CAUSTIC_LOOKS_ACROSS = 4;
static const uint CAUSTIC_LOOKS = TILE_SLOTS / CAUSTIC_LOOKS_EVERY * CAUSTIC_LOOKS_ACROSS * CAUSTIC_LOOKS_ACROSS;

// Patches are as wide as so many pixels of the traced picture are where they are, but no less than so many metres; for
// the slow way half that.
static const float CELL_PIXELS = 2;
static const float CELL_LEAST = 0.005;
// Near where they get twice as wide, light is laid down in both sizes: so near, as a share of the way from one to the
// next.
static const float CELL_BOTH = 0.08;

// Light is counted in steps, so many for the light of the sun on a surface that faces it.
static const float CAUSTIC_STEPS = 4096;
// Light that comes over still things is found anew over so many frames; over what moves, over so many.
static const float CAUSTIC_MEMORY = 32;
static const float CAUSTIC_MEMORY_MOVING = 2;
// A tile no path laid light down under for so many frames has none to be read.
static const uint CAUSTIC_KEPT = 256;
// A patch is made where light is looked for; one no one looked at for so many frames is let go.
static const uint CAUSTIC_UNREAD = 16;
// In a patch's state, over the number of frames counted: some light came to it over something that moves.
static const uint CAUSTIC_MOVING = 0x10000;

// The axes of the plane the tiles lie on, and the way to the sun that it faces.
float3x3 tileAxes()
{
    return around(frame->caustics.towards);
}

float tileWidth(uint level)
{
    return TILE_LEAST * frame->unitsPerMeter * exp2(float(level));
}

// Where a place is on the plane.
float2 onTiles(float3x3 axes, float3 place)
{
    return float2(dot(place, axes[0]), dot(place, axes[1]));
}

// Of a level's tiles, the one the eye is in.
int2 tileOfEye(float2 eye, uint level)
{
    return int2(floor(eye / tileWidth(level)));
}

// The level of the tiles there are of a place on the plane: the first whose tiles around the eye have it; TILE_LEVELS
// if none has.
uint tileLevel(float2 on, float2 eye)
{
    for (uint level = 0; level < TILE_LEVELS; level++)
    {
        int2 apart = int2(floor(on / tileWidth(level))) - tileOfEye(eye, level);
        if (all(apart >= -int(TILES_ACROSS / 2)) && all(apart < int(TILES_ACROSS / 2)))
            return level;
    }
    return TILE_LEVELS;
}

// Where a tile is kept.
uint tileSlot(uint level, int2 at)
{
    uint2 place = uint2(at) & (TILES_ACROSS - 1);
    return (level * TILES_ACROSS + place.y) * TILES_ACROSS + place.x;
}

// Where the tile a place is in is kept, and its level: false if there is none.
bool tileOf(float3 place, out uint slot, out uint level)
{
    float3x3 axes = tileAxes();
    float2 on = onTiles(axes, place);
    level = tileLevel(on, onTiles(axes, frame->eye.position));
    slot = 0;
    if (level >= TILE_LEVELS)
        return false;
    int2 at = int2(floor(on / tileWidth(level)));
    slot = tileSlot(level, at);
    // (shaders/caustics_plan.slang made it the tile there in this frame)
    return all(frame->caustics.tiles[slot].at == at);
}

// Whether the light the paths found is all the sun's light at a place whose way to the sun goes through a face that
// bends light, `far` from it at most: else the light that goes straight through is. If it `asks` (the eye looks at
// it), it asks for paths from where light may come from to it. `aside`: how far aside of where light falls a face may
// have turned it at most, for each unit of way.
bool causticsCover(float3 place, float far, float aside, bool asks)
{
    uint slot, level;
    if (!tileOf(place, slot, level))
        return false;
    CausticTile* tile = frame->caustics.tiles + slot;
    float around = ceil(far * aside / tileWidth(level));
    // (from further than paths are sent from, what comes straight through is taken: none are asked for it)
    if (around > REACH_MOST)
        return false;
    uint reach = uint(around);
    if (asks && tile.wanted != frame->number)
        tile.wanted = frame->number;
    if (asks && reach > tile.reach && reach > tile.asked)
        InterlockedMax(tile.asked, reach);
    return tile.reach >= reach && tile.run >= TRUSTED_AFTER;
}

// Says that under a tile there is something that mirrors the sun's light onto something else: it is sent paths for a
// while.
void causticsMirror(uint slot)
{
    if (frame->caustics.tiles[slot].mirrors != frame->number)
        frame->caustics.tiles[slot].mirrors = frame->number;
}

// How far aside of where it would fall a face that bends light turns light at most, for each unit of its way beyond:
// once, into something `eta` times slower from air, by as much as all light that comes along its face is turned; but
// out of a solid as well, a face on the way in and one on the way out, so as much as that again at most.
float causticAside(float eta, bool solid)
{
    return solid ? 1 : sqrt(max(1 - 1 / (eta * eta), 0));
}

// The levels of the patches near a place, by how far it is from the eye: so many times as wide as the least.
float cellLevel(float3 place)
{
    float pixel = 2 * length(frame->eye.up) / max(float(frame->size.y), 1);
    float wide = CELL_PIXELS * pixel * distance(place, frame->eye.position);
    float least = CELL_LEAST * frame->unitsPerMeter;
    return max(log2(max(wide, least) / least), 0);
}

float cellWidth(uint level)
{
    return CELL_LEAST * frame->unitsPerMeter * exp2(float(level)) * (frame->caustics.truth != 0 ? 0.5 : 1);
}

// What a patch is known by: where it is in its level's widths, which side it faces and its level; in which row it is,
// and never 0.
uint2 causticName(int3 at, uint side, uint level)
{
    uint kind = side | level << 3;
    uint a = Random.mix(uint(at.x) + Random.mix(uint(at.y) + Random.mix(uint(at.z) + Random.mix(kind + 101))));
    uint b = Random.mix(uint(at.z) + Random.mix(uint(at.x) + Random.mix(uint(at.y) + Random.mix(kind + 7))));
    return uint2(a % (CAUSTIC_SLOTS / CAUSTIC_ROW) * CAUSTIC_ROW, max(b, 1));
}

// The patches a place on a surface has light from, of one level. They lie in a grid across the two axes it faces least,
// and each is in the layer of such grids where the plane of the surface is at its middle: so for a writer and a reader
// on the same plane they are the same ones.
struct CausticCorners
{
    int3 at[4];
    float4 shares; // how much of each, as from a square between their middles
    uint side;
    float width;
    float across;  // how much smaller a piece of the surface is seen along that axis than it is

    // The four around the place, or with `one`, the one it is in alone.
    static CausticCorners of(float3 place, float3 flat, uint level, bool one)
    {
        CausticCorners corners;
        float width = cellWidth(level);
        float3 steep = abs(flat);
        uint axis = steep.x > steep.y && steep.x > steep.z ? 0 : steep.y > steep.z ? 1 : 2;
        uint u = axis == 0 ? 1 : 0, v = axis == 2 ? 1 : 2;
        float2 on = float2(place[u], place[v]) / width - (one ? 0 : 0.5);
        int2 first = int2(floor(on));
        float2 rest = one ? 0 : on - float2(first);
        for (uint k = 0; k < 4; k++)
        {
            int2 at = first + int2(k & 1, k >> 1);
            float2 off = (float2(at) + 0.5) * width - float2(place[u], place[v]);
            float there = place[axis] - (flat[u] * off.x + flat[v] * off.y) / flat[axis];
            // (what lies on a multiple of the width is not now in this layer and now in that)
            int deep = int(floor(there / width + (flat[axis] < 0 ? -0.25 : 0.25)));
            corners.at[k] = int3(at, deep);
        }
        corners.shares = float4((1 - rest.x) * (1 - rest.y), rest.x * (1 - rest.y), (1 - rest.x) * rest.y,
            rest.x * rest.y);
        corners.side = axis * 2 + (flat[axis] < 0 ? 1 : 0);
        corners.width = width;
        corners.across = steep[axis];
        return corners;
    }
};

// Where a patch is kept, or NONE.
uint causticFind(int3 at, uint side, uint level)
{
    uint2 name = causticName(at, side, level);
    for (uint i = 0; i < CAUSTIC_ROW; i++)
        if (frame->caustics.keys[name.x + i] == name.y)
            return name.x + i;
    return NONE;
}

// The same, and room is made for it if there is any (what it is known by takes a place no one else takes).
uint causticMake(int3 at, uint side, uint level)
{
    uint2 name = causticName(at, side, level);
    uint free = NONE;
    for (uint i = 0; i < CAUSTIC_ROW; i++)
    {
        uint key = frame->caustics.keys[name.x + i];
        if (key == name.y)
            return name.x + i;
        if (key == 0 && free == NONE)
            free = name.x + i;
    }
    for (; free < name.x + CAUSTIC_ROW; free++)
    {
        uint key;
        InterlockedCompareExchange(frame->caustics.keys[free], 0, name.y, key);
        if (key == 0)
            InterlockedAdd(frame->caustics.work->cells, 1);
        if (key == 0 || key == name.y)
            return free;
    }
    InterlockedAdd(frame->caustics.work->lost, 1);
    return NONE;
}

// What a step of light is: so much of the light that falls on each unit of a surface.
float causticStep()
{
    return frame->sun.most() / CAUSTIC_STEPS;
}

// Lays down `flux` of each wavelength, falling at a place on a surface of the plane `flat` faces: on the four patches
// around it as much of it as is nearer to each, or with `one`, all on the one it is in. Only where light is looked for
// are there patches: what falls elsewhere is lost.
void causticLay(float3 place, float3 flat, Bands flux, uint level, bool one, bool moving, inout Random random)
{
    CausticCorners corners = CausticCorners.of(place, flat, level, one);
    Bands steps = flux * (corners.across / (corners.width * corners.width * max(causticStep(), 1e-30)));
    for (uint k = 0; k < (one ? 1 : 4); k++)
    {
        float share = corners.shares[k];
        if (share <= 0)
            continue;
        uint slot = causticFind(corners.at[k], corners.side, level);
        if (slot == NONE)
            continue;
        // (by chance one more or not, so that light of less than a step is not lost)
        Bands these = steps * share;
        float by = random.next();
        uint4 low = uint4(max(these.low + by, 0)), high = uint4(max(these.high + by, 0));
        uint* sums = frame->caustics.sums + slot * 8;
        for (uint i = 0; i < 4; i++)
        {
            if (low[i] > 0)
                InterlockedAdd(sums[i], low[i]);
            if (high[i] > 0)
                InterlockedAdd(sums[4 + i], high[i]);
        }
        if (moving && (frame->caustics.states[slot] & CAUSTIC_MOVING) == 0)
            InterlockedOr(frame->caustics.states[slot], CAUSTIC_MOVING);
    }
}

// The light that came bent or mirrored from the sun to a place on a surface of the plane `flat` faces, on each unit of
// it; `known`: whether paths were sent to some of the patches around it yet. Where paths laid light down near it of
// late, those patches are made if `makes`, so that paths bring light to them from the next frame on.
Bands causticAt(float3 place, float3 flat, bool makes, out bool known)
{
    known = false;
    uint slot, level;
    if (!tileOf(place, slot, level))
        return Bands(0);
    uint lit = frame->caustics.tiles[slot].lit;
    if (lit == 0 || frame->number - lit > CAUSTIC_KEPT)
        return Bands(0);
    uint size = uint(cellLevel(place));
    CausticCorners corners = CausticCorners.of(place, flat, size, false);
    Bands all = Bands(0);
    float shares = 0;
    for (uint k = 0; k < 4; k++)
    {
        if (corners.shares[k] <= 0)
            continue;
        uint cell = makes ? causticMake(corners.at[k], corners.side, size)
            : causticFind(corners.at[k], corners.side, size);
        if (cell == NONE)
            continue;
        if (makes && frame->caustics.reached[cell] != frame->number)
            frame->caustics.reached[cell] = frame->number;
        // (one made just now, which no path was sent to yet, says nothing)
        if ((frame->caustics.states[cell] & 0xffff) == 0)
            continue;
        all = all + frame->caustics.held[cell] * corners.shares[k];
        shares += corners.shares[k];
    }
    known = shares > 0;
    return known ? all * (1 / shares) : Bands(0);
}

// The same over a patch about `wide` across, of the patches there are: the mean of four places spread over it, of
// those known.
Bands causticOver(float3 place, float3 flat, float wide, out bool known)
{
    float3x3 axes = around(flat);
    Bands all = Bands(0);
    uint count = 0;
    for (uint k = 0; k < 4; k++)
    {
        float2 at = (float2(k & 1, k >> 1) - 0.5) * (wide * 0.5);
        bool there;
        Bands light = causticAt(place + axes[0] * at.x + axes[1] * at.y, flat, false, there);
        if (there)
        {
            all = all + light;
            count++;
        }
    }
    known = count > 0;
    return known ? all * (1 / float(count)) : Bands(0);
}
