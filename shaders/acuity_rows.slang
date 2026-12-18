// An eye adapted to the dark sees less finely (sight.rs `night_blur`): the picture smeared as such an eye smears it, a
// Gaussian, along its rows into `Optics::before`; `acuity` smears that down its columns and takes of it as much as each
// place is smeared, as bright as it is around there.
import scene;
import sight;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Optics* o = optics();
    uint2 size = pictureSize();
    if (any(id.xy >= size))
        return;
    float sigma = o->acuity;
    int reach = min(int(ceil(3 * sigma)), 32);
    float3 sum = 0;
    float weights = 0;
    for (int i = -reach; i <= reach; i++)
    {
        uint x = uint(clamp(int(id.x) + i, 0, int(size.x) - 1));
        float w = exp(-0.5 * i * i / (sigma * sigma));
        sum += w * pictureRaw(uint2(x, id.y));
        weights += w;
    }
    o->before[id.y * size.x + id.x] = float4(sum / weights, 1);
}
