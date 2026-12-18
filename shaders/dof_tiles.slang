// For a camera's depth of field, in each 16 by 16 square of the picture: how far the lens blurs anything in it at most
// (how far `dof` has to look for what is blurred over each pixel), and the picture averaged over squares 2, 4 and 8
// pixels wide, for `dof` to take what lies around a place it looks at, where it looks at few. With each average, how
// far what is in it is blurred: by how bright each part of it is (as `.a` of the first of two, times its brightness),
// so that a small bright thing among others is blurred as far as it is itself; and by how much of the square each part
// is (`.x` of the second), for how much the square stands for of what covers a pixel. (`dofLevel` in sight.slang)
import scene;
import sight;

groupshared float most[256];
groupshared float4 averaged[256];
groupshared float spreads[256];

[shader("compute")]
[numthreads(16, 16, 1)]
void main(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID, uint index : SV_GroupIndex)
{
    Optics* o = optics();
    uint2 size = pictureSize();
    uint2 pixel = min(id.xy, size - 1);
    float blur = blurOf(pixel);
    most[index] = all(id.xy < size) ? abs(blur) : 0;
    float3 here = max(pictureRaw(pixel), 0);
    averaged[index] = float4(here, brightness(here) * blur);
    spreads[index] = blur;
    uint tiles = (size.x + 15) / 16;
    uint2 tile = group.xy;
    for (uint step = 128; step > 0; step /= 2)
    {
        GroupMemoryBarrierWithGroupSync();
        if (index < step)
            most[index] = max(most[index], most[index + step]);
    }
    if (index == 0)
        o->tiles[tile.y * tiles + tile.x] = float4(most[0], 0, 0, 0);
    // Each level from the one before: 8 by 8 of 2 by 2 pixels, then 4 by 4, then 2 by 2
    for (uint level = 1; level <= 3; level++)
    {
        GroupMemoryBarrierWithGroupSync();
        uint wide = 16 >> level, from = wide * 2;
        float4 sum = 0;
        float spread = 0;
        uint2 t = uint2(index % wide, index / wide);
        if (index < wide * wide)
            for (uint k = 0; k < 4; k++)
            {
                uint2 f = t * 2 + uint2(k & 1, k >> 1);
                sum += averaged[f.y * from + f.x];
                spread += spreads[f.y * from + f.x];
            }
        GroupMemoryBarrierWithGroupSync();
        if (index < wide * wide)
        {
            averaged[t.y * wide + t.x] = sum / 4;
            spreads[t.y * wide + t.x] = spread / 4;
            uint at = dofLevel(level, size) + 2 * ((tile.y * wide + t.y) * tiles * wide + tile.x * wide + t.x);
            o->tiles[at] = sum / 4;
            o->tiles[at + 1] = float4(spread / 4, 0, 0, 0);
        }
    }
}
