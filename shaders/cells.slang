// What is remembered of the light on each small patch of the scene: which lamps get there, how much of the sun, and all
// that comes over other surfaces. Patches are found by their place and the side they face, not by whose they are. The
// records match specter-render's cells.rs.
import scene;
import spectral;
import random;
import rays;

static const uint CELLS = 1 << 18;
// A patch is in one of so many places, one after the other
static const uint ROW = 8;
static const uint LAMPS = 16;
static const uint NONE = 0xffffffff;

// How far from the eye patches begin to get larger, and how wide they are up to there
static const float NEAR = 256;
static const float LEAST = 16;

float cellSize(float3 place)
{
    return LEAST * exp2(floor(log2(max(distance(place, frame->eye.position), NEAR) / NEAR)));
}

// The first place of its row, and what it is known by there; never 0.
uint2 nameOf(Lit lit)
{
    float size = cellSize(lit.place);
    // (what stands on a multiple of the size is not to be now on this side and now on that)
    int3 at = int3(floor(lit.place / size + lit.flat * 0.25));
    float3 steep = abs(lit.flat);
    uint axis = steep.x > steep.y && steep.x > steep.z ? 0 : steep.y > steep.z ? 1 : 2;
    uint side = axis * 2 + (lit.flat[axis] < 0 ? 1 : 0);
    uint kind = side | uint(lit.far) << 3 | uint(firstbithigh(uint(size))) << 4;
    uint a = Random.mix(uint(at.x) + Random.mix(uint(at.y) + Random.mix(uint(at.z) + Random.mix(kind))));
    uint b = Random.mix(uint(at.z) + Random.mix(uint(at.x) + Random.mix(uint(at.y) + Random.mix(kind + 77))));
    return uint2(a % (CELLS / ROW) * ROW, max(b, 1));
}

// Where a patch is kept, or NONE.
uint findCell(Lit lit)
{
    uint2 name = nameOf(lit);
    for (uint i = 0; i < ROW; i++)
        if (frame->cells.keys[name.x + i] == name.y)
            return name.x + i;
    return NONE;
}

// The same, and makes room for it if there is any; `made` by this call.
uint makeCell(Lit lit, out bool made)
{
    made = false;
    uint2 name = nameOf(lit);
    uint free = NONE;
    for (uint i = 0; i < ROW; i++)
    {
        uint key = frame->cells.keys[name.x + i];
        if (key == name.y)
            return name.x + i;
        if (key == 0 && free == NONE)
            free = name.x + i;
    }
    for (; free < name.x + ROW; free++)
    {
        uint key;
        InterlockedCompareExchange(frame->cells.keys[free], 0, name.y, key);
        made = key == 0;
        if (made || key == name.y)
            return free;
    }
    return NONE;
}

void putSpot(uint cell, Lit lit)
{
    Spot spot;
    spot.place = lit.place;
    spot.flat = packDirection(lit.flat);
    spot.normal = packDirection(lit.normal);
    spot.far = uint(lit.far);
    frame->cells.spots[cell] = spot;
}

// For what the eye sees: its patch is to be known, but how bright it is as a whole matters to nobody yet.
uint wantCell(Lit lit)
{
    bool made;
    uint cell = makeCell(lit, made);
    if (cell == NONE)
        return cell;
    if (made)
        putSpot(cell, lit);
    if (frame->cells.used[cell] != frame->number)
        frame->cells.used[cell] = frame->number;
    return cell;
}

// For what light comes from to somewhere else: the first in a frame to meet a patch says where its light is looked at.
uint meetCell(Lit lit)
{
    bool made;
    uint cell = makeCell(lit, made);
    if (cell == NONE)
        return cell;
    if (frame->cells.met[cell] != frame->number)
    {
        uint before;
        InterlockedExchange(frame->cells.met[cell], frame->number, before);
        if (before != frame->number)
        {
            putSpot(cell, lit);
            frame->cells.used[cell] = frame->number;
        }
    }
    return cell;
}

// How much of a lamp's strength there would be on a surface with nothing in between, about.
float reach(Lit lit, Lamp* lamp)
{
    float3 way = lamp.place - lit.place;
    float square = max(dot(way, way), 1e-6);
    float3 along = way * rsqrt(square);
    float strength = dot(along, lit.flat) > 0 && (lamp.far != 0) == lit.far
        ? max(dot(along, lit.normal), 0) / max(square, lamp.radius * lamp.radius) : 0;
    if (lamp.power > 0)
    {
        float within = dot(-along, lamp.along);
        strength *= within > lamp.outer
            ? within * pow(saturate((within - lamp.outer) / max(lamp.inner - lamp.outer, 1e-4)), lamp.power) : 0;
    }
    if (lamp.throws != 0)
    {
        float ahead = dot(-along, lamp.along);
        float2 at = float2(dot(along, lamp.right), dot(along, lamp.up)) / max(ahead, 1e-4);
        strength *= ahead > 0 && all(abs(at) < 1) ? 1 : 0;
    }
    return strength;
}

bool anyMoving(Lit lit)
{
    for (uint i = frame->lampsFixed; i < frame->lampCount; i++)
        if (frame->lamps[i].bright * reach(lit, frame->lamps + i) > 0)
            return true;
    return false;
}

