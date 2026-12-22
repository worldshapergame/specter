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
//
// Lamps throw such light too: the brightest few near the eye send paths from their bulbs, over tiles of the ways they
// shine to, and what those bring is laid down on patches of their own. Where a lamp sends paths, its light that goes
// straight through water or a clear solid to a place is left out once those patches are known there.
import scene;
import spectral;
import random;

// Where the light is kept: in rows of so many places, a patch in one of them. (Where two sizes of patch meet, both are
// made and read; rows of 8 then filled up now and then where many patches are)
static const uint CAUSTIC_SLOTS = 1 << 20;
static const uint CAUSTIC_ROW = 16;

// So many tiles across each level, the tiles of each level twice as wide as the one before; the first ones so many
// metres wide.
static const uint TILES_ACROSS = 16;
static const uint TILE_LEVELS = 10;
static const uint TILE_SLOTS = TILES_ACROSS * TILES_ACROSS * TILE_LEVELS;
static const float TILE_LEAST = 1.25;
// A tile a surface asked for light from goes on being sent paths for so many frames after that.
static const uint LINGERS = 32;
// Where a path laid light down is kept for so many frames, and as many more.
static const uint LANDED_EVERY = 8;
// Light may come to a place from so many tiles around the one it is in, at most: from further, the light that comes
// straight through is taken there.
static const uint REACH_MOST = 3;
// In so many frames in a row all the tiles light may come from were sent paths, before what came is trusted.
static const uint TRUSTED_AFTER = 2;
// Of all tiles, one in so many is looked over for what mirrors the sun in each frame the passes run in, by so many paths
// across each: so many paths in all.
static const uint CAUSTIC_LOOKS_EVERY = 8;
static const uint CAUSTIC_LOOKS_ACROSS = 4;
static const uint CAUSTIC_LOOKS = TILE_SLOTS / CAUSTIC_LOOKS_EVERY * CAUSTIC_LOOKS_ACROSS * CAUSTIC_LOOKS_ACROSS;

// So many lamps send paths at most, each over so many tiles across of the ways it shines to; their tiles are kept after
// the sun's.
static const uint LAMP_SOURCES = 8;
static const uint LAMP_TILES_ACROSS = 8;
static const uint LAMP_TILES = LAMP_TILES_ACROSS * LAMP_TILES_ACROSS;
static const uint LAMP_TILE_SLOTS = LAMP_SOURCES * LAMP_TILES;
static const uint ALL_TILE_SLOTS = TILE_SLOTS + LAMP_TILE_SLOTS;
// A lamp's squares where its paths found nothing are each sent one path only in every so many frames, in turn; all of
// them in every frame while the lamp is new, or moved or turned of late, so that where its light turns is found at once.
static const uint LAMP_EXPLORE_EVERY = 4;
// Where paths from lamps laid light down of late is kept in a coarse grid over the world, so many places, each so many
// metres wide.
static const uint LAMPS_LIT_SLOTS = 1 << 14;
static const float LAMPS_LIT_WIDTH = 2;

// What patches hold: the light that came from the sun, or that from lamps.
static const uint FROM_SUN = 0;
static const uint FROM_LAMPS = 1;

// Each tile is so many squares across. Those under which a path met something that bends or mirrors the sun's light in
// the last two frames, and those beside them, are sent paths in a grid, as many in each; each of the others only one, to
// find out whether something is under it.
static const uint SQUARES_ACROSS = 8;
static const uint SQUARES = SQUARES_ACROSS * SQUARES_ACROSS;
// A square is sent so many paths across at most, and for the slow way so many. (Where few squares find something that
// turns light, as a small lens a lamp shines on, those few get all the paths there are)
static const uint SQUARE_PATHS_MOST = 128;
static const uint SQUARE_PATHS_MOST_SLOW = 256;

// Patches are as wide as so many pixels of the traced picture are where they are, but no less than so many metres; for
// the slow way half that.
static const float CELL_PIXELS = 2;
static const float CELL_LEAST = 0.005;
// Near where they get twice as wide, light is laid down in both sizes, and read from both, the more from the one it is
// nearer: so near, as a share of the way from one to the next. (Read from one, the eye would see a ring round itself
// where the size changes, as it moves.)
static const float CELL_BOTH = 0.15;
// A lamp's light that falls wider than FOOTPRINT_MOST patches is laid down on patches so many levels wider, and
// those are read too: so wide, it lies smooth over them, where over the narrow ones it would come in specks.
static const uint LAMP_BROAD = 3;
// Where a path came to is found some hundredths of a unit out, as a place the eye looks at is found a little out: where
// a surface lies so near the edge between two layers of patches (in metres), each may take it to be in the other, and
// light would be laid down where no one reads it. There both are read, and laid on the other where the one is not.
static const float LAYER_DOUBT = 0.001;

