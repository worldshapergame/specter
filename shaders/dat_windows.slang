// DAT's attention (tools/matter/export_dat.py) on the card's matrix units.
//
// WINDOWS: a group for each head and window. Three heads look in windows 8 places high and 32 wide, the other three in
// windows 32 high and 8 wide; in some blocks the windows are shifted by half of them, rolled round the picture, and places
// that the roll brought together do not look at each other (-100, as DAT has it). Each subgroup takes 16 places at a time:
// first how much each of the window's places is worth to them at most, then all of it, so that nothing grows too large.
// The places of a window are numbered by rows of 32 in the first, by columns of 32 in the second: so every 16 that follow
// each other are as far from each other in the buffer, wherever the roll put them, and the matrix units read them at once.
//
// GRAM: a group for each head and 256 places: how much each of the head's numbers goes with each other over those places,
// and how large each is; shaders/dat.slang's SOFTMAX adds those of all groups up.
//
// Job: `from` the queries, keys and values (each `into` numbers), `before.x` numbers for each place; `to` (`inner` as in
// shaders/dat_times.slang) what each head says; `weights` the place biases of both ways; `size` the picture's.

import net_job;

using namespace linalg;
typealias Seen = CoopMat<half, MemoryScope.Subgroup, 16, 16, CoopMatMatrixUse.MatrixA>;
typealias Weighed = CoopMat<half, MemoryScope.Subgroup, 16, 16, CoopMatMatrixUse.MatrixB>;
typealias Sums = CoopMat<float, MemoryScope.Subgroup, 16, 16, CoopMatMatrixUse.MatrixAccumulator>;

[[vk::push_constant]] ConstantBuffer<Job> job;

static const uint THREADS = 128;
static const uint SUBGROUPS = THREADS / 32;
static const uint WINDOW = 256;
static const uint OWN = 32;
// Keys at a time
static const uint KEYS = 64;
static const uint BIASES = 15 * 63;
groupshared float scores[SUBGROUPS * 16 * KEYS];
groupshared half shares[SUBGROUPS * 16 * KEYS];
groupshared float most[SUBGROUPS * 32];
groupshared half biases[BIASES];

struct Window
{
    uint2 shape; // high, wide
    uint2 shift;
    uint2 corner; // where it begins, rolled
    bool byColumns;

    // Where the `i`th place is, rolled
    uint2 rolled(uint i)
    {
        uint2 at = byColumns ? uint2(i % 32, i / 32) : uint2(i / 32, i % 32);
        return corner + at;
    }

    // Which place of the picture that is
    uint place(uint i)
    {
        uint2 at = rolled(i);
        uint2 there = uint2((at.x + shift.x) % job.size.y, (at.y + shift.y) % job.size.x);
        return there.x * job.size.x + there.y;
    }

    // How many places apart 16 that follow each other are
    uint step()
    {
        return byColumns ? job.size.x : 1;
    }

    // Which part of the rolled picture it is in: those the roll brought from the other side are apart
    uint region(uint i)
    {
        if (all(shift == 0))
            return 0;
        uint2 at = rolled(i);
        uint2 size = uint2(job.size.y, job.size.x);
        uint2 part = select(at < size - shape, uint2(0), select(at < size - shift, uint2(1), uint2(2)));
        return part.x * 3 + part.y;
    }

    // What is added for query `q` and key `k`
    float added(uint q, uint k)
    {
        int2 apart = int2(rolled(q)) - int2(rolled(k)) + int2(shape) - 1;
        float bias = float(biases[apart.x * (2 * shape.y - 1) + apart.y]);
        return bias + (region(q) != region(k) ? -100.0 : 0.0);
    }
}

Window windowOf(uint head, uint number)
{
    Window window;
    bool second = head >= 3;
    window.shape = second ? uint2(32, 8) : uint2(8, 32);
    window.byColumns = second;
    window.shift = (job.flags & SHIFTED) != 0 ? window.shape / 2 : uint2(0);
    uint across = job.size.x / window.shape.y;
    window.corner = uint2(number / across, number % across) * window.shape;
    return window;
}

