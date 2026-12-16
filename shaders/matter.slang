// Makes two pictures of a surface out of what a game has of it: which way it leans in each place, and what it is like
// there. Where many places become one in a smaller picture, what that loses of how they lean makes it rougher: light goes
// as many ways as before. Most games have no more than its colours: the rest is what shaders/net.slang makes of those.

struct Place
{
    float2 lean;  // right and down
    float spread; // the mean square of that, over all places this one stands for
    float rough;  // the mean fourth power, which adds up as the leaning of tiny mirrors does
    uint like;    // a byte each: how much is metal, how much brighter than the texture, how much is hidden in gaps, how far it looks out
    // For shaders/deepen.slang: how much higher the next place to the right is and the next one down, going by how it leans;
    // and how high this one is, going by something else. A place is 1 wide; but if it is not known how high the heights of a
    // texture are, what they are counted in is not either
    float2 rises;
    float high;
};

struct Job
{
    Place* from;
    Place* to;
    Place* last; // the smallest picture: what is there on average
    uint4* bumps; // blocks of 4 by 4 places, as the card reads them
    uint4* stuff;
    uint2 before; // how large `from` is
    uint2 size;   // and `to`
    int leans;    // numbers of textures, or -1
    int mask;
    int powers;
    uint kind; // how `leans` says it, and what `mask` does
    uint says;
    float rough;    // where the mask is dark
    float polished; // where it is bright, unless `powers` is there
    float metal;
    uint step;
    float least; // the powers that `powers` stands for
    float most;
    int heights;
    uint64_t learned_; // a `Verdict`, then what the network says of each place: two times four halves; or 0
    uint2 wide;        // so many places there are, `MARGIN` of them beyond each edge
    float deep;        // how far it is from the lowest to the highest that `heights` has, as a share of the texture's width
    float holes;       // how much of it is cut out along the texture's alpha: leaves one by one, say
};

// As in shaders/net.slang
typealias Four = float16_t4;

struct Verdict
{
    Four likely[4];
    float16_t metal;
    float16_t light;
    float16_t unused[2];
};

static const uint VERDICT = 64;
static const uint MARGIN = 32;

// So rough is what a game says nothing of
static const float DULL = 0.85;

static const uint STEP_READ = 0;
static const uint STEP_HALVE = 1;
static const uint STEP_GRAIN = 3;

static const uint LEANS_UP = 1;
static const uint LEANS_SIDES = 2;

static const uint SAYS_ALPHA = 0;
static const uint SAYS_ALPHA_LESS = 1;
static const uint SAYS_THROUGH = 3;

[[vk::push_constant]] ConstantBuffer<Job> job;
[[vk::binding(0, 0)]] Texture2D<float4> textures[];

// What a texture has at a place of the picture that is made, whichever size the two are.
float4 read(int number, uint2 at)
{
    Texture2D<float4> t = textures[number];
    uint2 size;
    uint levels;
    t.GetDimensions(0, size.x, size.y, levels);
    uint2 over = size / max(job.size, 1);
    uint level = min(firstbithigh(max(max(over.x, over.y), 1)), levels - 1);
    size = max(size >> level, 1);
    if (all(size == job.size))
        return t.Load(int3(at, level));
    float2 place = (float2(at) + 0.5) / job.size * size - 0.5;
    int2 corner = int2(floor(place));
    float2 part = place - corner;
    float4 all = 0;
    for (uint i = 0; i < 4; i++)
    {
        int2 next = int2(i & 1, i >> 1);
        float2 by = select(next == 1, part, 1 - part);
        all += by.x * by.y * t.Load(int3((corner + next + int2(size)) % int2(size), level));
    }
    return all;
}

uint bytes(float4 parts)
{
    uint4 all = uint4(round(saturate(parts) * 255));
    return all.x | all.y << 8 | all.z << 16 | all.w << 24;
}

float4 parts(uint bytes)
{
    return float4(bytes & 0xff, bytes >> 8 & 0xff, bytes >> 16 & 0xff, bytes >> 24) / 255;
}

// What the network says of a place of the picture that is made, whichever size the two are.
void learned(uint2 at, out float4 first, out float4 second)
{
    Four* each = (Four*)(job.learned_ + VERDICT);
    float2 from = (float2(at) + 0.5) / job.size * (job.wide - 2 * MARGIN) - 0.5 + MARGIN;
    uint2 corner = uint2(from);
    float2 part = from - corner;
    first = 0;
    second = 0;
    for (uint i = 0; i < 4; i++)
    {
        uint2 next = uint2(i & 1, i >> 1);
        float2 both = select(next == 1, part, 1 - part);
        float by = both.x * both.y;
        uint place = ((corner.y + next.y) * job.wide.x + corner.x + next.x) * 2;
        if (by > 0)
        {
            first += by * each[place];
            second += by * each[place + 1];
        }
    }
}