// Light is counted in steps, so many for the light of the sun on a surface that faces it.
static const float CAUSTIC_STEPS = 4096;
// Light that comes over still things is found anew over so many frames at most; over what moves, over so many.
static const float CAUSTIC_MEMORY = 32;
static const float CAUSTIC_MEMORY_MOVING = 1;
static const uint CAUSTIC_MOVED_LAST = 0x400000;
// What came to a patch is held to be new light, and what was known of it is let go, where in two frames in a row it
// was further from that the same way than it changed by of late, so many times as much, and than such a share of it
// besides. (Not where that is so in one frame only: one path more or less by chance where few come would be taken as
// all there is, and light would come out brighter where it is sparse)
static const float CAUSTIC_SURE = 2;
static const float CAUSTIC_CHANGES = 0.1;
// For each patch, the light that came to it in the frame of each wavelength.
static const uint CAUSTIC_SUMS = 8;
// A tile no path laid light down under for so many frames has none to be read.
static const uint CAUSTIC_KEPT = 256;
// A patch is made where light is looked for; one no one looked at for so many frames is let go.
static const uint CAUSTIC_UNREAD = 16;
// A patch the eye looked at in so many frames before at most is one it looks at of late, for where paths are sent.
static const uint CAUSTIC_SEEN_LATELY = 2;
// In a patch's state, over the number of frames counted: some light came to it over something that moves; and in the
// frame before, more came than was known by so much, or less. And paths of a grid came to it, of those sent many to
// each square they are in, in this frame, the one before or the one before that: what comes in every frame. Only what
// such paths bring is sure enough that a change of it is let go of what was known: the few that look about a square
// with nothing under it of late come now and then, and what they bring is only right in the long run.
static const uint CAUSTIC_MOVING = 0x10000;
static const uint CAUSTIC_ROSE = 0x20000;
static const uint CAUSTIC_FELL = 0x40000;
static const uint CAUSTIC_DENSE = 0x80000;
static const uint CAUSTIC_DENSE_LAST = 0x100000;
static const uint CAUSTIC_DENSE_BEFORE = 0x200000;
// The most steps one path adds to a patch at once, so that no sum overflows.
static const float CAUSTIC_ADD_MOST = 268435456;

// Whether lamp `which` of the frame sent paths for long enough that what they bring is all its light there is through
// water and clear solids, where it is known.
bool lampBends(uint which)
{
    for (uint i = 0; i < LAMP_SOURCES; i++)
    {
        CausticLamp source = frame->caustics.sources[i];
        if (source.lamp == which + 1)
            return source.since >= TRUSTED_AFTER;
    }
    return false;
}

// Where in the coarse grid over the world a place is kept.
// Whether the squares of a lamp's tiles where nothing was found are sent paths only in turn in this frame.
bool lampExploresInTurn(CausticLamp source)
{
    return frame->caustics.truth == 0 && source.since > 2 * LAMP_EXPLORE_EVERY
        && frame->number - source.moved > 2 * LAMP_EXPLORE_EVERY;
}

// Of the squares of a lamp's tile kept in `slot`, those whose turn it is in this frame.
uint64_t lampSquaresInTurn(uint slot)
{
    return 0x1111111111111111ull << ((frame->number - slot) % LAMP_EXPLORE_EVERY);
}

// Where a lamp shines to, in one number (11, 11 and 10 bits), and back: to see whether it turned.
uint packWay(float3 way)
{
    uint3 at = uint3(saturate(way * 0.5 + 0.5) * float3(2047, 2047, 1023) + 0.5);
    return at.x | at.y << 11 | at.z << 22;
}

float3 unpackWay(uint packed)
{
    uint3 at = uint3(packed & 2047, (packed >> 11) & 2047, packed >> 22);
    return float3(at) / float3(2047, 2047, 1023) * 2 - 1;
}

