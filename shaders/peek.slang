// Tells pictures apart by what they show: adds up a number for each of their places into four, which are the same only
// for the same pictures. Those name what is kept on disk of them (crates/specter-render/src/shelf.rs).

struct Job
{
    uint* to; // four of them
    int texture;
    uint which; // the first picture that is told apart, or the second
};

// What is larger is looked at in a smaller level
static const uint MOST = 512;
static const uint SIDE = 8;

[[vk::push_constant]] ConstantBuffer<Job> job;
[[vk::binding(0, 0)]] Texture2D<float4> textures[];

groupshared uint sums[4];

uint mixed(uint x)
{
    x = (x ^ x >> 16) * 0x85ebca6b;
    x = (x ^ x >> 13) * 0xc2b2ae35;
    return x ^ x >> 16;
}

[shader("compute")]
[numthreads(SIDE, SIDE, 1)]
void main(uint3 id : SV_DispatchThreadID, uint index : SV_GroupIndex)
{
    if (index == 0)
        for (uint i = 0; i < 4; i++)
            sums[i] = 0;
    GroupMemoryBarrierWithGroupSync();
    Texture2D<float4> t = textures[job.texture];
    uint2 size;
    uint levels;
    t.GetDimensions(0, size.x, size.y, levels);
    uint level = 0;
    while (level + 1 < levels && max(size.x, size.y) >> level > MOST)
        level++;
    size = max(size >> level, 1);
    // (one that has no smaller levels is looked at here and there)
    uint2 at = id.xy * ((size + MOST - 1) / MOST);
    if (all(at < size))
    {
        uint4 parts = uint4(round(saturate(t.Load(int3(at, level))) * 255));
        uint value = parts.x | parts.y << 8 | parts.z << 16 | parts.w << 24;
        uint place = mixed((id.y << 16 | id.x) + job.which * 0x9e3779b9 + 1);
        for (uint i = 0; i < 4; i++)
            InterlockedAdd(sums[i], mixed(mixed(value + i * 0x3c6ef372) + place * (2 * i + 1)));
    }
    GroupMemoryBarrierWithGroupSync();
    if (index == 0)
        for (uint i = 0; i < 4; i++)
            InterlockedAdd(job.to[i], sums[i]);
}
