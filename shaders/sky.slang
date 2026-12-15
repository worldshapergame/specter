// How much light the picture of the sky sends down: the mean of its brightness as a surface facing up sees it.
import scene;
import random;

static const uint SIDE = 8;
static const uint EACH = 16;
groupshared float parts[SIDE * SIDE];

[shader("compute")]
[numthreads(SIDE, SIDE, 1)]
void main(uint3 id : SV_DispatchThreadID, uint index : SV_GroupIndex)
{
    float sum = 0;
    for (uint i = 0; i < EACH; i++)
    {
        float2 at = (id.xy + (float2(i % 4, i / 4) + 0.5) / 4) / SIDE;
        sum += dot(skyAt(leaving(float3(0, 0, 1), at)), float3(0.2126, 0.7152, 0.0722));
    }
    parts[index] = sum;
    GroupMemoryBarrierWithGroupSync();
    if (index != 0)
        return;
    float all = 0;
    for (uint i = 0; i < SIDE * SIDE; i++)
        all += parts[i];
    frame->state->skyMean = all / (EACH * SIDE * SIDE);
}