uint lampsLitSlot(float3 place)
{
    int3 at = int3(floor(place / (LAMPS_LIT_WIDTH * frame->unitsPerMeter)));
    return Random.mix(uint(at.x) + Random.mix(uint(at.y) + Random.mix(uint(at.z) + 0x51))) % LAMPS_LIT_SLOTS;
}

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

// Says that under a square of a tile a path met something that bends or mirrors the sun's light: from the next frame on
// it is sent many paths.
void causticsMark(uint slot, uint square)
{
    CausticTile* tile = frame->caustics.tiles + slot;
    uint bit = 1u << (square & 31);
    if (square < 32)
    {
        if ((tile.marksLow & bit) == 0)
            InterlockedOr(tile.marksLow, bit);
    }
    else if ((tile.marksHigh & bit) == 0)
        InterlockedOr(tile.marksHigh, bit);
}

// The squares of a tile that are sent many paths in this frame: those found under in the last two frames, and if
// `beside`, those beside them. (One bit each, the first row in the lowest)
uint64_t causticSquares(CausticTile tile, bool beside)
{
    uint2 found = tile.found | tile.foundBefore;
    uint64_t all = uint64_t(found.x) | uint64_t(found.y) << 32;
    if (!beside)
        return all;
    // (beside: in the rows above and below, then to the left and right, but not round to the other side)
    uint64_t rows = all | all << SQUARES_ACROSS | all >> SQUARES_ACROSS;
    uint64_t left = 0x0101010101010101ull, right = left << (SQUARES_ACROSS - 1);
    return rows | (rows & ~right) << 1 | (rows & ~left) >> 1;
}

// Where a square of a tile begins on the plane, and how wide it is.
float2 squareAt(int2 tile, uint level, uint square, out float width)
{
    width = tileWidth(level) / SQUARES_ACROSS;
    return float2(tile) * tileWidth(level) + float2(square % SQUARES_ACROSS, square / SQUARES_ACROSS) * width;
}

// Says that under a tile there is something that mirrors the sun's light onto something else: it is sent paths for a
// while.
// Of the squares of the tile a place is under, the one it is under: false where there is no tile for it.
bool squareOf(float3 place, out uint slot, out uint square)
{
    uint level;
    square = 0;
    if (!tileOf(place, slot, level))
        return false;
    float2 within = onTiles(tileAxes(), place) / tileWidth(level) - float2(frame->caustics.tiles[slot].at);
    uint2 at = min(uint2(clamp(within, 0, 1) * SQUARES_ACROSS), SQUARES_ACROSS - 1);
    square = at.y * SQUARES_ACROSS + at.x;
    return true;
}

// Says that a path laid light down under a square of a tile.
void causticsLanded(uint slot, uint square)
{
    CausticTile* tile = frame->caustics.tiles + slot;
    uint bit = 1u << (square & 31);
    if (square < 32)
    {
        if ((tile.landing.x & bit) == 0)
            InterlockedOr(tile.landing.x, bit);
    }
    else if ((tile.landing.y & bit) == 0)
        InterlockedOr(tile.landing.y, bit);
}

