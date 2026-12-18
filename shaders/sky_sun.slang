// Where the sun is in the picture of the sky: the brightest of its squares of STEP by STEP texels. Many games draw their
// sun into the sky; where theirs moves, it is seen going (crates/specter-render/src/sky_sun.rs). (A square's mean, not a
// texel: a star is a point, and a sun is not.)
//
// Each group keeps its brightest, as one number that is the larger the brighter: the logarithm of its brightness above
// (2^-16 to 2^16, LEVELS a stop), its way below (two times WAY_BITS, folded onto an octahedron); the largest of all
// groups is kept in `State.skySun`.
import scene;

static const uint STEP = 4;
static const uint WAY_BITS = 9;
static const float LEVELS = 256;
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

groupshared uint most[64];

// A way, folded onto an octahedron and that onto a square, in two times WAY_BITS bits
uint folded(float3 way)
{
    float3 p = way / (abs(way.x) + abs(way.y) + abs(way.z));
    float2 at = p.xy;
    if (p.z < 0)
        at = (1 - abs(p.yx)) * float2(p.x >= 0 ? 1 : -1, p.y >= 0 ? 1 : -1);
    uint side = (1u << WAY_BITS) - 1;
    uint2 n = uint2(clamp(at * 0.5 + 0.5, 0, 1) * side + 0.5);
    return (n.y << WAY_BITS) | n.x;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID, uint index : SV_GroupIndex)
{
    uint key = 0;
    if (frame->sky >= 0)
    {
        Texture2D t = textures[NonUniformResourceIndex(frame->sky)];
        uint width, height;
        t.GetDimensions(width, height);
        uint2 at = id.xy * STEP + STEP / 2;
        uint side = width / 3;
        if (at.x < width && at.y < height && side > 0)
        {
            // The texel's way, as skyAt in shaders/scene.slang looks it up: picture `axis` along it, the next axis
            // right and the one after it up, a texel to spare all round
            uint axis = min(at.x / side, 2);
            float away = at.y >= side ? -1 : 1;
            float inner = 1 - 6.0 / width;
            float2 on = (float2(at % side) + 0.5) / side;
            float2 off = (on - 0.5) * 2 / inner;
            if (all(abs(off) <= 1))
            {
                float3 way = 0;
                way[axis] = away;
                way[(axis + 1) % 3] = off.x;
                way[(axis + 2) % 3] = -off.y;
                // (four looks between four texels each)
                float2 size = float2(width, height);
                float3 mean = 0;
                for (uint i = 0; i < 4; i++)
                {
                    float2 corner = float2(at) + float2(i & 1 ? 1 : -1, i & 2 ? 1 : -1);
                    mean += t.SampleLevel(smooth, corner / size, 0).rgb / 4;
                }
                float light = dot(mean, LUMA);
                if (light > 0)
                {
                    uint level = uint(clamp((log2(light) + 16) * LEVELS, 1, 8191));
                    key = (level << (2 * WAY_BITS + 1)) | folded(normalize(way));
                }
            }
        }
    }
    most[index] = key;
    GroupMemoryBarrierWithGroupSync();
    for (uint apart = 32; apart > 0; apart >>= 1)
    {
        if (index < apart)
            most[index] = max(most[index], most[index + apart]);
        GroupMemoryBarrierWithGroupSync();
    }
    if (index == 0 && most[0] != 0)
        InterlockedMax(frame->state->skySun, most[0]);
}
