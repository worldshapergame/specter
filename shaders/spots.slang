// How bright it is around each place of the picture, apart for places of another brightness. An eye gets used to the
// light piece by piece: around a flame it does so for the flame, and the room beside it stays as it is.
import scene;
import eye_steps;

// Across, down, and for each power of two of brightness from half of white on: nothing darker needs it
static const uint3 SPOTS = uint3(32, 18, 16);
static const uint SPOT_COUNT = SPOTS.x * SPOTS.y * SPOTS.z;
static const float SPOT_PARTS = 64;

// So many powers of two over half of white is what is bright comes to be in the end, however bright it is; and this much
// of what it is beyond.
static const float MOST = 0.3;
static const float LEFT = 0.08;

uint spotAt(uint3 spot)
{
    return spot.x + SPOTS.x * (spot.y + SPOTS.y * spot.z);
}

// How many of the pixels looked at are there, and the sum of how bright they are: first as counted, then spread out.
uint* counted(uint spot)
{
    return frame->meter + METERED + 2 * spot;
}

float2* spread(uint spot)
{
    return (float2*)(frame->meter + METERED + 2 * SPOT_COUNT) + spot;
}

// What light is multiplied by where it is `bright` times white, at a place in the picture from 0 to 1.
float adapted(float2 at, float bright)
{
    if (bright <= 0.5)
        return 1;
    float level = log2(bright);
    float3 spot = float3(at * float2(SPOTS.xy) - 0.5, level + 1);
    float3 low = floor(spot);
    float3 part = spot - low;
    // How bright it is around, at the power of two below and the one above: each the mean of what was counted there
    float2 sums[2] = { float2(0), float2(0) };
    for (uint corner = 0; corner < 8; corner++)
    {
        uint3 up = corner >> uint3(0, 1, 2) & 1;
        float2 share = select(up.xy == 1, part.xy, 1 - part.xy);
        uint at = spotAt(uint3(clamp(low + float3(up), 0, float3(SPOTS - 1))));
        sums[up.z] += spread(at)[0] * (share.x * share.y);
    }
    if (sums[0].x <= 0 && sums[1].x <= 0)
        return 1;
    float below = sums[0].x > 0 ? sums[0].y / sums[0].x : sums[1].y / sums[1].x;
    float above = sums[1].x > 0 ? sums[1].y / sums[1].x : below;
    // and between the two evenly, not by how many were counted in each: where fewer are brighter (round any light, whose
    // spread falls with the square of the distance), the mean would leap towards the brighter in the last part of each
    // power of two, faster than light rises there, and brighter light would be shown darker, in rings round it
    float around = lerp(below, above, part.z) / SPOT_PARTS;
    float comes = MOST * (1 - exp(-around / MOST)) + LEFT * around;
    return exp2(min(comes - around, 0) * saturate(level + 1));
}
