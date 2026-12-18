// The light to spread, onto both grids: each near texel the mean of its pixels, each far one of its 4 by 4 near texels.
// For a camera, the picture as it was is kept aside too (`Optics::before`), for what reads beside each pixel.
import scene;
import sight;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Optics* o = optics();
    if (any(id.xy >= o->farUsed))
        return;
    bool camera = (o->flags & OPTICS_CAMERA) != 0;
    uint s = o->cell;
    uint2 size = pictureSize();
    float3 whole = 0;
    for (uint t = 0; t < 16; t++)
    {
        uint2 texel = id.xy * 4 + uint2(t % 4, t / 4);
        float3 sum = 0;
        for (uint p = 0; p < s * s; p++)
        {
            uint2 pixel = texel * s + uint2(p % s, p / s);
            sum += spreading(pixel);
            if (camera && all(pixel < size))
                o->before[pixel.y * size.x + pixel.x] = float4(pictureAt(pixel), 1);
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
    o->far[id.y * FAR_WIDE + id.x] = whole.rg;
    o->far[FAR_WIDE * FAR_HIGH + id.y * FAR_WIDE + id.x] = float2(whole.b, 0);
}
