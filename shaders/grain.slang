// What a surface is like closer up than its texture goes. What each part of a texture is made of is known (`STEP_GRAIN` in
// shaders/matter.slang), and for each kind of that there is a small piece of a real one, seen from very near
// (tools/matter/grain.py): which way it leans, how much brighter it is than around there and how much rougher. It lies on
// the surface as large as it is, and the same again, far smaller, on that: so there is always something finer, however
// near the eye comes. Only what is too small for the texture is taken of it, so it comes in from nothing.
import scene;
import random;

static const float GRAIN_PLACES = 512; // so many a piece is wide

// How it turns: any way, as what is drawn there runs, or as the texture itself does, like what is woven
static const float TURNS_NOT = -1;
static const float TURNS_ANY = 0;
static const float TURNS_DRAWN = 1;
static const float TURNS_STRAIGHT = 2;

// Each finer layer is so many levels smaller. What is larger than a place of this level is in none of them.
static const int FINER = 6;
static const float LARGEST = 7;

// For grain, an eye sees at once this part of what a shown pixel is wide, however sharp the textures are: what a
// texture shows of a place already is not laid over it again. (With nothing at all seen at once, as at sharpness 0,
// grain went on to the size of atoms everywhere, and far walls got a speckle and were shown a quarter brighter than
// with no grain at all.) A quarter, as the textures had it before
static const float GRAIN_SEEN = 0.25;

// As in shaders/matter.slang: so much the brightness of a texture changes where the picture of its grain is full.
static const float MOST_CHANGE = 0.5;

// So many corners of the pattern there are along a piece, around each of which it lies another way.
static const float CORNERS = 3;

// What it adds to a place on a surface.
struct Finer
{
    float2 lean = 0;
    float bright = 0; // a logarithm
    float rough = 0;
    float spread = 0; // the mean square of `lean`: so much less of that is too small to be seen
};

// Which way something is drawn there, along the texture's own sides.
float2 drawnAt(uint marks, float2 uv)
{
    float2 twice = textures[NonUniformResourceIndex(marks)].SampleLevel(smooth, uv, 0).gb * 2 - 1;
    float angle = 0.5 * atan2(twice.y, twice.x + 1e-5);
    return float2(cos(angle), sin(angle));
}

// A piece at a place in it, at one level less what it has at a coarser one: leaning, then brightness and roughness.
float4 pieceAt(Grain* grain, float2 at, float level, float coarser)
{
    Texture2D leans = textures[NonUniformResourceIndex(grain.leans)];
    Texture2D besides = textures[NonUniformResourceIndex(grain.besides)];
    float4 all = float4(leans.SampleLevel(smooth, at, level).xy, besides.SampleLevel(smooth, at, level).xy);
    if (coarser < LARGEST)
        return all - float4(leans.SampleLevel(smooth, at, coarser).xy, besides.SampleLevel(smooth, at, coarser).xy);
    return all - float4(0, 0, 0.5, 0.5);
}

// The piece all over the surface: it lies another way around each corner of a pattern of triangles, so that it is never
// seen to come again (after Mikkelsen, "Practical Real-Time Hex-Tiling", 2022). `across`: pieces in a texture's width.
float4 laid(Grain* grain, uint marks, float2 at, float2 across, float level, float coarser, int layer)
{
    if (grain.turns == TURNS_STRAIGHT)
        return pieceAt(grain, at, level, coarser);
    static const float DOWN = 1.15470054; // 2 / sqrt(3)
    float2 place = float2(at.x - at.y * DOWN / 2, at.y * DOWN) * CORNERS;
    float2 cell = floor(place);
    float2 part = place - cell;
    float rest = 1 - part.x - part.y;
    float upper = rest < 0 ? 1 : 0, way = 1 - 2 * upper;
    float3 weights = float3(rest * way, upper + part.y * way, upper + part.x * way);
    weights *= weights * weights;
    float4 all = 0;
    float squares = 0;
    for (uint i = 0; i < 3; i++)
    {
        float weight = weights[i];
        squares += weight * weight;
        if (weight < 1e-3)
            continue;
        float2 corner = cell + (i == 0 ? float2(upper, upper) : i == 1 ? float2(upper, 1 - upper) : float2(1 - upper, upper));
        Random random = Random(uint2(int2(corner)), uint(layer + 64), 5);
        float2 middle;
        middle.y = corner.y / (DOWN * CORNERS);
        middle.x = corner.x / CORNERS + middle.y * 0.57735027;
        float2 along;
        if (grain.turns == TURNS_DRAWN)
            along = drawnAt(marks, middle / across) * (random.next() < 0.5 ? 1 : -1);
        else
            sincos(2 * PI * random.next(), along.y, along.x);
        float2 from = at - middle;
        float2 turned = float2(dot(from, along), along.x * from.y - along.y * from.x);
        float4 has = pieceAt(grain, turned + random.both(), level, coarser);
        all += weight * float4(has.x * along - has.y * float2(along.y, -along.x), has.zw);
    }
    // (parts that have nothing to do with each other are weaker together)
    return all / sqrt(max(squares, 1e-9));
}

