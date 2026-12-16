// Runs a small network over a picture: numbers for each place, in layers made one out of the other. What each step does
// is said by tools/matter/net.py, which it was taught with; what it learned is in the weights. There are always four
// numbers more, and threads beside each other read what lies beside each other: that is what makes it fast.

import blocks;

struct Job
{
    // Where they are: pointers to halves, which a push constant may not hold everywhere
    uint64_t from_;  // the layer it looks at: all numbers of a place, then those of the next
    uint64_t other_; // one more that is added
    uint64_t to_;
    uint64_t weights_;
    uint2 before; // how large `from` is
    uint2 size;   // and `to`
    uint into;    // how many numbers `from` has for each place
    uint outof;   // and `to`
    uint step;
    uint flags;
    // For READ: so large the picture is without its margin, which shows what is on the other side of it
    uint2 inner;
    int texture;
    int leans; // the one that says how it leans, or -1; and how that does
    uint kind;
    uint linear; // 1 where the texture's colours come as light: what was learned is told as they are stored
    uint places; // so many beside each other are worked on by a group
    uint first;  // the row of groups to begin with
    // For READ and DRAW: where in the texture the piece that is worked on begins, if that is not all of it: hints[0].xy
    // For JUDGE: what else speaks for each kind, as halves. `flags` are two more: how much of it lets through what is
    // behind it, and how much has holes
    uint4 hints[2];
};

static const uint READ = 0;    // a texture, and the way it leans where that is known
static const uint CLOSE = 1;   // 3 by 3 places
static const uint AROUND = 2;  // 7 by 7 places, each number by itself
static const uint MIX = 3;     // all numbers of a place, by way of three times as many
static const uint POINT = 4;   // the same, straight
static const uint SMALLER = 5; // 2 by 2 places to one
static const uint LARGER = 6;  // between the places of one that is half as large
static const uint WHOLE = 7;   // one answer for all of it
static const uint JUDGE = 8;   // what it is, going by all answers and what else is known: `Verdict`

static const uint INNER = 11;  // in each row, the mean of each number and of its square

// For textures that are drawn finer than they are, by what tools/matter/finer.py says:
static const uint DRAW = 9;     // what is said of each place becomes 4 by 4 of them, packed; and half as fine, not packed yet
static const uint PACK = 10;   // the rest of the levels: the second from those halves, and then as the texture has them

static const uint ONLY_MORE = 1; // what is below 0 becomes 0
static const uint ADDS = 2;      // `other` is added

static const uint HAS_HOLES = 4; // for READ: the texture's alpha says how solid it is
static const uint BY_CHANCE = 8; // and the last number of each place is any from 0 to 1
static const uint HEIGHTS = 16;  // for DRAW and PACK: alpha becomes how high each place is, and not what the texture's is

static const uint LEANS_UP = 1;
static const uint LEANS_SIDES = 2;

[[vk::push_constant]] ConstantBuffer<Job> job;
typealias Four = float16_t4;
typealias Fours = float16_t4*;
[[vk::binding(0, 0)]] Texture2D<float4> textures[];

static const uint THREADS = 64;
// So many places round a texture are seen again on its other side
static const uint MARGIN = 32;
groupshared Four near[768];
groupshared Four between[960];

Four ended(float4 value)
{
    return Four((job.flags & ONLY_MORE) != 0 ? max(value, 0) : value);
}

uint placeOf(uint2 place, uint2 size, uint fours)
{
    return (place.y * size.x + place.x) * fours;
}

// Beyond the edge there is nothing: 0.
Four at(int2 place, uint four)
{
    if (any(place < 0) || any(place >= int2(job.before)))
        return Four(0);
    return Fours(job.from_)[placeOf(place, job.before, job.into / 4) + four];
}

// What four numbers of a layer bring to four of the next. The weights of one number for all of the next lie together.
float4 brought(Fours weights, Four numbers, uint wide)
{
    return float4(weights[0] * numbers.x + weights[wide] * numbers.y + weights[2 * wide] * numbers.z
        + weights[3 * wide] * numbers.w);
}

