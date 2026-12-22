// The spread, on both grids, before it is made waves: the share of a point's light that lands in each texel so far from
// the point's own (texels further than half a grid count from the other side, as the waves go round). The near grid
// has it out to NEAR_REACH texels, less and less over the last NEAR_TAPER; the far one has the rest, out to where light
// from anywhere in the picture can reach anywhere else in it. The texels next to a point's own are as sight.rs worked
// them out finely; the point's own share stays in its pixel (`Optics::own`), so not here.
import scene;
import sight;

float nearShare(float r)
{
    return 1 - smoothstep(NEAR_REACH - NEAR_TAPER, NEAR_REACH, r);
}

// The light in a square `wide` near texels a side around `middle` (in near texels from the point), from `steps` by
// `steps` places in it: the near grid's share of it, or the far one's.
float3 inSquare(float2 middle, float wide, uint steps, bool far)
{
    Optics* o = optics();
    float3 sum = 0;
    float step = wide / steps;
    for (uint i = 0; i < steps * steps; i++)
    {
        float2 p = middle + (float2(i % steps, i / steps) + 0.5 - steps * 0.5) * step;
        float r = length(p);
        float share = far ? 1 - nearShare(r) : nearShare(r);
        if (share > 0)
            sum += share * spreadAt(r * o->cellAngle, atan2(p.y, p.x), wide * o->cellAngle);
    }
    float side = step * o->cellAngle;
    return sum * side * side;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Optics* o = optics();
    bool near = id.y < NEAR_HIGH;
    uint wide = near ? NEAR_WIDE : FAR_WIDE, high = near ? NEAR_HIGH : FAR_HIGH;
    uint2 at = uint2(id.x, near ? id.y : id.y - NEAR_HIGH);
    if (at.x >= wide)
        return;
    int2 off = int2(at) - select(at >= uint2(wide, high) / 2, int2(wide, high), int2(0));
    float r = length(float2(off));
    float3 k = 0;
    if (near)
    {
        uint2 a = uint2(abs(off));
        if (all(a <= INNER))
        {
            uint most = max(a.x, a.y), least = min(a.x, a.y);
            if (most > 0)
            {
                float4 core = o->inner[most * (most + 1) / 2 + least];
                float angle = r * o->cellAngle;
                core.a = spreadTable(angle).a;
                k = shaped(core, angle, atan2(float(off.y), float(off.x)), o->cellAngle);
            }
        }
        else if (r < NEAR_REACH)
            k = inSquare(float2(off), 1, r < 16 ? 4 : 2, false);
    }
    else
    {
        int2 reach = (int2(FAR_WIDE, FAR_HIGH) - int2(o->farUsed)) / 2;
        if (all(abs(off) <= reach) && r * 4 > NEAR_REACH - NEAR_TAPER - 3)
            k = inSquare(float2(off) * 4, 4, 4, true);
    }
    float2* grid = near ? o->near : o->far;
    grid[at.y * wide + at.x] = k.rg;
    grid[wide * high + at.y * wide + at.x] = float2(k.b, 0);
}