void windows(uint head, uint number, uint thread)
{
    Window window = windowOf(head, number);
    half* weights = (half*)job.weights_;
    for (uint i = thread; i < BIASES; i += THREADS)
        biases[i] = weights[head * BIASES + i];
    GroupMemoryBarrierWithGroupSync();

    half* from = (half*)job.from_;
    uint pitch = job.before.x, apart = window.step() * pitch;
    uint subgroup = thread / 32, lane = thread % 32;
    uint row = lane / 2, half_ = lane % 2;
    uint mine = subgroup * 16 * KEYS;
    uint own = head * OWN;
    for (uint queries = subgroup * 16; queries < WINDOW; queries += SUBGROUPS * 16)
    {
        Seen asked[2];
        [ForceUnroll]
        for (uint d = 0; d < 2; d++)
            asked[d] = Seen.Load<CoopMatMatrixLayout.RowMajor>(from, window.place(queries) * pitch + own + d * 16, apart);
        uint query = queries + row;
        float largest = -1e30, all = 0;
        Sums told[2] = { Sums(0.0), Sums(0.0) };
        for (uint pass = 0; pass < 2; pass++)
        {
            for (uint keys = 0; keys < WINDOW; keys += KEYS)
            {
                [ForceUnroll]
                for (uint t = 0; t < KEYS / 16; t++)
                {
                    uint at = window.place(keys + t * 16) * pitch + job.into + own;
                    Sums score = Sums(0.0);
                    [ForceUnroll]
                    for (uint d = 0; d < 2; d++)
                    {
                        Weighed key = Weighed.Load<CoopMatMatrixLayout.ColumnMajor>(from, at + d * 16, apart);
                        score = coopMatMulAdd<float, false>(asked[d], key, score);
                    }
                    score.Store<CoopMatMatrixLayout.RowMajor>(scores, mine + t * 16, KEYS);
                }
                GroupMemoryBarrierWithGroupSync();
                for (uint k = half_ * 32; k < half_ * 32 + 32; k++)
                {
                    float score = scores[mine + row * KEYS + k] + window.added(query, keys + k);
                    if (pass == 0)
                        largest = max(largest, score);
                    else
                    {
                        float share = exp(score - largest);
                        all += share;
                        shares[mine + row * KEYS + k] = half(share);
                    }
                }
                if (pass == 1)
                {
                    GroupMemoryBarrierWithGroupSync();
                    [ForceUnroll]
                    for (uint t = 0; t < KEYS / 16; t++)
                    {
                        Seen share = Seen.Load<CoopMatMatrixLayout.RowMajor>(shares, mine + t * 16, KEYS);
                        uint at = window.place(keys + t * 16) * pitch + 2 * job.into + own;
                        [ForceUnroll]
                        for (uint d = 0; d < 2; d++)
                        {
                            Weighed value = Weighed.Load<CoopMatMatrixLayout.RowMajor>(from, at + d * 16, apart);
                            told[d] = coopMatMulAdd<float, false>(share, value, told[d]);
                        }
                    }
                }
                GroupMemoryBarrierWithGroupSync();
            }
            if (pass == 0)
            {
                // (the two lanes of a row each saw half of it)
                most[subgroup * 32 + lane] = largest;
                GroupMemoryBarrierWithGroupSync();
                largest = max(largest, most[subgroup * 32 + (lane ^ 1)]);
                GroupMemoryBarrierWithGroupSync();
            }
        }
        most[subgroup * 32 + lane] = all;
        [ForceUnroll]
        for (uint d = 0; d < 2; d++)
            told[d].Store<CoopMatMatrixLayout.RowMajor>(scores, mine + d * 16, OWN);
        GroupMemoryBarrierWithGroupSync();
        all += most[subgroup * 32 + (lane ^ 1)];
        uint place = window.place(query);
        for (uint d = half_ * 16; d < half_ * 16 + 16; d++)
            ((half*)job.to_)[place * job.inner.x + job.inner.y + own + d] = half(scores[mine + row * OWN + d] / all);
        GroupMemoryBarrierWithGroupSync();
    }
}

// How much each number of a head goes with each other over 256 places, and how large each is: 32 * 32 floats, then 32
// and 32, for each head of each 256 places.
static const uint GRAMS = OWN * OWN + 2 * OWN;

void gram(uint head, uint number, uint thread)
{
    half* from = (half*)job.from_;
    uint pitch = job.before.x, own = head * OWN;
    uint first = number * WINDOW;
    uint subgroup = thread / 32;
    Sums sums[2][2] = { { Sums(0.0), Sums(0.0) }, { Sums(0.0), Sums(0.0) } };
    for (uint places = first + subgroup * 16; places < first + WINDOW; places += SUBGROUPS * 16)
    {
        Seen queries[2];
        Weighed keys[2];
        [ForceUnroll]
        for (uint d = 0; d < 2; d++)
        {
            // (the queries turned over: number by place)
            queries[d] = Seen.Load<CoopMatMatrixLayout.ColumnMajor>(from, places * pitch + own + d * 16, pitch);
            keys[d] = Weighed.Load<CoopMatMatrixLayout.RowMajor>(from, places * pitch + job.into + own + d * 16, pitch);
        }
        [ForceUnroll]
        for (uint i = 0; i < 2; i++)
            [ForceUnroll]
            for (uint j = 0; j < 2; j++)
                sums[i][j] = coopMatMulAdd<float, false>(queries[i], keys[j], sums[i][j]);
    }
    [ForceUnroll]
    for (uint i = 0; i < 2; i++)
        [ForceUnroll]
        for (uint j = 0; j < 2; j++)
            sums[i][j].Store<CoopMatMatrixLayout.RowMajor>(scores, subgroup * OWN * OWN + i * 16 * OWN + j * 16, OWN);
    GroupMemoryBarrierWithGroupSync();
    float* to = (float*)job.to_ + (number * 6 + head) * GRAMS;
    for (uint i = thread; i < OWN * OWN; i += THREADS)
    {
        float sum = 0;
        for (uint s = 0; s < SUBGROUPS; s++)
            sum += scores[s * OWN * OWN + i];
        to[i] = sum;
    }
    if (thread < 2 * OWN)
    {
        uint at = (thread / OWN) * job.into + own + thread % OWN;
        float sum = 0;
        for (uint place = first; place < first + WINDOW; place++)
        {
            float value = float(from[place * pitch + at]);
            sum += value * value;
        }
        to[OWN * OWN + thread] = sum;
    }
}

[shader("compute")]
[numthreads(THREADS, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex)
{
    uint number = group.y + job.first;
    if (job.step == DAT_WINDOWS)
        windows(group.x, number, thread);
    else
        gram(group.x, number, thread);
}
