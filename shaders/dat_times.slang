// DAT's matrix products (tools/matter/export_dat.py) on the card's matrix units: TIMES, the numbers of each place by a
// matrix, and CLOSE, those of the 3 by 3 places around it. A group works out 64 numbers of 64 places, from all numbers
// that go in, 32 at a time: those of the places, and the weights for them, first go where all its threads read them.
// Each of its four subgroups works out 32 numbers of 32 places, as 2 by 2 of the 16 by 16 the units take.
//
// What goes in is halves, or floats as halves (FROM_FLOAT: DAT's running sum, which never comes near what a half holds).
// Then each number gets its bias, and as the flags say: `other` added (floats), GELU or a leaky ReLU, and it goes out as a
// half or a float (TO_FLOAT), also to a second place (TWICE), as 2 by 2 places twice as fine (SHUFFLE, PixelShuffle), or
// as 4 by 4 places of what shaders/net.slang's DRAW reads (SAID_OUT).
//
// Job: `from`, `to` and `other` have `before`, `inner` and `hints[0].zw` as how many numbers each place has there and
// where its own begin; `size` is how many places across and down; `into` numbers go in (each of the 9 places for CLOSE),
// `outof` come out. hints[0].xy: where TWICE puts its second. For SAID_OUT: hints[1].x and .w how wide DAT's margin is
// across and down, .y how many places across DRAW's are.

import net_job;

using namespace linalg;
typealias Seen = CoopMat<half, MemoryScope.Subgroup, 16, 16, CoopMatMatrixUse.MatrixA>;
typealias Weighed = CoopMat<half, MemoryScope.Subgroup, 16, 16, CoopMatMatrixUse.MatrixB>;
typealias Sums = CoopMat<float, MemoryScope.Subgroup, 16, 16, CoopMatMatrixUse.MatrixAccumulator>;

[[vk::push_constant]] ConstantBuffer<Job> job;

static const uint THREADS = 128;
static const uint PLACES = 64;
static const uint OUTS = 64;
static const uint DEPTH = 32;
// (a little more than a row each, so that rows do not all start in the same bank)
static const uint SEEN_ROW = DEPTH + 8;
static const uint WEIGHED_ROW = OUTS + 8;
groupshared half seen[PLACES * SEEN_ROW];
groupshared half weighed[DEPTH * WEIGHED_ROW];
groupshared float said[PLACES * OUTS];

// What the largest half holds
static const float MOST = 65504;

// The 8 numbers from `number` on of the place `place` looks at for `number`, as halves: nought beyond the edges and
// beyond all there is.
float16_t4[2] looked(uint place, uint number, uint all)
{
    float16_t4 none = float16_t4(0);
    float16_t4[2] got = { none, none };
    uint places = job.size.x * job.size.y;
    if (place >= places || number >= all)
        return got;
    uint at = place, into = number;
    if (job.step == DAT_CLOSE)
    {
        uint by = number / job.into;
        into = number % job.into;
        int2 there = int2(place % job.size.x, place / job.size.x) + int2(by % 3, by / 3) - 1;
        if (any(there < 0) || any(there >= int2(job.size)))
            return got;
        at = there.y * job.size.x + there.x;
    }
    uint from = at * job.before.x + job.before.y + into;
    if ((job.flags & FROM_FLOAT) != 0)
    {
        float4* floats = (float4*)job.from_;
        got[0] = float16_t4(clamp(floats[from / 4], -MOST, MOST));
        got[1] = float16_t4(clamp(floats[from / 4 + 1], -MOST, MOST));
    }
    else
    {
        float16_t4* halves = (float16_t4*)job.from_;
        got[0] = halves[from / 4];
        got[1] = halves[from / 4 + 1];
    }
    return got;
}

void put(float value, uint place, uint number)
{
    if ((job.flags & SHUFFLE) != 0)
    {
        // Number n of a place is number n / 4 of one of the 2 by 2 that it becomes
        uint2 at = uint2(place % job.size.x, place / job.size.x) * 2 + uint2(number % 2, number / 2 % 2);
        uint to = (at.y * job.size.x * 2 + at.x) * job.inner.x + job.inner.y + number / 4;
        ((half*)job.to_)[to] = half(value);
        return;
    }
    if ((job.flags & SAID_OUT) != 0)
    {
        // Each place is one of 4 by 4 of one of DRAW's, whose margin is wider than DAT's on each side
        uint2 at = uint2(place % job.size.x, place / job.size.x);
        if (number >= 4)
            return;
        uint2 there = at / 4 + DRAW_MARGIN - uint2(job.hints[1].x, job.hints[1].w);
        uint to = (there.y * job.hints[1].y + there.x) * 64 + ((at.y % 4) * 4 + at.x % 4) * 4 + number;
        ((half*)job.to_)[to] = half(value);
        return;
    }
    uint to = place * job.inner.x + job.inner.y + number;
    if ((job.flags & TO_FLOAT) != 0)
    {
        ((float*)job.to_)[to] = value;
        if ((job.flags & TWICE) != 0)
            ((float*)addressOf(job.hints[0].xy))[to] = value;
    }
    else
        ((half*)job.to_)[to] = half(value);
}

