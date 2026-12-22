// What is remembered of the light on each small patch of the scene: which lamps get there, how much of the sun, and all
// that comes over other surfaces. Patches are found by their place and the side they face, not by whose they are. The
// records match specter-render's cells.rs.
import scene;
import spectral;
import random;
import surface;
import rays;
import relief;

static const uint CELLS = 1 << 18;
// A patch is in one of so many places, one after the other
static const uint ROW = 8;
static const uint LAMPS = 16;
// A new patch goes through all lamps, so many each time it is looked at
static const uint LOOKS = 512;
// No more than so many looks count: what they found before that is forgotten bit by bit
static const float MEMORY = 64;

// How far from the eye patches begin to get larger, and how wide they are up to there
static const float NEAR = 256;
static const float LEAST = 16;

// Below how many lux outside two levels are told apart, and by how much of the brighter they must differ to be
static const float OUTDOOR_LEAST = 1e-4;
static const float OUTDOOR_APART = 0.02;

// How much of what a patch learnt, while the light outside was `was` lux, the light outside now no longer has: 0 while
// the two are within OUTDOOR_APART of each other (as where the sky's picture is measured a little otherwise as the eye
// turns), else the share of the brighter that the darker lacks
float outdoorGone(float was)
{
    float now = frame->outdoor;
    float gone = 1 - (min(now, was) + OUTDOOR_LEAST) / (max(now, was) + OUTDOOR_LEAST);
    return gone > OUTDOOR_APART ? gone : 0;
}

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
    // (what lies in water is another patch than what lies out of it in the same place, as where a wall goes into it:
    // the light on the one is not that on the other. Nor are water's depths, seen at its surface, the floor that lies
    // about as high beside it: that the lamp over a pool lights the one says nothing of the other)
    uint kind = side | uint(lit.far) << 3 | uint(firstbithigh(uint(size))) << 4 | uint(lit.medium != 0) << 10
        | uint(lit.depths) << 11;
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
    // (and over that, the water it lies in, where Lit.medium says that: shaders/learn.slang)
    spot.far = uint(lit.far) | lit.medium << 1;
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
    {
        // (one of its bumps does not stand for all of it)
        Lit plain = lit;
        plain.normal = lit.flat;
        putSpot(cell, plain);
    }
    if (frame->cells.used[cell] != frame->number)
        frame->cells.used[cell] = frame->number;
    return cell;
}

// The water a place lies in that is known to lie in some, as its patch says, which only what lies in water meets: 0
// where that patch is not kept.
uint waterOf(Lit lit)
{
    lit.medium = 1;
    uint cell = findCell(lit);
    return cell == NONE ? 0 : frame->cells.spots[cell].far >> 1;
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

// How much of a lamp's strength there would be on a surface with nothing in between, about; and how much that matters.
float reach(Lit lit, Skin skin, Lamp* lamp)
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
        float2 at = float2(dot(-along, lamp.right), dot(along, lamp.up)) / max(ahead, 1e-4);
        // (dark parts of the picture matter little, but are not left out)
        strength *= ahead > 0 && all(abs(at) < 1) ? 0.01 + dot(textures[NonUniformResourceIndex(lamp.picture)]
            .SampleLevel(smooth, at * 0.5 + 0.5, 0).rgb, float3(0.2126, 0.7152, 0.0722)) : 0;
    }
    return strength > 0 ? strength * skin.worth(along, lamp.radius * rsqrt(square)) : 0;
}

// How bright the light is that falls there from lamps that move and what else glows, with nothing in between.
float movingOn(Lit lit)
{
    Skin skin = Skin.matt(lit.normal);
    float sum = 0;
    for (uint i = frame->lampsFixed; i < frame->lampCount; i++)
        sum += frame->lamps[i].bright * reach(lit, skin, frame->lamps + i);
    for (uint i = 0; i < frame->state->glows; i++)
        sum += frame->glows[i].bright * reach(lit, skin, frame->glows + i);
    return sum * PI;
}

// How much of one lamp's light there is on a surface, shadows included. `through`: how much of it gets as far as to where
// the surface begins; below 0: that has not been looked for.
Bands lampOn(Lit lit, uint which, inout Random random, out float through)
{
    Lamp lamp = frame->lamps[which];
    Arriving a = arriving(lit, lamp, lamp.place + onBall(random.both()) * lamp.radius);
    through = 0;
    if (a.light.most() <= 0)
        return Bands(0);
    float open = lit.dent.lets(a.along, lit.flat);
    if (open <= 0)
    {
        through = -1;
        return Bands(0);
    }
    float until = max(a.distance - lamp.holder, 0);
    Wet wet;
    through = passage(lit.start(), a.along, until, lit.layers(), wet);
    // (what bent of it comes from shaders/caustics.slang's paths, where they are known: none of it gets here straight)
    if (through > 0 && lampBentThere(lit, which, wet))
        through = 0;
    if (through <= 0)
        return Bands(0);
    return a.light * wet.kept(until) * (open * through);
}

