// Makes the picture of how high a surface is in each place. What is known is mostly how it leans: so this looks for the
// heights that fit that best, the large shapes first, then ever finer ones. Leaning says little about large shapes, as
// what it is off by adds up over the way; those are as the heights have it that the network sees in the colours.
// (The equation is Poisson's, with a screen; each round goes over every other place, then over the rest)

// As in shaders/matter.slang
struct Place
{
    float2 lean;
    float spread;
    float rough;
    uint like;
    float2 rises;
    float high;
};

// What is found out about all of it.
struct Whole
{
    float by;     // what heights in `Place` are to be multiplied by to be in places
    float lowest; // what comes out as 0
    float highest;
    float unused;
};

struct Job
{
    Place* places;  // of one level
    float* high;    // and the heights that fit them
    float* before;  // those of the level before: the next larger, or while they are looked for the next smaller
    uint2* blocks;  // blocks of 4 by 4 places, as the card reads them
    Whole* whole;
    float* deep;    // how deep it all is, as a share of the texture's width
    uint2 size;
    uint2 sizeBefore;
    uint step;
    uint odd;       // which places are next
    float wide;     // how many of the largest level's places one is wide
    float across;   // and how many the whole texture is
    uint knows;     // KNOWS_
    float given;    // if it has the heights: how deep it all is
};

static const uint STEP_MATCH = 0;
static const uint STEP_START = 1;
static const uint STEP_FIT = 2;
static const uint STEP_HALVE = 3;
static const uint STEP_RANGE = 4;
static const uint STEP_PACK = 5;
static const uint STEP_TAKE = 6;

static const uint KNOWS_HEIGHTS = 1; // `Place` has them, as they are
static const uint KNOWS_SHAPES = 2;  // and as the network sees them

// Shapes larger than such a part of the texture are rather as those heights have it, and smaller ones as it leans
static const float LARGE = 1.0 / 8;
// The most that the lowest is under the highest, as a share of the texture's width
static const float MOST = 0.2;

[[vk::push_constant]] ConstantBuffer<Job> job;

uint numberOf(int2 at)
{
    int2 size = int2(job.size);
    at = (at + size) % size;
    return uint(at.y * size.x + at.x);
}

// Says one side of a thing in every place: on the whole it leans, or hardly looks out (as in shaders/matter.slang)
bool says(Place whole)
{
    return length(whole.lean) <= 0.5 && float(whole.like >> 24) / 255 >= 0.35;
}

// By how much the heights in `Place` have to be multiplied for their slopes to fit how it leans. One place does it all.
void match()
{
    float both = 0, own = 0;
    for (int y = 0; y < int(job.size.y); y++)
        for (int x = 0; x < int(job.size.x); x++)
        {
            float2 slope = 0.5 * float2(
                job.places[numberOf(int2(x + 1, y))].high - job.places[numberOf(int2(x - 1, y))].high,
                job.places[numberOf(int2(x, y + 1))].high - job.places[numberOf(int2(x, y - 1))].high);
            both += dot(slope, job.places[numberOf(int2(x, y))].rises * job.wide);
            own += dot(slope, slope);
        }
    job.whole.by = own > 1e-12 ? max(both / own, 0) : 0;
}

void start(uint2 at)
{
    float high = 0;
    if (job.sizeBefore.x > 0)
    {
        int2 size = int2(job.sizeBefore);
        float2 place = (float2(at) + 0.5) / job.size * size - 0.5;
        int2 corner = int2(floor(place));
        float2 part = place - corner;
        for (uint i = 0; i < 4; i++)
        {
            int2 next = int2(i & 1, i >> 1);
            float2 by = select(next == 1, part, 1 - part);
            int2 from = (corner + next + size) % size;
            high += by.x * by.y * job.before[from.y * size.x + from.x];
        }
    }
    job.high[numberOf(int2(at))] = high;
}