// Whether a path laid light down under that square of late: in this frame, or in the last LANDED_EVERY to twice as many.
bool landedOfLate(uint slot, uint square)
{
    // (each by itself: the whole of a tile is many times as much to read)
    CausticTile* tile = frame->caustics.tiles + slot;
    uint2 all = tile.landing | tile.landed | tile.landedBefore;
    return ((square < 32 ? all.x : all.y) >> (square & 31) & 1) != 0;
}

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
    // Match the primary rays, including wide projections and zoom. The
    // original game frustum may cover only a fraction of the display.
    float pixel = 2 * frame->lensWidth / max(float(frame->size.x), 1);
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
uint2 causticName(int3 at, uint side, uint level, uint from)
{
    uint kind = side | level << 3 | from << 9;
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
    int4 beside;   // the other layer each may be in, -1 or 1 deeper, or 0 if none
    float4 shares; // how much of each, as from a square between their middles
    uint side;
    float width;
    float across;  // how much smaller a piece of the surface is seen along that axis than it is

    // The four around the place, or with `one`, the one it is in alone.
    static CausticCorners of(float3 place, float3 flat, uint level, bool one)
    {
        return of(place, flat, level, one, 0.5);
    }

    // The same, of light that falls over a box `half` of a patch wide each way from the place (at most half): as much
    // on each as falls on it.
    static CausticCorners of(float3 place, float3 flat, uint level, bool one, float2 half)
    {
        CausticCorners corners;
        float width = cellWidth(level);
        float3 steep = abs(flat);
        uint axis = steep.x > steep.y && steep.x > steep.z ? 0 : steep.y > steep.z ? 1 : 2;
        uint u = axis == 0 ? 1 : 0, v = axis == 2 ? 1 : 2;
        float2 on = float2(place[u], place[v]) / width - (one ? 0 : 0.5);
        int2 first = int2(floor(on));
        float2 rest = one ? 0 : saturate((on - float2(first) - 0.5) / (2 * max(half, 1e-3)) + 0.5);
        float doubt = min(LAYER_DOUBT * frame->unitsPerMeter / width, 0.25);
        for (uint k = 0; k < 4; k++)
        {
            int2 at = first + int2(k & 1, k >> 1);
            float2 off = (float2(at) + 0.5) * width - float2(place[u], place[v]);
            float there = place[axis] - (flat[u] * off.x + flat[v] * off.y) / flat[axis];
            // (what lies on a multiple of the width is not now in this layer and now in that)
            float layer = there / width + (flat[axis] < 0 ? -0.25 : 0.25);
            int deep = int(floor(layer));
            float into = layer - float(deep);
            corners.at[k] = int3(at, deep);
            corners.beside[k] = into < doubt ? -1 : into > 1 - doubt ? 1 : 0;
        }
        corners.shares = float4((1 - rest.x) * (1 - rest.y), rest.x * (1 - rest.y), (1 - rest.x) * rest.y,
            rest.x * rest.y);
        corners.side = axis * 2 + (flat[axis] < 0 ? 1 : 0);
        corners.width = width;
        corners.across = steep[axis];
        return corners;
    }
};

// A receiver is worth reserving only where a path is landing. Unlit
// receivers do not keep reserving space in the million-entry table.
// One stamp covers 4 x 4 cells in a single plane. A hash collision can only
// request extra space. The full key below still decides where light goes.
// The stamp array follows lampsLit in the allocation in caustics.rs.
uint landingBlock(int3 at, uint side, uint level, uint from)
{
    uint2 key = causticName(int3(at.xy >> 2, at.z), side, level, from);
    return LAMPS_LIT_SLOTS + (key.y & (CAUSTIC_SLOTS - 1));
}

// Where a patch is kept, or NONE. (Four places at a time: a row is one line of the card's cache, and four reads of it
// wait less than sixteen, as each waits for the one before)
uint causticFind(int3 at, uint side, uint level, uint from)
{
    uint2 name = causticName(at, side, level, from);
    uint4* row = (uint4*)(frame->caustics.keys + name.x);
    for (uint i = 0; i < CAUSTIC_ROW / 4; i++)
    {
        uint4 keys = row[i];
        uint same = (keys.x == name.y ? 1 : 0) | (keys.y == name.y ? 2 : 0) | (keys.z == name.y ? 4 : 0)
            | (keys.w == name.y ? 8 : 0);
        if (same != 0)
            return name.x + 4 * i + firstbitlow(same);
    }
    return NONE;
}

// The same, and room is made for it if there is any (what it is known by takes a place no one else takes).
uint causticMake(int3 at, uint side, uint level, uint from)
{
    uint2 name = causticName(at, side, level, from);
    uint free = NONE;
    // The aligned row occupies one cache line. Check four keys per load,
    // rechecking the first vacancy atomically below in case another lane won.
    uint4* row = (uint4*)(frame->caustics.keys + name.x);
    for (uint i = 0; i < CAUSTIC_ROW / 4; i++)
    {
        uint4 keys = row[i];
        uint same = (keys.x == name.y ? 1 : 0) | (keys.y == name.y ? 2 : 0) | (keys.z == name.y ? 4 : 0)
            | (keys.w == name.y ? 8 : 0);
        if (same != 0)
            return name.x + 4 * i + firstbitlow(same);
        uint empty = (keys.x == 0 ? 1 : 0) | (keys.y == 0 ? 2 : 0) | (keys.z == 0 ? 4 : 0) | (keys.w == 0 ? 8 : 0);
        if (empty != 0 && free == NONE)
            free = name.x + 4 * i + firstbitlow(empty);
    }
    for (; free < name.x + CAUSTIC_ROW; free++)
    {
        uint key;
        InterlockedCompareExchange(frame->caustics.keys[free], 0, name.y, key);
        if (key == 0)
        {
            frame->caustics.held[free].grid = int4(at, side | (level << 3) | (from << 9));
            InterlockedAdd(frame->caustics.work->cells, 1);
        }
        if (key == 0 || key == name.y)
            return free;
    }
    uint misses = WaveActiveCountBits(true);
    if (WaveIsFirstLane())
        InterlockedAdd(frame->caustics.work->lost, misses);
    return NONE;
}

