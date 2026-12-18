// What the ghosts of a camera's lens draw of the picture's light, a far texel each (sight.rs `ghosts`): each ghost of a
// place's light is an image of the iris round a place on the line from the picture's middle through it, so many times
// as far out. So what one draws here is its share of the light averaged over a disc as wide as it over that many times,
// round the place it comes from (from `Optics::ghostLight`'s levels, between them). The sun's are drawn sharp, apart.
import scene;
import sight;

// Of a level of the ghosts' light, between its texels: nothing beyond the picture.
float3 ghostTexels(uint level, float2 at)
{
    Optics* o = optics();
    uint2 used = (o->farUsed + (1u << level) - 1) >> level;
    float2 low = floor(at);
    float2 f = at - low;
    float3 sum = 0;
    for (uint i = 0; i < 4; i++)
    {
        int2 t = int2(low) + int2(i % 2, i / 2);
        float w = (i % 2 == 0 ? 1 - f.x : f.x) * (i / 2 == 0 ? 1 - f.y : f.y);
        if (all(t >= 0) && all(t < int2(used)))
            sum += w * o->ghostLight[ghostLevel(level) + t.y * (GHOST_WIDE >> level) + t.x].rgb;
    }
    return sum;
}

// The picture's light averaged over a disc so wide (pixels, radius) round a place (pixels).
float3 lightAround(float2 pixel, float radius)
{
    Optics* o = optics();
    float texel = 4 * o->cell;
    // (a square as large as the disc)
    float level = clamp(log2(1.772 * radius / texel), 0, GHOST_LEVELS - 1);
    uint low = uint(level);
    uint high = min(low + 1, GHOST_LEVELS - 1);
    float3 a = ghostTexels(low, pixel / (texel * (1u << low)) - 0.5);
    float3 b = ghostTexels(high, pixel / (texel * (1u << high)) - 0.5);
    return lerp(a, b, level - low);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Optics* o = optics();
    if (any(id.xy >= o->farUsed))
        return;
    float2 size = float2(pictureSize());
    float2 middle = size / 2;
    float2 here = (float2(id.xy) + 0.5) * 4 * o->cell - middle;
    float perTangent = size.x / (2 * length(frame->eye.right));
    float3 sum = 0;
    for (uint g = 0; g < o->ghostCount; g++)
    {
        float4 where = o->ghosts[2 * g];
        if (abs(where.x) < 1e-4)
            continue;
        sum += o->ghosts[2 * g + 1].rgb * lightAround(middle + here / where.x, where.y / abs(where.x) * perTangent);
    }
    o->ghostImage[id.y * GHOST_WIDE + id.x] = float4(sum, 0);
}
