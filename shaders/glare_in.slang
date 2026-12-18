// The light to spread, onto both grids: each near texel the mean of its pixels, each far one of its 4 by 4 near texels.
// For a camera, the picture as it was is kept aside too (`Optics::before`), for what reads beside each pixel; and the
// light its lens's ghosts are of, a far texel each, and averaged over squares 2, 4 and 8 of them wide.
import scene;
import sight;

groupshared float3 ghostSums[64];

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID, uint3 local : SV_GroupThreadID)
{
    Optics* o = optics();
    bool inside = all(id.xy < o->farUsed);
    bool camera = (o->flags & OPTICS_CAMERA) != 0;
    uint s = o->cell;
    uint2 size = pictureSize();
    float3 whole = 0;
    if (inside)
    {
        for (uint t = 0; t < 16; t++)
        {
            uint2 texel = id.xy * 4 + uint2(t % 4, t / 4);
            float3 sum = 0;
            for (uint p = 0; p < s * s; p++)
            {
                uint2 pixel = texel * s + uint2(p % s, p / s);
                sum += spreading(pixel);
                if (camera && all(pixel < size))
                    o->before[pixel.y * size.x + pixel.x] = float4(pictureAt(pixel) + overAt(pixel), 1);
            }
            sum /= s * s;
            if (all(texel < o->nearUsed))
            {
                o->near[texel.y * NEAR_WIDE + texel.x] = sum.rg;
                o->near[NEAR_WIDE * NEAR_HIGH + texel.y * NEAR_WIDE + texel.x] = float2(sum.b, 0);
            }
            whole += sum;
        }
        whole /= 16;
        if (any(whole > 0))
            o->state[2] = 1;
        o->far[id.y * FAR_WIDE + id.x] = whole.rg;
        o->far[FAR_WIDE * FAR_HIGH + id.y * FAR_WIDE + id.x] = float2(whole.b, 0);
    }
    if ((o->flags & OPTICS_GHOSTS) == 0)
        return;
    if (all(id.xy < uint2(GHOST_WIDE, GHOST_HIGH)))
        o->ghostLight[id.y * GHOST_WIDE + id.x] = float4(whole, 0);
    uint me = local.y * 8 + local.x;
    ghostSums[me] = whole;
    for (uint level = 1; level < GHOST_LEVELS; level++)
    {
        GroupMemoryBarrierWithGroupSync();
        uint step = 1u << level, half = step / 2;
        bool first = local.x % step == 0 && local.y % step == 0;
        float3 sum = 0;
        if (first)
            sum = (ghostSums[me] + ghostSums[me + half] + ghostSums[me + half * 8] + ghostSums[me + half * 9]) / 4;
        GroupMemoryBarrierWithGroupSync();
        if (first)
        {
            ghostSums[me] = sum;
            uint2 at = id.xy >> level;
            if (all(at < uint2(GHOST_WIDE, GHOST_HIGH) >> level))
                o->ghostLight[ghostLevel(level) + at.y * (GHOST_WIDE >> level) + at.x] = float4(sum, 0);
        }
    }
}