// What a step of light is: so much of the light that falls on each unit of a surface. As much as the sun's light on a
// surface that faces it is so many, or the light the brightest lamp paths are sent from brings one metre away.
float causticStep()
{
    return max(frame->sun.most(), frame->caustics.work->lampLight) / CAUSTIC_STEPS;
}

// Lays down `flux` of each wavelength, falling at a place on a surface of the plane `flat` faces: on the four patches
// around it as much of it as is nearer to each, or with `one`, all on the one it is in. Only where light is looked for
// are there patches: what falls elsewhere is lost.
bool causticLay(float3 place, float3 flat, Bands flux, uint level, bool one, bool moving, bool dense, uint from,
    inout Random random)
{
    return causticLay(place, flat, flux, level, one, 0.5, moving, dense, from, random);
}

// The same, of light that falls over a box `half` of a patch wide each way from the place, at most half: on the four
// patches around it as much of it as falls on each; whether one of those the eye looked at of late.
bool causticLay(float3 place, float3 flat, Bands flux, uint level, bool one, float2 half, bool moving, bool dense,
    uint from, inout Random random)
{
    bool seen = false;
    // (a lamp's light spread past the coarse square its path came to marks its own, so its patches get made there too)
    if (from == FROM_LAMPS)
    {
        uint near = lampsLitSlot(place);
        if (frame->caustics.lampsLit[near] != frame->number)
            frame->caustics.lampsLit[near] = frame->number;
    }
    CausticCorners corners = CausticCorners.of(place, flat, level, one, half);
    Bands steps = flux * (corners.across / (corners.width * corners.width * max(causticStep(), 1e-30)));
    for (uint k = 0; k < (one ? 1 : 4); k++)
    {
        float share = corners.shares[k];
        if (share <= 0)
            continue;
        uint block = landingBlock(corners.at[k], corners.side, level, from);
        if (frame->caustics.lampsLit[block] != frame->number)
            frame->caustics.lampsLit[block] = frame->number;
        uint slot = causticFind(corners.at[k], corners.side, level, from);
        if (slot == NONE && corners.beside[k] != 0)
            slot = causticFind(corners.at[k] + int3(0, 0, corners.beside[k]), corners.side, level, from);
        if (slot == NONE)
            continue;
        if (frame->number - frame->caustics.reached[slot] <= CAUSTIC_SEEN_LATELY)
            seen = true;
        // (by chance one more or not, so that light of less than a step is not lost)
        Bands these = steps * share;
        float by = random.next();
        uint4 low = uint4(clamp(these.low + by, 0, CAUSTIC_ADD_MOST));
        uint4 high = uint4(clamp(these.high + by, 0, CAUSTIC_ADD_MOST));
        uint* sums = frame->caustics.sums + slot * CAUSTIC_SUMS;
        for (uint i = 0; i < 4; i++)
        {
            if (low[i] > 0)
                InterlockedAdd(sums[i], low[i]);
            if (high[i] > 0)
                InterlockedAdd(sums[4 + i], high[i]);
        }
        uint marks = (moving ? CAUSTIC_MOVING : 0) | (dense ? CAUSTIC_DENSE : 0);
        if ((frame->caustics.states[slot] & marks) != marks)
            InterlockedOr(frame->caustics.states[slot], marks);
    }
    return seen;
}

// The light that came bent or mirrored from the sun (or `from` lamps) to a place on a surface of the plane `flat` faces,
// on each unit of it; `known`: whether paths were sent to some of the patches around it yet. Where paths laid light down
// near it of late, those patches are made if `makes`, so that paths bring light to them from the next frame on.
Bands causticAt(float3 place, float3 flat, bool makes, uint from, out bool known)
{
    return causticAt(place, flat, makes, from, false, known);
}