float3 stored(float3 light)
{
    return select(light < 0.0031308, 12.92 * light, 1.055 * pow(max(light, 1e-6), 1 / 2.4) - 0.055);
}

// What a texture has at a place of the picture, which it fills again and again, whichever size the two are.
float4 shown(int number, int2 place, bool linear)
{
    Texture2D<float4> t = textures[number];
    uint2 size;
    uint levels;
    t.GetDimensions(0, size.x, size.y, levels);
    uint2 over = size / max(job.inner, 1);
    uint level = min(firstbithigh(max(max(over.x, over.y), 1)), levels - 1);
    size = max(size >> level, 1);
    float2 from = (float2(place) + 0.5) / job.inner * size - 0.5;
    int2 corner = int2(floor(from));
    float2 part = from - corner;
    float4 all = 0;
    for (uint i = 0; i < 4; i++)
    {
        int2 next = int2(i & 1, i >> 1);
        float2 by = select(next == 1, part, 1 - part);
        // (what is left of a number below 0 is anyone's guess; the margin is never more than one such picture)
        uint2 texel = uint2(corner + next + 2 * int2(size)) % size;
        float4 has = t.Load(int3(texel, level));
        all += by.x * by.y * float4(linear ? stored(has.rgb) : has.rgb, has.a);
    }
    return all;
}

// A number from 0 to 1 for each texel, always the same.
float chance(uint2 at)
{
    uint n = at.x * 0x9e3779b1 ^ (at.y + 0x7f4a7c15) * 0x85ebca77;
    n = (n ^ n >> 15) * 0x2c1b3c6d;
    n = (n ^ n >> 12) * 0x297a2d39;
    return float((n ^ n >> 15) >> 8) / 16777216.0;
}

void read(uint2 place)
{
    if (any(place >= job.size))
        return;
    int2 inside = int2(place) - int(MARGIN) + int2(job.hints[0].xy);
    float4 color = saturate(shown(job.texture, inside, job.linear != 0));
    float2 lean = 0;
    if (job.leans >= 0)
    {
        float3 says = shown(job.leans, inside, false).rgb;
        float3 normal = says * 2 - 1;
        if (job.kind == LEANS_UP)
            normal.y = -normal.y;
        if (job.kind == LEANS_SIDES)
            normal = says.x * float3(sqrt(2.0 / 3), 0, sqrt(1.0 / 3))
                + says.y * float3(-sqrt(1.0 / 6), sqrt(0.5), sqrt(1.0 / 3))
                + says.z * float3(-sqrt(1.0 / 6), -sqrt(0.5), sqrt(1.0 / 3));
        normal.z = max(normal.z, 0.05);
        lean = normalize(normal).xy;
    }
    Fours to = Fours(job.to_) + placeOf(place, job.size, 2);
    float solid = (job.flags & HAS_HOLES) != 0 ? color.a : 1;
    to[0] = Four(float4(color.rgb * 2 - 1, lean.x));
    float any = (job.flags & BY_CHANCE) != 0 ? chance(uint2(inside + 2 * int2(job.inner)) % job.inner) * 2 - 1 : 0;
    to[1] = Four(float4(lean.y, job.leans >= 0 ? 1 : 0, solid * 2 - 1, any));
}

// How finer.py was taught: 4 by 4 places for each one, of which it says by how much they are brighter than what lies
// between the texture's own, and how high they are, counted in how wide they are.
static const uint FINER = 4;
static const float LOUD = 0.2;
// Of the heights only what no texel can have is kept: how far each place is from what lies between the texels' own means.
// The highest and the lowest are so far from that; shaders/scene.slang has this too
static const float HIGHEST = 2;

float3 lit(float3 stored)
{
    return select(stored < 0.04045, stored / 12.92, pow((stored + 0.055) / 1.055, 2.4));
}

// The texture itself, which starts again beyond its edge.
float4 own(int2 at)
{
    float4 has = textures[job.texture].Load(int3(uint2(at + int2(job.inner)) % job.inner, 0));
    return saturate(float4(job.linear != 0 ? stored(has.rgb) : has.rgb, has.a));
}