// So many kinds of material there are, and for every 4 by 4 places the network says how likely each is.
static const uint KINDS = 16;
static const uint CELL = 4;

// What nobody sees in a flat picture of grass or moss, nor in a scan of it: it is all blades that stand up, and lean
// as much as 2 to 1 and more. Few of them face the sky, and those are deep in between. Earth and snow are crumbs too
// small to be seen, which lean by some 30 degrees.
static const uint EARTH = 10;
static const uint PLANTS = 11;
static const uint SNOW = 15;
static const float CRUMBS = 0.3;
static const float BLADES = 1;
static const float IN_GAPS = 0.75;

// How likely each kind is for some of it, as logarithms that do not add up to anything.
void likelyAt(uint2 cell, float share, inout float4 likely[KINDS / 4])
{
    Four* first = (Four*)job.stuff + (cell.y * (job.wide.x / CELL) + cell.x) * (KINDS / 4);
    float4 says[KINDS / 4];
    float all = 0;
    for (uint k = 0; k < KINDS / 4; k++)
    {
        says[k] = float4(first[k]);
        all += dot(exp(min(says[k], 60)), 1);
    }
    for (uint k = 0; k < KINDS / 4; k++)
        likely[k] += max(says[k] - log(all), -7) * share;
}

// How much is hidden in gaps there; and what smaller ones than can be seen make of it leaning, squared.
float2 gapsAt(uint2 at)
{
    Verdict* verdict = (Verdict*)job.learned_;
    float2 from = (float2(at) + 0.5) / job.size * (job.wide - 2 * MARGIN) / CELL - 0.5 + MARGIN / CELL;
    uint2 corner = uint2(from);
    float2 part = from - corner;
    float4 likely[KINDS / 4];
    for (uint k = 0; k < KINDS / 4; k++)
        likely[k] = float4(verdict->likely[k]);
    for (uint i = 0; i < 4; i++)
    {
        uint2 next = uint2(i & 1, i >> 1);
        float2 by = select(next == 1, part, 1 - part);
        likelyAt(corner + next, by.x * by.y, likely);
    }
    float most = -1e9;
    for (uint k = 0; k < KINDS; k++)
        most = max(most, likely[k / 4][k % 4]);
    float all = 0;
    for (uint k = 0; k < KINDS / 4; k++)
    {
        likely[k] = exp(likely[k] - most);
        all += dot(likely[k], 1);
    }
    float blades = likely[PLANTS / 4][PLANTS % 4] / all * (1 - job.holes);
    float crumbs = (likely[EARTH / 4][EARTH % 4] + likely[SNOW / 4][SNOW % 4]) / all;
    return float2(blades * IN_GAPS, blades * BLADES + crumbs * CRUMBS);
}

// How high it is there by the texture of heights, in places.
float highAt(int2 at)
{
    int2 size = int2(job.size);
    return read(job.heights, uint2((at + size) % size)).r * job.deep * sqrt(float(job.size.x) * job.size.y);
}

// How much higher it is a place further on, where it leans like this.
float2 risesWhere(float2 lean)
{
    return -lean / sqrt(max(1 - dot(lean, lean), 0.04));
}