// A lamp that was hidden whenever it was looked for is still looked for this often, beside one that never was.
static const float DOUBT = 0.1;

// All lamps' light on a surface: one of them, for all, picked by how much it would bring and how often it got here.
// Those its patch knows are all weighed, as are those that move, and what else `glows`; of the others, one by chance
// stands for all.
// `mirrored`: how bright it is for each of it, as from a mirror. What would be less bright than `least` is mostly left
// out, and counts for more when it is not.
Bands lampsFrom(Lit lit, Skin skin, uint cell, bool fixed, bool glows, float least, inout Random random,
    out bool moves, out float mirrored)
{
    moves = false;
    mirrored = 0;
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
                float w = frame->lamps[which].bright * reach(lit, skin, frame->lamps + which)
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
            float w = frame->lamps[other].bright * reach(lit, skin, frame->lamps + other) * frame->lampsFixed;
            // (brighter than those it knows are on average: one that was just switched on, perhaps)
            if (cell != NONE && w * LAMPS > sum * frame->lampsFixed)
                frame->cells.gists[cell].told = other + 1;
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
        float w = frame->lamps[i].bright * reach(lit, skin, frame->lamps + i);
        sum += w;
        if (w > 0 && random.next() * sum < w)
        {
            picked = i;
            weight = w;
            count = 1;
            slot = NONE;
        }
    }
    uint glowing = NONE;
    for (uint i = 0; glows && i < frame->state->glows; i++)
    {
        float w = frame->glows[i].bright * reach(lit, skin, frame->glows + i);
        sum += w;
        if (w > 0 && random.next() * sum < w)
        {
            glowing = i;
            weight = w;
        }
    }
    if (glowing != NONE)
    {
        moves = true;
        return glowOn(lit, skin, glowing, random, mirrored) * (sum / weight);
    }
    if (picked == NONE)
        return Bands(0);
    if (least > 0)
    {
        float kept = min(sum / least, 1);
        if (random.next() >= kept)
            return Bands(0);
        sum /= kept;
    }
    moves = picked >= frame->lampsFixed;
    float3 way = frame->lamps[picked].place - lit.place;
    float away = max(length(way), 1e-3);
    mirrored = skin.mirrors(way / away, frame->lamps[picked].radius / away);
    float through;
    Bands light = lampOn(lit, picked, random, through);
    // What is learnt of it here, the patch learns
    if (slot != NONE && through >= 0 && random.next() < 0.25)
        InterlockedAdd(frame->cells.tests[cell * LAMPS + slot], 0x10000 + (random.next() < through ? 1 : 0));
    return light * (count * sum / weight);
}

// Whether what is remembered of a patch will do for a place on it that is seen from so far away.
bool hasDirect(Gist gist, Lit lit, float distance)
{
    return (gist.flags & GIST_MIXED) == 0 || distance > 3 * cellSize(lit.place);
}

// What a surface gives back of the light its patch remembers, but for what it mirrors of other surfaces: where those are
// matters too much for that. `even`: how much it gives back of what falls on it, as long as nothing mirrors; `clear`: how
// bright what it mirrors comes out; `part`: how much of evenly bright surroundings it does.
// What is straight from lights comes from about one side.
Bands givenOn(Gist gist, Skin skin, float part, Bands even, Bands clear)
{
    Bands on = even * (1 - part) * gist.all;
    if (part <= 0)
        return on;
    float focus = float(gist.flags >> 16) / 65535;
    Bands straight = gist.all + unpackBands(gist.rest) * -1;
    return on + clear * straight * lerp(part / PI, skin.mirrors(unpackDirection(gist.towards), 0), focus);
}

// How often at least to look for what a surface mirrors, however little its patch remembers of that, as a part of how much
// of evenly bright surroundings it mirrors.
static const float SELDOM = 0.1;

// How often to look for what a surface mirrors of others: as much as that likely is of all it gives back, going by what
// its patch remembers to fall on it from them. `known`: what it gives back besides.
float glances(Gist gist, float part, Bands clear, Bands known)
{
    float much = (clear * unpackBands(gist.rest)).brightness() * part / PI;
    return clear.brightness() * part > 0 ? max(much / max(much + known.brightness(), 1e-20), SELDOM * part) : 0;
}