// The same; and if `landing`, none of the sun's where no path laid light down near it of late, as is all that matters
// where the way to the sun goes through nothing that bends: what is kept of it fades away there in a few frames.
Bands causticAt(float3 place, float3 flat, bool makes, uint from, bool landing, out bool known)
{
    known = false;
    uint lit;
    if (from == FROM_SUN)
    {
        uint slot, square;
        if (!squareOf(place, slot, square))
            return Bands(0);
        lit = frame->caustics.tiles[slot].lit;
        if (landing && !landedOfLate(slot, square))
            return Bands(0);
    }
    else
        lit = frame->caustics.lampsLit[lampsLitSlot(place)];
    if (lit == 0 || frame->number - lit > CAUSTIC_KEPT)
        return Bands(0);
    float level = cellLevel(place);
    uint size = uint(level);
    float rest = level - size;
    float shares;
    Bands all = causticOfLevel(place, flat, size, makes, from, shares);
    known = shares > 0;
    // (as much of the other size as makes them meet halfway where the size changes)
    float twice = rest > 1 - CELL_BOTH ? 0.5 * (rest - (1 - CELL_BOTH)) / CELL_BOTH
        : rest < CELL_BOTH && size > 0 ? 0.5 * (CELL_BOTH - rest) / CELL_BOTH : 0;
    if (twice > 0)
    {
        float others;
        Bands other = causticOfLevel(place, flat, rest > 0.5 ? size + 1 : size - 1, makes, from, others);
        if (others > 0)
            all = known ? all * (1 - twice) + other * twice : other;
        known = known || others > 0;
    }
    // (and of a lamp's light that fell wide, what is on the wider patches)
    if (from == FROM_LAMPS && frame->caustics.truth == 0)
    {
        float broad;
        all = all + causticOfLevel(place, flat, size + LAMP_BROAD, makes, from, broad);
        known = known || broad > 0;
    }
    return all;
}

// The same, of the patches of one level, and how much of the place they stand for of those known.
Bands causticOfLevel(float3 place, float3 flat, uint size, bool makes, uint from, out float shares)
{
    CausticCorners corners = CausticCorners.of(place, flat, size, false);
    Bands all = Bands(0);
    shares = 0;
    for (uint k = 0; k < 4; k++)
    {
        if (corners.shares[k] <= 0)
            continue;
        bool active = true;
        if (frame->caustics.truth == 0)
        {
            uint stamp = frame->caustics.lampsLit[landingBlock(corners.at[k], corners.side, size, from)];
            active = stamp == frame->number;
            if (!active && corners.beside[k] != 0)
                active = frame->caustics.lampsLit[landingBlock(corners.at[k] + int3(0, 0, corners.beside[k]), corners.side, size, from)] == frame->number;
        }
        uint cell = makes && active ? causticMake(corners.at[k], corners.side, size, from)
            : causticFind(corners.at[k], corners.side, size, from);
        uint other = corners.beside[k] != 0
            ? causticFind(corners.at[k] + int3(0, 0, corners.beside[k]), corners.side, size, from) : NONE;
        bool known = false;
        for (uint n = 0; n < 2; n++)
        {
            uint one = n == 0 ? cell : other;
            if (one == NONE)
                continue;
            if (makes && (active || frame->caustics.squared[one] > 0) && frame->caustics.reached[one] != frame->number)
                frame->caustics.reached[one] = frame->number;
            // (one made just now, which no path was sent to yet, says nothing)
            if ((frame->caustics.states[one] & 0xffff) == 0)
                continue;
            all = all + frame->caustics.held[one].resolved * corners.shares[k];
            known = true;
        }
        // Missing energy in a covered but unlit block counts as zero.
        if (known || !active)
            shares += corners.shares[k];
    }
    return shares > 0 ? all * (1 / shares) : Bands(0);
}

// The same over a patch about `wide` across, of the patches there are: the mean of four places spread over it, of
// those known.
Bands causticOver(float3 place, float3 flat, float wide, uint from, out bool known)
{
    float3x3 axes = around(flat);
    Bands all = Bands(0);
    uint count = 0;
    for (uint k = 0; k < 4; k++)
    {
        float2 at = (float2(k & 1, k >> 1) - 0.5) * (wide * 0.5);
        bool there;
        Bands light = causticAt(place + axes[0] * at.x + axes[1] * at.y, flat, false, from, there);
        if (there)
        {
            all = all + light;
            count++;
        }
    }
    known = count > 0;
    return known ? all * (1 / float(count)) : Bands(0);
}
