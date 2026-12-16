// The parts of DAT (tools/matter/export_dat.py) that are no large matrix products: what it is given, layer norms, the
// 3 by 3 convolutions of each number by itself, the gates, and the softmax of the heads that look at numbers.
//
// Job: `from`, `to` and `other` have `before`, `inner` and `hints[0].zw` as how many numbers each place has there and
// where its own begin; `size` is how many places across and down. The rest as each step says.

import net_job;

[[vk::push_constant]] ConstantBuffer<Job> job;

static const uint THREADS = 128;
static const uint PADDED = 192;
static const uint OWN = 32;
static const uint HEAD = 30;
static const uint HEADS = 6;
// Places a POOL and a GRAM go over
static const uint CHUNK = 256;
static const uint CHANNEL_INNER = 32;
static const uint SPATIAL_INNER = 16;
static const uint GRAMS = OWN * OWN + 2 * OWN;
static const float3 MEAN = float3(0.4488, 0.4371, 0.4040);
// Places a subgroup works on in NORM and MIX, one after the other
static const uint EACH = 8;

groupshared float kept[GRAMS];

uint places()
{
    return job.size.x * job.size.y;
}

float read(uint64_t at, uint index, bool floats)
{
    return floats ? ((float*)at)[index] : float(((half*)at)[index]);
}

// DAT_GIVEN: a thread for each place. `from` is what READ took, 8 halves for each place in its own picture, `before.x`
// places across; DAT's places begin `hints[1].x` across and `hints[1].w` down in that. What DAT is given: its colours
// less their mean.
void given(uint place)
{
    if (place >= places())
        return;
    uint2 at = uint2(place % job.size.x, place / job.size.x) + uint2(job.hints[1].x, job.hints[1].w);
    float16_t4 read = ((float16_t4*)job.from_)[(at.y * job.before.x + at.x) * 2];
    float3 colours = (float3(read.xyz) + 1) / 2 - MEAN;
    float16_t4* to = (float16_t4*)job.to_ + place * 4;
    to[0] = float16_t4(half3(colours), half(0));
    to[1] = float16_t4(0);
    to[2] = float16_t4(0);
    to[3] = float16_t4(0);
}