// How much of one lamp's light there is on a surface, shadows included.
Bands lampOn(Lit lit, uint which, inout Random random, out float through)
{
    Lamp lamp = frame->lamps[which];
    Arriving a = arriving(lit, lamp, lamp.place + onBall(random.both()) * lamp.radius);
    through = 0;
    if (a.light.most() <= 0)
        return Bands(0);
    uint layers = lit.layers();
    // (a light at the player's own head does not stand in that head's shadow)
    float3 apart = lamp.place - frame->eye.position;
    if (lamp.throws != 0 && dot(apart, apart) < OWN_LIGHT * OWN_LIGHT)
        layers &= ~LAYER_OWN;
    through = passage(lit.start(), a.along, max(a.distance - lamp.holder, 0), layers);
    return a.light * through;
}

// A lamp that was hidden whenever it was looked for is still looked for this often, beside one that never was.
static const float DOUBT = 0.1;

// All lamps' light on a surface: one of them, for all, picked by how much it would bring and how often it got here.
// Those its patch knows are all weighed, as are those that move; of the others, one by chance stands for all.
Bands lampsFrom(Lit lit, uint cell, bool fixed, inout Random random, out bool moves)
{
    moves = false;
    float sum = 0;
    uint picked = NONE, slot = NONE;
    float weight = 0, count = 1;
    if (fixed && frame->lampsFixed > 0)
    {
        uint other = min(uint(random.next() * frame->lampsFixed), frame->lampsFixed - 1);
        if (cell != NONE)
        {
            for (uint i = 0; i < LAMPS; i++)
            {
                uint word = frame->cells.lamps[cell * LAMPS + i];
                if (word == 0)
                    break;
                uint which = (word & 0xffff) - 1;
                if (which == other)
                    other = NONE;
                float w = frame->lamps[which].bright * reach(lit, frame->lamps + which)
                    * max(float(word >> 16) / 65535, DOUBT);
                sum += w;
                if (w > 0 && random.next() * sum < w)
                {
                    picked = which;
                    weight = w;
                    slot = i;
                }
            }
        }
        if (other != NONE)
        {
            float w = frame->lamps[other].bright * reach(lit, frame->lamps + other) * frame->lampsFixed;
            sum += w;
            if (w > 0 && random.next() * sum < w)
            {
                picked = other;
                weight = w;
                count = frame->lampsFixed;
                slot = NONE;
            }
        }
    }
    for (uint i = frame->lampsFixed; i < frame->lampCount; i++)
    {
        float w = frame->lamps[i].bright * reach(lit, frame->lamps + i);
        sum += w;
        if (w > 0 && random.next() * sum < w)
        {
            picked = i;
            weight = w;
            count = 1;
            slot = NONE;
        }
    }
    if (picked == NONE)
        return Bands(0);
    moves = picked >= frame->lampsFixed;
    float through;
    Bands light = lampOn(lit, picked, random, through);
    // What is learnt of it here, the patch learns
    if (slot != NONE && random.next() < 0.25)
        InterlockedAdd(frame->cells.tests[cell * LAMPS + slot], 0x10000 + (random.next() < through ? 1 : 0));
    return light * (count * sum / weight);
}

// Whether what is remembered of a patch will do for a place on it that is seen from so far away.
bool hasDirect(Gist gist, Lit lit, float distance)
{
    return (gist.flags & GIST_MIXED) == 0 || distance > 3 * cellSize(lit.place);
}

// What falls on a place.
struct Fall
{
    Bands all;
    Bands moving; // that of it which comes from lamps that move
    float change; // how bright that of it is that is about to be another
};

// All light that falls on a place: from what its patch remembers, as far as that will do, and traced on where not.
Fall falling(Lit lit, float distance, inout Random random)
{
    Fall fall = {};
    Bands carried = Bands(1);
    while (true)
    {
        uint cell = findCell(lit);
        Gist gist = {};
        if (cell != NONE)
            gist = frame->cells.gists[cell];
        bool good = (gist.flags & (GIST_READY | GIST_SPLIT)) == GIST_READY;
        bool direct = good && hasDirect(gist, lit, distance);
        if (good)
        {
            Bands known = carried * (direct ? gist.all : unpackBands(gist.rest));
            fall.all = fall.all + known;
            fall.moving = fall.moving + carried * unpackBands(gist.moving);
            fall.change += known.brightness() * gist.trend;
        }
        if (!direct)
            fall.all = fall.all + carried * sunOn(lit, random);
        bool moves;
        Bands lamps = carried * lampsFrom(lit, cell, !direct, random, moves);
        fall.all = fall.all + lamps;
        if (moves)
            fall.moving = fall.moving + lamps;
        if (good)
            return fall;
        Way way;
        way.from = lit.start();
        way.along = leaving(lit.normal, random.both());
        way.spread = 0.2;
        way.layers = lit.far ? LAYER_FAR : LAYER_WORLD | LAYER_OPENING;
        way.own = LAYER_OWN;
        way.carried = Bands(1);
        way.found = Bands(0);
        if (dot(way.along, lit.flat) <= 0)
            return fall;
        Lit next;
        Bands color;
        bool on = way.next(random, next, color);
        fall.all = fall.all + carried * way.found * PI;
        if (!on)
            return fall;
        carried = carried * way.carried * color;
        float left = min(carried.most(), 0.9);
        if (random.next() >= left)
            return fall;
        carried = carried * (1 / left);
        distance = length(next.place - lit.place);
        lit = next;
    }
}