void draw(uint2 place)
{
    if (any(place >= job.size))
        return;
    Fours said = Fours(job.from_);
    int2 where = int2(place + job.hints[0].xy);
    float4 near[9];
    float high[9];
    for (uint i = 0; i < 9; i++)
    {
        int2 beside = int2(i % 3, i / 3) - 1;
        near[i] = own(where + beside);
        Fours there = said + placeOf(uint2(int2(place + MARGIN) + beside), job.before, FINER * FINER);
        high[i] = 0;
        for (uint n = 0; n < FINER * FINER; n++)
            high[i] += float(there[n].w) / (FINER * FINER);
    }
    said = said + placeOf(place + MARGIN, job.before, FINER * FINER);
    float3 drawn[16];
    float rest[16];
    float4 halves[4];
    for (uint i = 0; i < 4; i++)
        halves[i] = 0;
    for (uint i = 0; i < 16; i++)
    {
        uint2 part = uint2(i % 4, i / 4);
        float2 off = (float2(part) + 0.5) / FINER - 0.5;
        int2 to = select(off < 0, -1, 1);
        uint across = 4 + to.x, down = 4 + to.y * 3, both = down + to.x;
        float4 color = lerp(lerp(near[4], near[across], abs(off.x)), lerp(near[down], near[both], abs(off.x)), abs(off.y));
        float even = lerp(lerp(high[4], high[across], abs(off.x)), lerp(high[down], high[both], abs(off.x)), abs(off.y));
        float4 more = said[i];
        drawn[i] = saturate(color.rgb + LOUD * more.rgb);
        rest[i] = (job.flags & HEIGHTS) != 0 ? saturate(0.5 + (more.w - even) / (2 * HIGHEST)) : color.a;
        halves[part.y / 2 * 2 + part.x / 2] += float4(lit(drawn[i]), rest[i]) / 4;
    }
    if (job.to_ != 0)
        ((uint4*)job.to_)[placeOf(uint2(where), job.inner, 1)] = uint4(block(rest, 255, 0), colors(drawn));
    for (uint i = 0; i < 4; i++)
        Fours(job.other_)[placeOf(uint2(where) * 2 + uint2(i % 2, i / 2), job.inner * 2, 1)]
            = Four(float4(stored(halves[i].rgb), halves[i].a));
}

// Here `kind` is which level it is, `before` how large that is, and `size` how many blocks it has.
void pack(uint2 place)
{
    if (any(place >= job.size))
        return;
    float3 drawn[16];
    float rest[16];
    Texture2D<float4> t = textures[job.texture];
    uint2 size;
    uint levels;
    t.GetDimensions(0, size.x, size.y, levels);
    uint wanted = max(job.kind, 2) - 2, level = min(wanted, levels - 1), by = min(1u << (wanted - level), 8);
    size = max(size >> level, 1);
    for (uint i = 0; i < 16; i++)
    {
        uint2 at = min(place * 4 + uint2(i % 4, i / 4), job.before - 1);
        float4 has = 0;
        if (job.kind < 2)
            has = Fours(job.other_)[placeOf(at, job.before, 1)];
        else
        {
            // (a texture without its smaller levels gets them here)
            for (uint n = 0; n < by * by; n++)
            {
                float2 spot = (float2(at) + (float2(n % by, n / by) + 0.5) / by) / job.before;
                has += t.Load(int3(min(uint2(spot * size), size - 1), level)) / (by * by);
            }
            has = saturate(float4(job.linear != 0 ? stored(has.rgb) : has.rgb, (job.flags & HEIGHTS) != 0 ? 0.5 : has.a));
        }
        drawn[i] = has.rgb;
        rest[i] = has.a;
    }
    ((uint4*)job.to_)[placeOf(place, job.size, 1)] = uint4(block(rest, 255, 0), colors(drawn));
}