// What is finer there than the material's texture can say, for an eye that sees as much at once as `footprint`.
// `pixel`: what a shown pixel covers there, as wide in the texture (for GRAIN_SEEN).
Finer finerAt(Material m, Surface s, float footprint, float rough, float pixel)
{
    Finer all = {};
    footprint = max(footprint, pixel * GRAIN_SEEN);
    uint marks = m.maps.heights >> 16, others = m.maps2.heights >> 16;
    if ((marks & others) == NO_MAP || s.texelSpread <= 0)
        return all;
    float second = secondAt(m.flags, m.base2, m.mixed, s.uv, s.second, footprint);
    int base = second > 0.5 ? m.base2 : m.base;
    marks = second > 0.5 ? others : marks;
    if (marks == NO_MAP || base < 0)
        return all;
    uint width, height;
    textures[NonUniformResourceIndex(base)].GetDimensions(width, height);
    // (as fine as it was drawn is what counts)
    Maps maps = second > 0.5 ? m.maps2 : m.maps, old = second > 0.5 ? m.mapsBefore2 : m.mapsBefore;
    float texel = 1 / sqrt(float(width) * height);
    float2 square = float2(width, height) * texel;
    texel *= exp2(-lerp(float(old.finer()), float(maps.finer()), comesIn(m)));
    if (footprint >= texel)
        return all;

    // What most of it is made of around there
    Texture2D kinds = textures[NonUniformResourceIndex(marks)];
    uint2 size;
    kinds.GetDimensions(size.x, size.y);
    float2 place = s.uv * size - 0.5;
    float2 part = frac(place);
    uint4 each = uint4(round(kinds.GatherRed(smooth, (floor(place) + 1) / size) * 15));
    float4 by = float4((1 - part.x) * part.y, part.x * part.y, part.x * (1 - part.y), (1 - part.x) * (1 - part.y));
    uint kind = 0;
    float most = 0;
    for (uint i = 0; i < 4; i++)
    {
        float share = dot(by, select(each == each[i], 1.0, 0.0));
        if (share > most)
        {
            most = share;
            kind = each[i];
        }
    }
    Grain* grain = frame->grains + kind;
    float strength = saturate((most - 0.5) * 4) * saturate(abs(second * 2 - 1) * 2) * comesIn(m);
    if (grain.turns == TURNS_NOT || strength <= 0)
        return all;

    // What a texture shows of something changes as much from place to place as what is too small for it. The pieces are
    // about so strong that it would be 0.1
    float changes = kinds.SampleLevel(smooth, s.uv, 0).a * MOST_CHANGE;
    float lively = clamp(changes / 0.1, 0.4, 3);
    // As large as it is, or nearly: the triangles of a thing are to agree on it
    float wide = 1 / (s.texelSpread * frame->unitsPerMeter * grain.wide);
    float scale = exp2(round(log2(wide)));
    float2 across = square * scale;
    float level = log2(max(footprint * scale * GRAIN_PLACES, 1e-9));
    float coarse = log2(texel * scale * GRAIN_PLACES);
    // (what is smooth has no deep grain: it would be rough)
    float sharp = rough * rough;
    float deep = min(sqrt(0.5 * sharp * sharp / max(grain.spread[0], 1e-9)), sqrt(lively));
    // (there are no threads as wide as an arm)
    int first = int(ceil(coarse / FINER)) - 1;
    for (int layer = grain.turns == TURNS_STRAIGHT ? min(first, 0) : first; level - layer * FINER < LARGEST; layer--)
    {
        float here = max(level - layer * FINER, 0), before = max(coarse - layer * FINER, 0);
        float weight = strength * (layer == 0 ? 1 : 0.7);
        float4 has = laid(grain, marks, s.uv * across * exp2(-FINER * layer), across * exp2(-FINER * layer), here, before, layer);
        all.lean += weight * deep * has.xy;
        all.bright += weight * lively * 2 * has.z;
        all.rough += weight * has.w;
        all.spread += weight * weight * deep * deep * max(grain.spreadAt(here) - grain.spreadAt(before), 0);
    }
    return all;
}

// How rough it is then: what can be seen is no longer too small for that.
float roughWith(Finer finer, float rough)
{
    float all = rough * rough * rough * rough;
    return clamp(pow(max(all - finer.spread, 0.3 * all), 0.25) + finer.rough * rough, 0.02, 1);
}
