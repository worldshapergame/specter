// CLOSE of shaders/net.slang on the card's matrix units: 3 by 3 places, for layers whose places have a multiple of 16
// numbers each, and no more than 64. What it says is the same, only summed more exactly. Cards without such units never
// load it, and run CLOSE as it is.
//
// A group works on 64 places of a row. It first takes all they look at, three rows and one place more on each side, with
// nothing beyond the edge. Then each subgroup multiplies 16 places at a time: for each of the 9 places they look at, and
// each 16 numbers of those, the numbers of the 16 places by the weights of those numbers for 16 of the next layer.

import net_job;

using namespace linalg;
typealias Seen = CoopMat<half, MemoryScope.Subgroup, 16, 16, CoopMatMatrixUse.MatrixA>;
typealias Weighed = CoopMat<half, MemoryScope.Subgroup, 16, 16, CoopMatMatrixUse.MatrixB>;
typealias Sums = CoopMat<float, MemoryScope.Subgroup, 16, 16, CoopMatMatrixUse.MatrixAccumulator>;

[[vk::push_constant]] ConstantBuffer<Job> job;

static const uint THREADS = 128;
static const uint PLACES = 64;
static const uint WIDE = PLACES + 2;
// So many numbers a place has, at most
static const uint MOST = 64;
groupshared half near[3 * WIDE * MOST];
groupshared float said[PLACES * MOST];

Sums more(Sums sums, Seen seen, uint at)
{
    Weighed weights = Weighed.Load<CoopMatMatrixLayout.RowMajor>((half*)job.weights_, at, job.outof);
    return coopMatMulAdd<float, false>(seen, weights, sums);
}

[shader("compute")]
[numthreads(THREADS, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex)
{
    uint into = job.into, outof = job.outof;
    int2 first = int2(group.x * PLACES, group.y + job.first);
    uint fours = into / 4;
    for (uint i = thread; i < 3 * WIDE * fours; i += THREADS)
    {
        uint place = i / fours;
        int2 at = first + int2(place % WIDE, place / WIDE) - 1;
        float4 has = 0;
        if (all(at >= 0) && all(at < int2(job.before)))
            has = float4(((float16_t4*)job.from_)[(at.y * job.before.x + at.x) * fours + i % fours]);
        if ((job.flags & SILU_IN) != 0)
            has = has / (1 + exp(-has));
        for (uint k = 0; k < 4; k++)
            near[i * 4 + k] = half(has[k]);
    }
    GroupMemoryBarrierWithGroupSync();

    uint lanes = WaveGetLaneCount();
    for (uint piece = thread / lanes; piece < PLACES / 16; piece += THREADS / lanes)
    {
        Sums sums[MOST / 16];
        [ForceUnroll]
        for (uint o = 0; o < MOST / 16; o++)
            sums[o] = Sums(0.0);
        for (uint by = 0; by < 9; by++)
        {
            uint looked = (by / 3 * WIDE + piece * 16 + by % 3) * into;
            for (uint n = 0; n < into; n += 16)
            {
                Seen seen = Seen.Load<CoopMatMatrixLayout.RowMajor>(near, looked + n, into);
                uint weights = (by * into + n) * outof;
                [ForceUnroll]
                for (uint o = 0; o < MOST / 16; o++)
                    if (o * 16 < outof)
                        sums[o] = more(sums[o], seen, weights + o * 16);
            }
        }
        [ForceUnroll]
        for (uint o = 0; o < MOST / 16; o++)
            if (o * 16 < outof)
                sums[o].Store<CoopMatMatrixLayout.RowMajor>(said, piece * 16 * outof + o * 16, outof);
    }
    GroupMemoryBarrierWithGroupSync();

    half* weights = (half*)job.weights_;
    for (uint i = thread; i < PLACES * outof; i += THREADS)
    {
        uint number = i % outof;
        uint2 place = uint2(first) + uint2(i / outof, 0);
        if (place.x >= job.size.x || place.y >= job.size.y)
            continue;
        float sum = said[i] + float(weights[into * 9 * outof + number]);
        uint to = (place.y * job.size.x + place.x) * outof + number;
        // (`other` may be where it goes: each number is read there by the thread that writes it)
        if ((job.flags & GATE) != 0)
            sum = (sum + float(((half*)job.other_)[to])) * (1 / (1 + exp(-sum)) - 0.5);
        if ((job.flags & ONLY_MORE) != 0)
            sum = max(sum, 0);
        ((half*)job.to_)[to] = half(sum);
    }
}