// The weights of each number come one place after the other.
void close(uint2 group, uint thread)
{
    uint into = job.into / 4, outof = job.outof / 4, wide = job.places + 2;
    int2 first = int2(group.x * job.places, group.y);
    for (uint i = thread; i < wide * 3 * into; i += THREADS)
    {
        uint place = i / into;
        near[i] = at(first + int2(place % wide, place / wide) - 1, i % into);
    }
    GroupMemoryBarrierWithGroupSync();
    Fours weights = Fours(job.weights_);
    for (uint i = thread; i < job.places * outof; i += THREADS)
    {
        uint number = i % outof, along = i / outof;
        uint2 place = uint2(first) + uint2(along, 0);
        if (place.x >= job.size.x)
            return;
        float4 sum = weights[job.into * 9 * outof + number];
        for (uint by = 0; by < 9; by++)
        {
            uint from = (by / 3 * wide + by % 3 + along) * into;
            for (uint n = 0; n < into; n++)
                sum += brought(weights + ((by * into + n) * job.outof + number), near[from + n], outof);
        }
        Fours(job.to_)[placeOf(place, job.size, outof) + number] = ended(sum);
    }
}

void around(uint2 group, uint thread)
{
    uint into = job.into / 4;
    Fours weights = Fours(job.weights_), from = Fours(job.from_);
    for (uint i = thread; i < job.places * into; i += THREADS)
    {
        uint number = i % into;
        int2 place = int2(group.x * job.places + i / into, group.y);
        if (place.x >= int(job.size.x))
            return;
        float4 sum = weights[49 * into + number];
        int2 first = max(place - 3, 0), last = min(place + 3, int2(job.before) - 1);
        for (int y = first.y; y <= last.y; y++)
            for (int x = first.x; x <= last.x; x++)
                sum += float4(from[placeOf(uint2(x, y), job.before, into) + number]
                    * weights[((y - place.y + 3) * 7 + x - place.x + 3) * into + number]);
        Fours(job.to_)[placeOf(place, job.size, into) + number] = Four(sum);
    }
}

// The numbers of all places the group works on
void take(uint2 group, uint thread)
{
    uint into = job.into / 4;
    for (uint i = thread; i < job.places * into; i += THREADS)
        near[i] = at(int2(group.x * job.places + i / into, group.y), i % into);
    GroupMemoryBarrierWithGroupSync();
}

void mix(uint2 group, uint thread)
{
    take(group, thread);
    uint into = job.into / 4, more = into * 3;
    Fours weights = Fours(job.weights_);
    for (uint i = thread; i < job.places * more; i += THREADS)
    {
        uint number = i % more, from = i / more * into;
        float4 sum = weights[job.into * more + number];
        for (uint n = 0; n < into; n++)
            sum += brought(weights + (n * 4 * more + number), near[from + n], more);
        between[i] = Four(max(sum, 0));
    }
    GroupMemoryBarrierWithGroupSync();
    weights = weights + (job.into + 1) * more;
    for (uint i = thread; i < job.places * into; i += THREADS)
    {
        uint number = i % into, from = i / into * more;
        uint2 place = uint2(group.x * job.places + i / into, group.y);
        if (place.x >= job.size.x)
            return;
        float4 sum = weights[job.into * 3 * into + number];
        for (uint n = 0; n < more; n++)
            sum += brought(weights + (n * 4 * into + number), between[from + n], into);
        uint to = placeOf(place, job.size, into) + number;
        Fours(job.to_)[to] = Four(Fours(job.other_)[to] + sum);
    }
}

void point(uint2 group, uint thread)
{
    take(group, thread);
    uint into = job.into / 4, outof = job.outof / 4;
    Fours weights = Fours(job.weights_);
    for (uint i = thread; i < job.places * outof; i += THREADS)
    {
        uint number = i % outof, from = i / outof * into;
        uint2 place = uint2(group.x * job.places + i / outof, group.y);
        if (place.x >= job.size.x)
            return;
        float4 sum = weights[job.into * outof + number];
        for (uint n = 0; n < into; n++)
            sum += brought(weights + (n * 4 * outof + number), near[from + n], outof);
        uint to = placeOf(place, job.size, outof) + number;
        if ((job.flags & ADDS) != 0)
            sum += Fours(job.other_)[to];
        Fours(job.to_)[to] = ended(sum);
    }
}