[shader("compute")]
[numthreads(THREADS, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex)
{
    uint into = job.into, outof = job.outof;
    uint all = job.step == DAT_CLOSE ? 9 * into : into;
    uint first = (group.y + job.first) * PLACES, out = group.x * OUTS;
    // Which 32 by 32 this subgroup works out
    uint region = thread / 32;
    uint2 corner = uint2(region / 2, region % 2) * 32;
    Sums sums[2][2];
    [ForceUnroll]
    for (uint i = 0; i < 2; i++)
        [ForceUnroll]
        for (uint j = 0; j < 2; j++)
            sums[i][j] = Sums(0.0);
    half* weights = (half*)job.weights_;
    for (uint deep = 0; deep < all; deep += DEPTH)
    {
        // 64 places by 32 numbers, and 32 numbers by 64 of their weights, 8 at a time
        for (uint piece = thread; piece < PLACES * DEPTH / 8; piece += THREADS)
        {
            uint place = piece / (DEPTH / 8), number = piece % (DEPTH / 8) * 8;
            float16_t4[2] got = looked(first + place, deep + number, all);
            [ForceUnroll]
            for (uint k = 0; k < 8; k++)
                seen[place * SEEN_ROW + number + k] = got[k / 4][k % 4];
        }
        for (uint piece = thread; piece < DEPTH * OUTS / 8; piece += THREADS)
        {
            uint row = piece / (OUTS / 8), number = piece % (OUTS / 8) * 8;
            uint k = deep + row, o = out + number;
            float16_t4 a = float16_t4(0), b = float16_t4(0);
            if (k < all && o < outof)
            {
                float16_t4* there = (float16_t4*)(weights + k * outof + o);
                a = there[0];
                b = there[1];
            }
            [ForceUnroll]
            for (uint n = 0; n < 4; n++)
            {
                weighed[row * WEIGHED_ROW + number + n] = a[n];
                weighed[row * WEIGHED_ROW + number + 4 + n] = b[n];
            }
        }
        GroupMemoryBarrierWithGroupSync();
        [ForceUnroll]
        for (uint step = 0; step < DEPTH; step += 16)
        {
            Seen a[2];
            Weighed b[2];
            [ForceUnroll]
            for (uint i = 0; i < 2; i++)
            {
                a[i] = Seen.Load<CoopMatMatrixLayout.RowMajor>(seen, (corner.x + i * 16) * SEEN_ROW + step, SEEN_ROW);
                b[i] = Weighed.Load<CoopMatMatrixLayout.RowMajor>(weighed, step * WEIGHED_ROW + corner.y + i * 16, WEIGHED_ROW);
            }
            [ForceUnroll]
            for (uint i = 0; i < 2; i++)
                [ForceUnroll]
                for (uint j = 0; j < 2; j++)
                    sums[i][j] = coopMatMulAdd<float, false>(a[i], b[j], sums[i][j]);
        }
        GroupMemoryBarrierWithGroupSync();
    }
    [ForceUnroll]
    for (uint i = 0; i < 2; i++)
        [ForceUnroll]
        for (uint j = 0; j < 2; j++)
            sums[i][j].Store<CoopMatMatrixLayout.RowMajor>(said, (corner.x + i * 16) * OUTS + corner.y + j * 16, OUTS);
    GroupMemoryBarrierWithGroupSync();

    uint places = job.size.x * job.size.y;
    for (uint i = thread; i < PLACES * OUTS; i += THREADS)
    {
        uint place = first + i / OUTS, number = out + i % OUTS;
        if (place >= places || number >= outof)
            continue;
        float value = said[i] + float(weights[all * outof + number]);
        if ((job.flags & ADDS) != 0)
            value += ((float*)job.other_)[place * job.hints[0].z + job.hints[0].w + number];
        if ((job.flags & GELU) != 0)
            value = gelu(value);
        if ((job.flags & LEAKY) != 0)
            value = value < 0 ? 0.01 * value : value;
        put(value, place, number);
    }
}
