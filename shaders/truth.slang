// The slow way, with nothing kept, shared or guessed: what every faster one has to come out at. One path for each pixel,
// as long as chance lets it be, added to those of all pictures before.
import scene;
import spectral;
import random;
import surface;
import rays;
import relief;

// Light that leaves a place in the depth of a surface may meet that again, further on. If it does, goes there: `even` and
// `clear` as in Way.
bool again(inout Lit lit, inout Way way, inout Random random, out Bands even, out Bands clear, out Gloss gloss)
{
    even = Bands(0);
    clear = Bands(0);
    gloss = {};
    if (!lit.dent.any())
        return false;
    Hit hit = {};
    hit.instance = lit.which.x;
    hit.part = lit.which.y;
    hit.triangle = lit.which.z;
    // (nothing moves while this looks)
    hit.toWorld = frame->instances[hit.instance].before;
    // Out to where it is over everything, or down to under that
    float3 tall = mul(around(lit.flat), way.along);
    float rise = tall.z > 0 ? 1 - lit.dent.high : -lit.dent.high;
    float long = rise / (abs(tall.z) > 1e-4 ? tall.z : tall.z < 0 ? -1e-4 : 1e-4);
    float2 far = (lit.dent.right * tall.x + lit.dent.up * tall.y) * long;
    uint steps = uint(clamp(ceil(2 * lit.dent.places(far)), 4, 512));
    float before = 0, part = 0;
    bool met = false;
    for (uint i = 1; i <= steps && !met; i++)
    {
        before = part;
        part = float(i) / steps;
        // (a hair must be between them: it lies on the surface)
        met = lit.dent.highAt(lit.dent.at + far * part, lit.dent.level) > lit.dent.high + rise * part + 0.002;
    }
    if (!met)
        return false;
    for (uint i = 0; i < 8; i++)
    {
        float half = 0.5 * (before + part);
        if (lit.dent.highAt(lit.dent.at + far * half, lit.dent.level) > lit.dent.high + rise * half + 0.002)
            part = half;
        else
            before = half;
    }
    lit.place += (way.along - dot(way.along, lit.flat) * lit.flat) * (part * long * lit.dent.deep);
    // (beyond the triangle's edges too)
    hit.corner = Corners.of(lit.which, hit.toWorld, lit.place).shares.yz;
    hit.look();
    Material m = frame->materials[hit.surface.material];
    lit.dent.at += far * part;
    lit.dent.high = saturate(lit.dent.high + rise * part);
    lit.normal = hit.surface.normal;
    float wide = exp2(lit.dent.level) / 4096;
    Shown shown = shownAt(m, hit.surface, wide);
    hit.bend(m, way.along, wide);
    lit.normal = hit.surface.normal;
    gloss = glossAt(m, hit.surface, wide);
    shown.color = lifted(m, shown.color, gloss.lifts);
    Bands sheen = Bands(1);
    if (gloss.metal > 0 && random.next() < gloss.metal)
    {
        gloss.metal = 1;
        sheen = asMetal(gloss, shown.color, max(dot(lit.normal, -way.along), 0.002));
        shown.color = 0;
    }
    even = way.carried * surfaceBands(shown.color);
    clear = way.carried * sheen;
    return true;
}

// The sun's light that what mirrors throws, where a ray that does not come from the eye meets it: as AllGlints has it
// for the eye's own, but all its bumps are one here, as for every later segment. (Lamps' is still to come; and a mirror
// that gives back all as from one, of no roughness at all, throws none here: that only caustics.slang's paths find)
struct SunGlints : Glints
{
    Bands shown(Lit lit, Skin skin, inout Random random)
    {
        float mirrored;
        Bands falls = sunOn(lit, skin, random, mirrored);
        return falls * mirrored;
    }

    static bool sharp() { return false; }

    // (the reference parts the colours of all its ways)
    static bool splits() { return true; }

    static uint places() { return 0; }
};

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->size))
        return;
    Random random = Random(pixel, frame->summed, 2);
    Eye eye = frame->eye;
    float2 at = (pixel + random.both()) / float2(frame->size) * 2 - 1;
    Way way = {};
    way.from = frame->state->eyeFrom;
    way.along = normalize(eye.forward + at.x * eye.right - at.y * eye.up);
    way.spread = frame->spread;
    way.layers = LAYER_HELD;
    way.own = 0;
    way.glows = true;
    way.carried = Bands(1);
    way.found = Bands(0);
    Lit lit;
    Bands even, clear;
    Gloss gloss;
    // (what shows in a mirror that the eye does not look at, or into, is light that mirrors throw: SunGlints has the
    // sun's)
    bool sharp = true;
    // (what the eye sees first keeps the light paths from the sun bring it)
    bool looked = true;
    while ((!sharp && again(lit, way, random, even, clear, gloss))
        || (sharp ? way.next(AllGlints(), random, lit, even, clear, gloss)
            : way.next(SunGlints(), random, lit, even, clear, gloss)))
    {
        sharp = false;
        // What is given back evenly, of what is not mirrored, and that as by many tiny mirrors
        float part = givenBack(gloss, max(dot(lit.normal, -way.along), 0.002));
        even = even * ((1 - part) / PI);
        Skin skin = Skin.of(lit.normal, -way.along, gloss, even.brightness() * PI, clear.brightness());
        float mirrored;
        Bands falls = sunOn(lit, skin, random, mirrored, looked);
        looked = false;
        way.found = way.found + falls * (even + clear * mirrored);
        falls = lampsOn(lit, skin, true, random, mirrored);
        way.found = way.found + falls * (even + clear * mirrored);
        float glance = skin.clear * part;
        glance /= max(glance + skin.even, 1e-12);
        float3 along;
        float unused;
        if (random.next() < glance)
            along = skin.glance(random.both(), unused);
        else
            along = leaving(lit.normal, random.both());
        float upright = dot(along, lit.normal);
        if (upright <= 0)
            break;
        float likely = (1 - glance) * upright / PI + (glance > 0 ? glance * skin.chance(along) : 0);
        way.carried = (even + clear * skin.mirrors(along, 0)) * (upright / max(likely, 1e-12));
        // The less is left to carry, the sooner a path ends, and what goes on counts for more. (Between walls that take
        // nothing away, it ends all the same.)
        float left = min(way.carried.most(), 0.98);
        if (random.next() >= left)
            break;
        way.carried = way.carried * (1 / left);
        way.from = lit.start();
        // (from within its depth it may go down)
        way.along = lit.dent.any() ? along : above(along, lit.flat);
        way.spread = 0.2;
        way.layers = lit.far ? LAYER_FAR : LAYER_WORLD | LAYER_OPENING;
        way.own = LAYER_OWN;
        way.glows = false;
        way.within = lit.medium;
    }
    float4* sum = frame->sum + pixel.y * frame->size.x + pixel.x;
    float4 all = float4(way.found.color(), 1);
    if (frame->summed > 1)
        all += *sum;
    *sum = all;
    light[pixel] = float4(clamp(wide(all.rgb) / all.a * frame->held, 0, MOST_HELD), 1);
}