void smaller(uint2 group, uint thread)
{
    uint into = job.into / 4, outof = job.outof / 4;
    for (uint i = thread; i < job.places * job.into; i += THREADS)
    {
        uint corner = i / into;
        uint2 place = uint2(group.x * job.places + corner / 4, group.y) * 2;
        near[i] = at(int2(place + uint2(corner & 1, corner >> 1 & 1)), i % into);
    }
    GroupMemoryBarrierWithGroupSync();
    Fours weights = Fours(job.weights_);
    for (uint i = thread; i < job.places * outof; i += THREADS)
    {
        uint number = i % outof, from = i / outof * job.into;
        uint2 place = uint2(group.x * job.places + i / outof, group.y);
        if (place.x >= job.size.x)
            return;
        float4 sum = weights[4 * job.into * outof + number];
        for (uint n = 0; n < job.into; n++)
            sum += brought(weights + (n * 4 * outof + number), near[from + n], outof);
        Fours(job.to_)[placeOf(place, job.size, outof) + number] = Four(sum);
    }
}

void larger(uint2 group, uint thread)
{
    uint outof = job.outof / 4;
    for (uint i = thread; i < job.places * outof; i += THREADS)
    {
        uint number = i % outof;
        uint2 place = uint2(group.x * job.places + i / outof, group.y);
        if (place.x >= job.size.x)
            return;
        int2 close = int2(place / 2), far = close + select((place & 1) == 0, -1, 1);
        far = clamp(far, 0, int2(job.before) - 1);
        float4 sum = 0.5625 * at(close, number) + 0.0625 * at(far, number)
            + 0.1875 * (float4(at(int2(far.x, close.y), number)) + at(int2(close.x, far.y), number));
        uint to = placeOf(place, job.size, outof) + number;
        Fours(job.to_)[to] = Four(Fours(job.other_)[to] + sum);
    }
}

groupshared float share[THREADS];
groupshared float most;

// What is seen where it matters most, and everywhere on average; and what that says of all of it.
void whole(uint thread)
{
    uint into = job.into / 4, places = job.before.x * job.before.y;
    Fours weights = Fours(job.weights_), from = Fours(job.from_);
    // (how much each place matters, of which there may be many)
    float16_t* matters = (float16_t*)(job.other_);
    float mine = -1e9;
    for (uint place = thread; place < places; place += THREADS)
    {
        float sum = weights[into].x;
        for (uint n = 0; n < into; n++)
            sum += dot(float4(from[place * into + n]), float4(weights[n]));
        matters[place] = float16_t(sum);
        mine = max(mine, sum);
    }
    share[thread] = mine;
    GroupMemoryBarrierWithGroupSync();
    if (thread == 0)
    {
        float all = share[0];
        for (uint i = 1; i < THREADS; i++)
            all = max(all, share[i]);
        most = all;
    }
    GroupMemoryBarrierWithGroupSync();
    AllMemoryBarrierWithGroupSync();
    float sum = 0;
    for (uint place = thread; place < places; place += THREADS)
        sum += exp(float(matters[place]) - most);
    share[thread] = sum;
    GroupMemoryBarrierWithGroupSync();
    float all = 0;
    for (uint i = 0; i < THREADS; i++)
        all += share[i];
    for (uint n = thread; n < into; n += THREADS)
    {
        float4 picked = 0, mean = 0;
        for (uint place = 0; place < places; place++)
        {
            float4 value = from[place * into + n];
            picked += value * exp(float(matters[place]) - most);
            mean += value;
        }
        near[n] = Four(picked / all);
        near[into + n] = Four(mean / places);
    }
    GroupMemoryBarrierWithGroupSync();
    static const uint HIDDEN = 256 / 4;
    weights = weights + (into + 1);
    for (uint i = thread; i < HIDDEN; i += THREADS)
    {
        float4 value = weights[HIDDEN * job.into * 2 + i];
        for (uint n = 0; n < into * 2; n++)
            value += brought(weights + (n * 4 * HIDDEN + i), near[n], HIDDEN);
        between[i] = Four(max(value, 0));
    }
    GroupMemoryBarrierWithGroupSync();
    weights = weights + (HIDDEN * job.into * 2 + HIDDEN);
    uint outof = job.outof / 4;
    if (thread < outof)
    {
        float4 value = weights[outof * HIDDEN * 4 + thread];
        for (uint n = 0; n < HIDDEN; n++)
            value += brought(weights + (n * 4 * outof + thread), between[n], outof);
        Fours(job.to_)[thread] = Four(value);
    }
}