void fit(int2 at)
{
    static const int2 SIDES[4] = { int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1) };
    Place here = job.places[numberOf(at)];
    float all = 0;
    for (uint i = 0; i < 4; i++)
    {
        uint next = numberOf(at + SIDES[i]);
        all += job.high[next] - dot(float2(SIDES[i]), here.rises + job.places[next].rises) * (0.5 * job.wide);
    }
    float share = job.wide / (LARGE * job.across);
    share *= share;
    bool shapes = (job.knows & KNOWS_SHAPES) != 0;
    if (!shapes)
        share = 1e-4;
    float fits = (all + (shapes ? share * here.high * job.whole.by : 0)) / (4 + share);
    job.high[numberOf(at)] = fits;
}

void halve(uint2 at)
{
    float all = 0;
    for (uint i = 0; i < 4; i++)
    {
        uint2 from = min(at * 2 + uint2(i & 1, i >> 1), job.sizeBefore - 1);
        all += job.before[from.y * job.sizeBefore.x + from.x] / 4;
    }
    job.high[numberOf(int2(at))] = all;
}

// Looks for the lowest and the highest, but for a few places of either kind. `places` is the smallest level here, and one
// place does it all.
void range()
{
    if ((job.knows & KNOWS_HEIGHTS) != 0)
    {
        // (the deepest is nothing in the texture, and the highest is full)
        job.whole.lowest = 0;
        job.whole.highest = job.given * job.across;
        *job.deep = job.given;
        return;
    }
    uint all = job.size.x * job.size.y;
    float least = 1e30, most = -1e30;
    for (uint i = 0; i < all; i++)
    {
        least = min(least, job.high[i]);
        most = max(most, job.high[i]);
    }
    const uint STEPS = 256;
    uint many[STEPS];
    for (uint i = 0; i < STEPS; i++)
        many[i] = 0;
    float wide = max(most - least, 1e-9);
    for (uint i = 0; i < all; i++)
        many[min(uint((job.high[i] - least) / wide * STEPS), STEPS - 1)]++;
    const float FEW = 0.004;
    uint low = 0, high = STEPS - 1, sum = many[0];
    while (low < STEPS - 1 && sum < FEW * all)
        sum += many[++low];
    sum = many[high];
    while (high > low && sum < FEW * all)
        sum += many[--high];
    float lowest = least + wide * low / STEPS, highest = least + wide * (high + 1) / STEPS;
    bool flat = !says(*job.places);
    job.whole.lowest = lowest;
    job.whole.highest = highest;
    *job.deep = flat ? 0 : min((highest - lowest) / job.across, MOST);
}

// Sixteen numbers as two of them and three bits each, as shaders/matter.slang has it, for a picture without a sign.
uint2 eighths(float values[16])
{
    float least = 1, most = 0;
    for (uint i = 0; i < 16; i++)
    {
        least = min(least, values[i]);
        most = max(most, values[i]);
    }
    uint a = uint(round(most * 255)), b = uint(round(least * 255));
    uint2 all = uint2(a | b << 8, 0);
    if (a == b)
        return all;
    for (uint i = 0; i < 16; i++)
    {
        uint down = uint(clamp(round((a - values[i] * 255) / (a - b) * 7), 0, 7));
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

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 at = id.xy;
    if (job.step == STEP_MATCH || job.step == STEP_RANGE)
    {
        if (all(at == 0))
        {
            if (job.step == STEP_MATCH)
                match();
            else
                range();
        }
        return;
    }
    if (job.step == STEP_PACK)
    {
        uint2 across = (job.size + 3) / 4;
        if (any(at >= across))
            return;
        float values[16];
        Whole whole = *job.whole;
        for (uint i = 0; i < 16; i++)
        {
            uint2 from = min(at * 4 + uint2(i % 4, i / 4), job.size - 1);
            float high = job.high[from.y * job.size.x + from.x];
            values[i] = saturate((high - whole.lowest) / max(whole.highest - whole.lowest, 1e-9));
        }
        job.blocks[at.y * across.x + at.x] = eighths(values);
        return;
    }
    if (any(at >= job.size))
        return;
    if (job.step == STEP_START)
        start(at);
    else if (job.step == STEP_FIT && ((at.x + at.y) & 1) == job.odd)
        fit(int2(at));
    else if (job.step == STEP_HALVE)
        halve(at);
    else if (job.step == STEP_TAKE)
        job.high[numberOf(int2(at))] = job.places[numberOf(int2(at))].high;
}
