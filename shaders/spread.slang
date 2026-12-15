// Spreads what was counted at each place over those next to it.
import scene;
import spots;

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= SPOT_COUNT)
        return;
    int3 size = int3(SPOTS);
    int3 here = int3(id.x % size.x, id.x / size.x % size.y, id.x / (size.x * size.y));
    float2 sum = 0;
    for (uint i = 0; i < 27; i++)
    {
        int3 off = int3(i % 3, i / 3 % 3, i / 9) - 1;
        int3 at = here + off;
        if (any(at < 0) || any(at >= size))
            continue;
        uint* spot = counted(spotAt(uint3(at)));
        int3 share = 2 - abs(off);
        sum += share.x * share.y * share.z * float2(spot[0], spot[1]);
    }
    *spread(id.x) = sum;
}