// Where everything lies that is said of a texture: `to`. As in shaders/matter.slang.
struct Verdict
{
    Four likely[4]; // the logarithm of how likely it is each of the kinds
    float16_t metal; // what is added to how likely a place is metal (as what `sigmoid` is taken of)
    float16_t light; // how much light was painted in on average, as a logarithm
    float16_t brighter; // so many times brighter it is than its texture, which is darker than anything real of its kind
    float16_t unused;
};

static const uint KINDS = 16;
// So many numbers are behind the kinds of each part: they speak for themselves, by how much there is of each on average and
// how much that changes
static const uint PARTS = 96;

// Four numbers of a row, of which there are fewer than threads.
void inner(uint row, uint thread)
{
    uint into = job.into / 4;
    if (thread >= into || row >= job.size.y)
        return;
    Fours from = Fours(job.from_) + placeOf(uint2(0, row), job.size, into);
    float4 mean = 0, square = 0;
    for (uint x = 0; x < job.size.x; x++)
    {
        float4 has = from[x * into + thread];
        mean += has;
        square += has * has;
    }
    float4* to = (float4*)(job.to_) + (row * into + thread) * 2;
    to[0] = mean / job.size.x;
    to[1] = square / job.size.x;
}

// What else is gathered of all places: how much of it is metal, how rough it is, the square of that, and the light
static const uint ROWS = KINDS / 4 + 3;

float odds(float part)
{
    part = clamp(part, 0.002, 0.998);
    return log(part / (1 - part));
}

// How solid the texture is in a place of a picture `some` places wide and high that shows it once.
float solidAt(float2 place, uint some)
{
    // (where it has neither holes nor lets anything through its alpha says something else)
    if (job.flags == 0)
        return 1;
    Texture2D<float4> t = textures[job.texture];
    uint2 size;
    uint levels;
    t.GetDimensions(0, size.x, size.y, levels);
    uint over = max(max(size.x, size.y) / some, 1);
    uint level = min(firstbithigh(over), levels - 1);
    size = max(size >> level, 1);
    return t.Load(int3(min(uint2(place * size), size - 1), level)).a;
}

// What a texture has in a place, going by `some` of them across it.
float4 colorsAt(float2 place, uint some)
{
    Texture2D<float4> t = textures[job.texture];
    uint2 size;
    uint levels;
    t.GetDimensions(0, size.x, size.y, levels);
    uint level = min(firstbithigh(max(max(size.x, size.y) / some, 1)), levels - 1);
    size = max(size >> level, 1);
    return t.Load(int3(min(uint2(place * size), size - 1), level));
}

// So much light the darkest things of each kind give back: nine of ten scans of real ones are brighter. Games have textures
// of wood that give back a tenth of that, for lamps that shine as much brighter as it takes. (Glass and fluids may be black,
// and what is painted may be nearly so.)
static const float DARKEST[KINDS] = { 0.06, 0.045, 0.042, 0.058, 0.079, 0.04, 0.08, 0.005, 0.02, 0.013, 0.09, 0.067, 0.04, 0.06,
    0.005, 0.2 };
static const float MOST_BRIGHTER = 16;