// DAT_NORM: a subgroup for each place, over the 180 numbers that are there; weights are 192 for each number and 192 to
// add. FROM_FLOAT, TO_FLOAT and TWICE (to hints[0].xy) as in shaders/dat_times.slang.
void norm(uint place, uint lane)
{
    if (place >= places())
        return;
    half* weights = (half*)job.weights_;
    bool floats = (job.flags & FROM_FLOAT) != 0;
    float values[PADDED / 32];
    float sum = 0;
    [ForceUnroll]
    for (uint i = 0; i < PADDED / 32; i++)
    {
        uint number = lane + 32 * i;
        values[i] = read(job.from_, place * job.before.x + job.before.y + number, floats);
        sum += number % OWN < HEAD ? values[i] : 0;
    }
    float mean = WaveActiveSum(sum) / (HEADS * HEAD);
    float spread = 0;
    [ForceUnroll]
    for (uint i = 0; i < PADDED / 32; i++)
    {
        float off = values[i] - mean;
        spread += (lane + 32 * i) % OWN < HEAD ? off * off : 0;
    }
    float scale = rsqrt(WaveActiveSum(spread) / (HEADS * HEAD) + 1e-5);
    [ForceUnroll]
    for (uint i = 0; i < PADDED / 32; i++)
    {
        uint number = lane + 32 * i;
        float value = (values[i] - mean) * scale * float(weights[number]) + float(weights[PADDED + number]);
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
}

// DAT_AROUND: a thread for each 4 numbers of a place, of 192; weights are 9 rows of 192, then the bias. GELU after, or
// TIMES_OTHER: times `other`.
void around(uint index)
{
    uint place = index / (PADDED / 4), number = index % (PADDED / 4) * 4;
    if (place >= places())
        return;
    half* weights = (half*)job.weights_;
    int2 at = int2(place % job.size.x, place / job.size.x);
    float4 sum = float4(((float16_t4*)(weights + 9 * PADDED + number))[0]);
    for (uint by = 0; by < 9; by++)
    {
        int2 there = at + int2(by % 3, by / 3) - 1;
        if (any(there < 0) || any(there >= int2(job.size)))
            continue;
        uint from = (there.y * job.size.x + there.x) * job.before.x + job.before.y + number;
        float4 value = float4(((float16_t4*)job.from_)[from / 4]);
        sum += value * float4(((float16_t4*)(weights + by * PADDED + number))[0]);
    }
    if ((job.flags & GELU) != 0)
        sum = float4(gelu(sum.x), gelu(sum.y), gelu(sum.z), gelu(sum.w));
    if ((job.flags & TIMES_OTHER) != 0)
        sum *= float4(((float16_t4*)job.other_)[(place * job.hints[0].z + job.hints[0].w + number) / 4]);
    ((float16_t4*)job.to_)[(place * job.inner.x + job.inner.y + number) / 4] = float16_t4(sum);
}

// DAT_POOL: a group for each 256 places: the sum of each of their 192 numbers, as floats in `to`.
void pool(uint chunk, uint thread)
{
    for (uint number = thread; number < PADDED; number += THREADS)
    {
        float sum = 0;
        for (uint place = chunk * CHUNK; place < min(chunk * CHUNK + CHUNK, places()); place++)
            sum += float(((half*)job.from_)[place * job.before.x + job.before.y + number]);
        ((float*)job.to_)[chunk * PADDED + number] = sum;
    }
}

// DAT_POOLED: one group. `from`: the sums of POOL, `hints[1].z` of them; the mean of each number over all places goes
// through 192 to 32, GELU, 32 to 192 and a sigmoid, to 192 floats in `to`.
void pooled(uint thread)
{
    half* weights = (half*)job.weights_;
    for (uint number = thread; number < PADDED; number += THREADS)
    {
        float sum = 0;
        for (uint chunk = 0; chunk < job.hints[1].z; chunk++)
            sum += ((float*)job.from_)[chunk * PADDED + number];
        kept[number] = sum / places();
    }
    GroupMemoryBarrierWithGroupSync();
    if (thread < CHANNEL_INNER)
    {
        float sum = float(weights[PADDED * CHANNEL_INNER + thread]);
        for (uint number = 0; number < PADDED; number++)
            sum += kept[number] * float(weights[number * CHANNEL_INNER + thread]);
        kept[PADDED + thread] = gelu(sum);
    }
    GroupMemoryBarrierWithGroupSync();
    half* second = weights + PADDED * CHANNEL_INNER + CHANNEL_INNER;
    for (uint number = thread; number < PADDED; number += THREADS)
    {
        float sum = float(second[CHANNEL_INNER * PADDED + number]);
        for (uint inner = 0; inner < CHANNEL_INNER; inner++)
            sum += kept[PADDED + inner] * float(second[inner * PADDED + number]);
        ((float*)job.to_)[number] = 1 / (1 + exp(-sum));
    }
}

// DAT_MIX: a subgroup for each place. `from` what the attention says, `other` the convolution, hints[0].xy the gate of
// each number (DAT_POOLED). The gate of the place goes from the attention, or from the convolution where BY_CONV:
// through 192 to 16, GELU, 16 to 1 and a sigmoid. What goes out is one through the gate of each number and the other
// through that of the place.
void mix(uint place, uint lane)
{
    if (place >= places())
        return;
    half* weights = (half*)job.weights_;
    float* numbers = (float*)addressOf(job.hints[0].xy);
    bool byConv = (job.flags & BY_CONV) != 0;
    float attended[PADDED / 32], conv[PADDED / 32];
    float inner[SPATIAL_INNER];
    [ForceUnroll]
    for (uint k = 0; k < SPATIAL_INNER; k++)
        inner[k] = 0;
    [ForceUnroll]
    for (uint i = 0; i < PADDED / 32; i++)
    {
        uint number = lane + 32 * i;
        attended[i] = float(((half*)job.from_)[place * job.before.x + job.before.y + number]);
        conv[i] = float(((half*)job.other_)[place * job.hints[0].z + job.hints[0].w + number]);
        float gated = byConv ? conv[i] : attended[i];
        [ForceUnroll]
        for (uint k = 0; k < SPATIAL_INNER; k++)
            inner[k] += gated * float(weights[number * SPATIAL_INNER + k]);
    }
    half* last = weights + PADDED * SPATIAL_INNER + SPATIAL_INNER;
    float sum = float(last[SPATIAL_INNER]);
    [ForceUnroll]
    for (uint k = 0; k < SPATIAL_INNER; k++)
        sum += gelu(WaveActiveSum(inner[k]) + float(weights[PADDED * SPATIAL_INNER + k])) * float(last[k]);
    float gate = 1 / (1 + exp(-sum));
    [ForceUnroll]
    for (uint i = 0; i < PADDED / 32; i++)
    {
        uint number = lane + 32 * i;
        float value = byConv ? attended[i] * gate + conv[i] * numbers[number] : attended[i] * numbers[number] + conv[i] * gate;
        ((half*)job.to_)[place * job.inner.x + job.inner.y + number] = half(value);
    }
}

// DAT_SOFTMAX: a group for each head. `from`: what GRAM found, `hints[1].z` of each head; `weights`: the heads'
// temperatures. The attention of the head's numbers to each other goes into `to`, a matrix that DAT_TIMES takes the
// values by: the number a value is had goes in, the one it goes to comes out.
void softmax(uint head, uint thread)
{
    for (uint i = thread; i < GRAMS; i += THREADS)
    {
        float sum = 0;
        for (uint chunk = 0; chunk < job.hints[1].z; chunk++)
            sum += ((float*)job.from_)[(chunk * HEADS + head) * GRAMS + i];
        kept[i] = sum;
    }
    GroupMemoryBarrierWithGroupSync();
    if (thread >= OWN)
        return;
    uint row = thread;
    half* to = (half*)job.to_;
    float temperature = float(((half*)job.weights_)[head]);
    float asked = max(sqrt(kept[OWN * OWN + row]), 1e-12);
    float largest = -1e30;
    for (uint k = 0; k < HEAD; k++)
        largest = max(largest, kept[row * OWN + k] / (asked * max(sqrt(kept[OWN * OWN + OWN + k]), 1e-12)) * temperature);
    float all = 0;
    for (uint k = 0; k < HEAD; k++)
        all += exp(kept[row * OWN + k] / (asked * max(sqrt(kept[OWN * OWN + OWN + k]), 1e-12)) * temperature - largest);
    for (uint k = 0; k < OWN; k++)
    {
        float share = 0;
        if (row < HEAD && k < HEAD)
            share = exp(kept[row * OWN + k] / (asked * max(sqrt(kept[OWN * OWN + OWN + k]), 1e-12)) * temperature - largest) / all;
        to[(head * OWN + k) * PADDED + head * OWN + row] = half(share);
    }
}

[shader("compute")]
[numthreads(THREADS, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex)
{
    uint number = group.y + job.first;
    uint subgroup = thread / 32, lane = thread % 32;
    switch (job.step)
    {
    case DAT_GIVEN:
        given(number * THREADS + thread);
        break;
    case DAT_NORM:
        for (uint i = 0; i < EACH; i++)
            norm((number * 4 + subgroup) * EACH + i, lane);
        break;
    case DAT_AROUND:
        around(number * THREADS + thread);
        break;
    case DAT_POOL:
        pool(number, thread);
        break;
    case DAT_POOLED:
        pooled(thread);
        break;
    case DAT_MIX:
        for (uint i = 0; i < EACH; i++)
            mix((number * 4 + subgroup) * EACH + i, lane);
        break;
    case DAT_SOFTMAX:
        softmax(group.x, thread);
        break;
    }
}