Place look(uint2 at)
{
    Place place;
    place.lean = 0;
    place.rises = 0;
    place.high = 0;
    float outwards = 1;
    if (job.heights >= 0)
    {
        int2 here = int2(at);
        place.high = highAt(here);
        place.rises = 0.5 * float2(highAt(here + int2(1, 0)) - highAt(here - int2(1, 0)),
            highAt(here + int2(0, 1)) - highAt(here - int2(0, 1)));
        place.lean = -place.rises / sqrt(1 + dot(place.rises, place.rises));
    }
    if (job.leans >= 0)
    {
        float3 says = read(job.leans, at).rgb;
        float3 normal = says * 2 - 1;
        if (job.kind == LEANS_UP)
            normal.y = -normal.y;
        if (job.kind == LEANS_SIDES)
            // (each a share of the light that comes from that side, which a surface that leans there gets more of)
            normal = says.x * float3(sqrt(2.0 / 3), 0, sqrt(1.0 / 3))
                + says.y * float3(-sqrt(1.0 / 6), sqrt(0.5), sqrt(1.0 / 3))
                + says.z * float3(-sqrt(1.0 / 6), -sqrt(0.5), sqrt(1.0 / 3));
        outwards = normal.z;
        normal.z = max(normal.z, 0.05);
        place.lean = normalize(normal).xy;
        place.rises = risesWhere(place.lean);
    }
    place.spread = dot(place.lean, place.lean);
    float polish = 1;
    float2 gaps = 0;
    if (job.mask >= 0)
    {
        float4 says = read(job.mask, at);
        if (job.says == SAYS_THROUGH)
        {
            // (nothing at all is there, or nothing shows through: as in specter-core's glass.rs)
            gaps.x = 1 - smoothstep(0, 0.06, says.a);
            says.a = smoothstep(0.84, 0.96, says.a);
        }
        polish = saturate(job.says == SAYS_ALPHA || job.says == SAYS_THROUGH ? says.a : job.says == SAYS_ALPHA_LESS ? 1 - says.a
            : dot(says.rgb, float3(0.2126, 0.7152, 0.0722)));
    }
    float polished = job.polished;
    if (job.powers >= 0)
        polished = min(pow(2 / (lerp(job.least, job.most, read(job.powers, at).r) + 2), 0.25), job.rough);
    float rough = lerp(job.rough, polished, polish), metal = job.metal, lift = 1;
    if (job.learned_ != 0)
    {
        float4 first, second;
        learned(at, first, second);
        Verdict* verdict = (Verdict*)job.learned_;
        if (job.leans < 0 && job.heights < 0)
        {
            place.lean = tanh(first.xy);
            place.lean *= min(0.95 / max(length(place.lean), 1e-3), 1);
            place.spread = dot(place.lean, place.lean);
            place.rises = risesWhere(place.lean);
        }
        if (job.heights < 0)
            place.high = second.x;
        // Where a game says that something is polished, it counts as much as what the picture looks like
        float says = saturate((1 - rough / DULL) * 4) * 0.5;
        rough = exp(lerp(-log(1 + exp(-first.z)), log(max(rough, 0.02)), says));
        metal = max(metal, 1 / (1 + exp(-first.w - verdict->metal)));
        lift = exp(verdict->light - second.y);
        gaps = gapsAt(at) * (1 - saturate(metal));
    }
    rough *= rough;
    place.rough = rough * rough + gaps.y;
    place.like = bytes(float4(metal, lift * (32.0 / 63), gaps.x, outwards));
    return place;
}

Place halve(uint2 at)
{
    Place all = {};
    float4 like = 0;
    for (uint i = 0; i < 4; i++)
    {
        uint2 from = min(at * 2 + uint2(i & 1, i >> 1), job.before - 1);
        Place one = job.from[from.y * job.before.x + from.x];
        all.lean += one.lean / 4;
        all.spread += one.spread / 4;
        all.rough += one.rough / 4;
        all.rises += one.rises / 4;
        all.high += one.high / 4;
        like += parts(one.like) / 4;
    }
    all.like = bytes(like);
    return all;
}

// Sixteen numbers from `least` to `most` as two of those and three bits each.
uint2 eighths(float values[16], int least, int most)
{
    // (two ends and six steps between, the first end being the higher one)
    uint2 all = uint2(uint(most) & 0xff | (uint(least) & 0xff) << 8, 0);
    if (most == least)
        return all;
    for (uint i = 0; i < 16; i++)
    {
        uint down = uint(clamp(round((most - values[i]) / (most - least) * 7), 0, 7));
        uint pick = down == 0 ? 0 : down == 7 ? 1 : down + 1;
        uint at = 16 + i * 3;
        if (at < 32)
            all.x |= pick << at;
        if (at >= 32)
            all.y |= pick << (at - 32);
        else if (at > 29)
            all.y |= pick >> (32 - at);
    }
    return all;
}

uint2 block(float values[16], float by, int lowest)
{
    float least = 1, most = -1;
    for (uint i = 0; i < 16; i++)
    {
        least = min(least, values[i]);
        most = max(most, values[i]);
        values[i] *= by;
    }
    return eighths(values, max(int(round(least * by)), lowest), min(int(round(most * by)), int(by)));
}

// Three numbers for each of sixteen places, as two colours and two bits each.
uint2 colors(float3 values[16])
{
    float3 least = 1, most = 0, middle = 0;
    for (uint i = 0; i < 16; i++)
    {
        least = min(least, values[i]);
        most = max(most, values[i]);
        middle += values[i] / 16;
    }
    // (what gets less where the one that changes most gets more goes the other way)
    float3 range = most - least;
    uint leads = range.x >= range.y && range.x >= range.z ? 0 : range.y >= range.z ? 1 : 2;
    float3 together = 0;
    for (uint i = 0; i < 16; i++)
        together += (values[i][leads] - middle[leads]) * (values[i] - middle);
    float3 low = select(together < 0, most, least);
    most = select(together < 0, least, most);
    least = low;
    float3 steps = float3(31, 63, 31);
    uint3 a = uint3(round(least * steps)), b = uint3(round(most * steps));
    uint2 all = uint2(a.x << 11 | a.y << 5 | a.z | (b.x << 11 | b.y << 5 | b.z) << 16, 0);
    float3 way = b / steps - a / steps;
    float far = dot(way, way);
    if (far == 0)
        return all;
    for (uint i = 0; i < 16; i++)
    {
        uint along = uint(clamp(round(dot(values[i] - a / steps, way) / far * 3), 0, 3));
        uint pick = along == 0 ? 0 : along == 3 ? 1 : along + 1;
        all.y |= pick << i * 2;
    }
    return all;
}