// `from`: the answers for each place, `other`: the kinds of every 4 by 4 of them, right behind those of all.
void judge(uint thread)
{
    Fours each = Fours(job.from_), kinds = Fours(job.other_);
    uint2 few = job.inner / 4, across = job.size / 4;
    float4 sums[ROWS];
    for (uint i = 0; i < ROWS; i++)
        sums[i] = 0;
    for (uint i = thread; i < few.x * few.y; i += THREADS)
    {
        uint from = placeOf(uint2(i % few.x, i / few.x) + MARGIN / 4, across, KINDS / 4);
        float4 has[KINDS / 4];
        float top = -1e9, all = 0;
        for (uint k = 0; k < KINDS / 4; k++)
        {
            has[k] = kinds[from + k];
            top = max(top, max(max(has[k].x, has[k].y), max(has[k].z, has[k].w)));
        }
        for (uint k = 0; k < KINDS / 4; k++)
        {
            has[k] = exp(has[k] - top);
            all += dot(has[k], 1);
        }
        // (a place counts by as much as it is there)
        float counts = max(solidAt((float2(i % few.x, i / few.x) + 0.5) / few, max(few.x, few.y)), 0.02);
        for (uint k = 0; k < KINDS / 4; k++)
            sums[k] += counts * has[k] / all;
        sums[ROWS - 1].x += counts;
    }
    for (uint i = thread; i < job.inner.x * job.inner.y; i += THREADS)
    {
        uint from = placeOf(uint2(i % job.inner.x, i / job.inner.x) + MARGIN, job.size, 2);
        float4 first = each[from], second = each[from + 1];
        float rough = 1 / (1 + exp(-first.z));
        float2 place = (float2(i % job.inner.x, i / job.inner.x) + 0.5) / job.inner;
        float counts = max(solidAt(place, max(job.inner.x, job.inner.y)), 0.02);
        sums[KINDS / 4] += counts * float4(1 / (1 + exp(-first.w)), rough, rough * rough, second.y);
        sums[ROWS - 1].y += counts;
    }
    // And how solid the texture is, in a few places, if that says something
    static const uint SOME = 64;
    for (uint i = thread; i < (job.flags != 0 ? SOME * SOME : 0); i += THREADS)
    {
        float solid = solidAt((float2(i % SOME, i / SOME) + 0.5) / SOME, SOME);
        sums[ROWS - 2] += float4(solid, solid * solid, solid < 0.5 ? 1 : 0, 0);
    }
    // How bright it is, where there is anything
    for (uint i = thread; i < SOME * SOME; i += THREADS)
    {
        float4 color = colorsAt((float2(i % SOME, i / SOME) + 0.5) / SOME, SOME);
        float bright = dot(color.rgb, float3(0.2126, 0.7152, 0.0722));
        float counts = (job.flags == 0 ? 1 : saturate(color.a)) * saturate(bright / 0.0015);
        sums[ROWS - 2].w += counts * bright;
        sums[ROWS - 1].z += counts;
    }
    float cells = few.x * few.y, places = job.inner.x * job.inner.y;
    for (uint i = 0; i < ROWS; i++)
    {
        float4 of = i < KINDS / 4 ? cells : i == KINDS / 4 ? places : i == ROWS - 2 ? SOME * SOME : float4(cells, places, SOME * SOME, 1);
        near[thread * ROWS + i] = Four(sums[i] * THREADS / of);
    }
    // (what INNER found is right behind the kinds)
    if (thread < PARTS / 4)
    {
        float4* rows = (float4*)(job.other_ + uint64_t(across.x * across.y * KINDS * 2));
        float4 mean = 0, square = 0;
        for (uint y = 0; y < across.y; y++)
        {
            mean += rows[(y * (PARTS / 4) + thread) * 2] / across.y;
            square += rows[(y * (PARTS / 4) + thread) * 2 + 1] / across.y;
        }
        between[thread] = Four(mean);
        between[PARTS / 4 + thread] = Four(sqrt(max(square - mean * mean, 0)));
    }
    GroupMemoryBarrierWithGroupSync();
    if (thread != 0)
        return;
    for (uint i = 0; i < ROWS; i++)
    {
        sums[i] = 0;
        for (uint t = 0; t < THREADS; t++)
            sums[i] += near[t * ROWS + i] / float(THREADS);
    }
    for (uint i = 0; i <= KINDS / 4; i++)
        sums[i] /= i < KINDS / 4 ? sums[ROWS - 1].x : sums[ROWS - 1].y;
    // (a pointer less a uint would wrap round at 32 bits)
    Fours whole = Fours(job.other_ - 2 * KINDS * 2);
    // What each of those speaks for: the two kinds of kinds as logarithms, then the rest
    Fours weights = Fours(job.weights_);
    float4 likely[KINDS / 4];
    for (uint k = 0; k < KINDS / 4; k++)
    {
        uint4 both = job.hints[k / 2];
        uint2 two = k % 2 == 0 ? both.xy : both.zw;
        likely[k] = f16tof32(uint4(two.x & 0xffff, two.x >> 16, two.y & 0xffff, two.y >> 16));
    }
    // (what is behind the answer for all of it was counted along with that)
    for (uint k = 0; k < KINDS / 4; k++)
        likely[k] += float4(whole[KINDS / 4 + k]);
    Fours inside = weights + (2 * KINDS + 7) * (KINDS / 4);
    for (uint i = 0; i < 2 * PARTS; i++)
        for (uint k = 0; k < KINDS / 4; k++)
            likely[k] += float(between[i / 4][i % 4]) * float4(inside[i * (KINDS / 4) + k]);
    float all = 0;
    for (uint i = 0; i < KINDS; i++)
        all += exp(float(whole[i / 4][i % 4]));
    all = log(all);
    float4 rest = sums[KINDS / 4], solid = sums[KINDS / 4 + 1];
    float uneven = sqrt(max(rest.z - rest.y * rest.y, 0));
    float through = f16tof32(job.flags & 0xffff), cut = f16tof32(job.flags >> 16);
    bool even = solid.y - solid.x * solid.x < 0.08 * 0.08;
    float more[7] = { rest.x, rest.y, uneven, even ? through : 0, through * solid.z, cut * solid.z, 1 };
    for (uint i = 0; i < 2 * KINDS + 7; i++)
    {
        float has;
        if (i < KINDS)
            has = max(whole[i / 4][i % 4] - all, -9);
        else if (i < 2 * KINDS)
            has = log(max(sums[i / 4 - KINDS / 4][i % 4], 1e-4));
        else
            has = more[i - 2 * KINDS];
        for (uint k = 0; k < KINDS / 4; k++)
            likely[k] += has * float4(weights[i * (KINDS / 4) + k]);
    }
    all = 0;
    for (uint i = 0; i < KINDS; i++)
        all += exp(likely[i / 4][i % 4]);
    all = log(all);
    Verdict* to = (Verdict*)job.to_;
    for (uint k = 0; k < KINDS / 4; k++)
        to->likely[k] = Four(max(likely[k] - all, -20));
    // Bare metal is metal nearly all over. Where there is paint on it, or it is something else, only some of it is, if any
    float bare = exp(likely[0].x - all), painted = exp(likely[0].y - all);
    float part = bare * 0.95 + painted * clamp(rest.x, 0.02, 0.4) + (1 - bare - painted) * min(rest.x, 0.05) * 0.5;
    to->metal = float16_t(clamp(odds(part) - odds(rest.x), -4, 4));
    to->light = float16_t(rest.w);
    // (what is laid over something else, as dirt is, may be as dark as it likes)
    float least = 0, there = sums[ROWS - 1].z, bright = solid.w / max(there, 1e-3);
    for (uint i = 0; i < KINDS; i++)
        least += exp(likely[i / 4][i % 4] - all) * log(DARKEST[i]);
    least = exp(least);
    to->brighter = float16_t(there < 0.05 || through > 0.5 ? 1 : min(sqrt(1 + pow(least / max(bright, 1e-4), 2)), MOST_BRIGHTER));
    to->unused = float16_t(0);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex)
{
    group.y += job.first;
    switch (job.step)
    {
    case READ:
        read(uint2(group.x * 8 + thread % 8, group.y * 8 + thread / 8));
        break;
    case CLOSE:
        close(group.xy, thread);
        break;
    case AROUND:
        around(group.xy, thread);
        break;
    case MIX:
        mix(group.xy, thread);
        break;
    case POINT:
        point(group.xy, thread);
        break;
    case SMALLER:
        smaller(group.xy, thread);
        break;
    case LARGER:
        larger(group.xy, thread);
        break;
    case WHOLE:
        whole(thread);
        break;
    case JUDGE:
        judge(thread);
        break;
    case INNER:
        inner(group.y, thread);
        break;
    case DRAW:
        draw(uint2(group.x * 8 + thread % 8, group.y * 8 + thread / 8));
        break;
    case PACK:
        pack(uint2(group.x * 8 + thread % 8, group.y * 8 + thread / 8));
        break;
    }
}