// A cosine-weighted sky visibility sample. Shadowed areas keep their
// skylight in direct mode, without evaluating another surface's radiance.
Bands visibleSky(Lit lit, Bands matt, inout Random random)
{
    float3 along = leaving(lit.normal, random.both());
    if (dot(along, lit.flat) <= 0 || matt.most() <= 0)
        return Bands(0);
    Wet wet;
    float open = lit.far ? passage(lit.start(), along, 1e7, LAYER_FAR, wet)
        : passageOfSky(lit.start(), along, lit.layers(), wet);
    if (open <= 0)
        return Bands(0);
    return skyBands(along) * wet.kept(1e7) * matt * (PI * open * lit.dent.lets(along, lit.flat));
}

// What goes on from a place.
struct Given
{
    Bands all;
    Bands moving; // that of it which comes from lamps that move
    float change; // how bright that of it is that is about to be another
};

// What a surface gives back towards `view` of all light that falls on it: of what its patch remembers, as far as that
// will do, and traced on where not. `even` and `clear` as in `givenOn`. `sharp`: it is seen so sharply that nothing
// straight from a light will do that is the same for a whole patch. `counted`: what its patch remembers is, and only
// what lamps that move bring there is not, nor what it mirrors of other surfaces; `looks`: how often to go on to those.
Given giving(Lit lit, float3 view, Gloss gloss, Bands even, Bands clear, float distance, bool sharp, bool counted,
    float looks, inout Random random)
{
    Given given = {};
    while (true)
    {
        Skin skin = Skin.of(lit.normal, view, gloss, 0, clear.brightness());
        float part = givenBack(gloss, skin.upright);
        Bands matt = even * (1 - part);
        skin.even = matt.brightness() * PI;
        uint cell = NONE;
        if (sharp)
        {
            // Now from this patch and now from the next, so that there is no edge between them
            Lit near = lit;
            near.place += mul(float3(random.both() - 0.5, 0) * cellSize(lit.place), around(lit.flat));
            cell = findCell(near);
        }
        if (cell == NONE)
            cell = findCell(lit);
        Gist gist = {};
        if (cell != NONE)
            gist = frame->cells.gists[cell];
        bool good = (gist.flags & (GIST_READY | GIST_SPLIT)) == GIST_READY;
        bool direct = good && !sharp && hasDirect(gist, lit, distance);
        sharp = false;
        // How often to go on as from a mirror
        float much = clear.brightness() * part;
        float often = much > 0 ? much / (much + matt.brightness() * PI) : 0;
        if (good && !counted)
        {
            Bands known = direct ? givenOn(gist, skin, part, even, clear) : matt * unpackBands(gist.rest);
            given.all = given.all + known;
            given.moving = given.moving + matt * unpackBands(gist.moving);
            given.change += known.brightness() * gist.trend;
            often = glances(gist, part, clear, known);
        }
        float mirrored;
        if (!direct && !counted)
        {
            Bands falls = sunOn(lit, skin, random, mirrored);
            given.all = given.all + falls * (matt + clear * mirrored);
            // (and what water and clear solids bent of lamps' light there, or mirrors turned, as matt: else in `direct`)
            bool bentKnown;
            given.all = given.all + lampsBent(lit, false, bentKnown) * matt;
        }
        bool moves;
        Bands lamps = lampsFrom(lit, skin, cell, !direct && !counted, true, 0, random, moves, mirrored);
        lamps = lamps * (matt + clear * mirrored);
        given.all = given.all + lamps;
        if (moves)
            given.moving = given.moving + lamps;
        if ((frame->flags & FRAME_DIRECT_ONLY) != 0)
        {
            given.all = given.all + visibleSky(lit, matt, random);
            return given;
        }
        // On to where the rest comes from: as from a mirror, or from anywhere
        if (counted)
            often = looks;
        bool glance = random.next() < often;
        if (!glance && (good || counted))
            return given;
        counted = false;
        float share = 0;
        Way way = Way.on(lit, glance ? glanced(skin, lit.flat, random.both(), share)
            : above(leaving(lit.normal, random.both()), lit.flat));
        way.within = lit.medium;
        Bands both = glance ? clear * (share / often) : matt * (PI / (1 - often));
        Lit next;
        bool on = way.next(NoGlints(), random, next, even, clear, gloss);
        given.all = given.all + both * way.found;
        if (!on)
            return given;
        float left = clamp(even.most() + clear.most() * gloss.reflects, 0.05, 0.9);
        if (random.next() >= left)
            return given;
        even = both * even * (1 / (left * PI));
        clear = both * clear * (1 / left);
        view = -way.along;
        distance = length(next.place - lit.place);
        lit = next;
        // (said once more, as a compiler does not see that it is so)
        lit.dent = Dent.none();
        lit.which = 0;
    }
}