// Its brightness, as a logarithm, hardly ever changes by more from one place to the next; see shaders/grain.slang
static const float MOST_CHANGE = 0.5;

float brightAt(int2 at)
{
    int2 size = int2(job.size);
    return log(dot(read(job.mask, uint2((at + 2 * size) % size)).rgb, float3(0.2126, 0.7152, 0.0722)) + 0.05);
}

// Which way its brightness changes there, with twice the angle, so that up and down are the same; and how much it does,
// squared and not.
float4 changes(int2 at)
{
    float2 by = float2(brightAt(at + int2(1, 0)), brightAt(at + int2(0, 1))) - brightAt(at);
    float all = dot(by, by);
    return float4(by.x * by.x - by.y * by.y, 2 * by.x * by.y, all, sqrt(all));
}

// What each part of a texture is made of, which way what is drawn there runs, and how much its brightness changes: for
// shaders/grain.slang, which adds what is too small for the texture. Here `bumps` is where that goes, `stuff` is where the
// network's kinds are, and `mask` the texture's colours.
void grain(uint2 at)
{
    uint2 cells = job.size / CELL;
    if (any(at >= cells))
        return;
    Verdict* verdict = (Verdict*)job.learned_;
    float4 likely[KINDS / 4];
    for (uint k = 0; k < KINDS / 4; k++)
        likely[k] = float4(verdict->likely[k]);
    // (what those around it are counts too: a surface is hardly ever another one for so few places)
    for (uint i = 0; i < 9; i++)
        likelyAt(at + MARGIN / CELL + uint2(i % 3, i / 3) - 1, 1.0 / 9, likely);
    uint kind = 0;
    float most = -1e9;
    for (uint k = 0; k < KINDS; k++)
    {
        if (likely[k / 4][k % 4] > most)
        {
            most = likely[k / 4][k % 4];
            kind = k;
        }
    }
    // Where nothing much is drawn, what there is all over the texture counts
    float4 runs = 0, over = 0;
    for (int i = 0; i < 100; i++)
        runs += changes(int2(at * CELL) + int2(i % 10, i / 10) * 2 - 8) / 100;
    for (uint i = 0; i < 64; i++)
        over += changes(int2((float2(i % 8, i / 8) + 0.5) / 8 * job.size)) / 64;
    over = runs + 0.25 * over;
    // (what is drawn runs across the way it changes)
    float2 twice = -over.xy / max(over.z, 1e-7);
    ((uint*)job.bumps)[at.y * cells.x + at.x] = bytes(float4(kind / 15.0, twice * 0.5 + 0.5, runs.w / MOST_CHANGE));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 at = id.xy;
    if (job.step <= STEP_HALVE)
    {
        if (all(at < job.size))
            job.to[at.y * job.size.x + at.x] = job.step == STEP_READ ? look(at) : halve(at);
        return;
    }
    if (job.step == STEP_GRAIN)
    {
        grain(at);
        return;
    }
    uint2 across = (job.before + 3) / 4;
    if (any(at >= across))
        return;
    // A picture that looks to one side on the whole, or hardly out, says something else (as in shaders/deepen.slang)
    Place whole = *job.last;
    bool flat = length(whole.lean) > 0.5 || parts(whole.like).w < 0.35;
    float right[16], down[16], rough[16];
    float3 like[16];
    for (uint i = 0; i < 16; i++)
    {
        uint2 from = min(at * 4 + uint2(i % 4, i / 4), job.before - 1);
        Place one = job.from[from.y * job.before.x + from.x];
        float lost = flat ? 0 : max(one.spread - dot(one.lean, one.lean), 0);
        right[i] = flat ? 0 : one.lean.x;
        down[i] = flat ? 0 : one.lean.y;
        rough[i] = clamp(pow(one.rough + lost, 0.25), 0.02, 1);
        like[i] = parts(one.like).xyz;
    }
    uint number = at.y * across.x + at.x;
    if (job.leans >= 0 || job.heights >= 0 || job.learned_ != 0)
        job.bumps[number] = uint4(block(right, 127, -127), block(down, 127, -127));
    job.stuff[number] = uint4(block(rough, 255, 0), colors(like));
}
