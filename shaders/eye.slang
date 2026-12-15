// How much of the picture is how bright, and where: what the eye gets used to.
import scene;
import spots;
import eye_steps;

// One of so many pixels, across and down, is looked at
static const uint EVERY = 4;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 size = frame->cleaned != 0 ? frame->shown : frame->size;
    uint2 pixel = id.xy * EVERY + EVERY / 2;
    if (any(pixel >= size))
        return;
    float3 c = narrow(frame->cleaned != 0 ? clean[pixel].rgb : light[pixel].rgb) / frame->held;
    float bright = dot(c, float3(0.2126, 0.7152, 0.0722));
    float step = bright > 0 ? (log2(bright) - DARKEST) * ((STEPS - 2) / (BRIGHTEST - DARKEST)) + 1 : 0;
    // (what is in the middle counts for more: that is where one looks)
    float2 at = (float2(pixel) + 0.5) / float2(size);
    float2 off = at * 2 - 1;
    uint weight = 1 + uint(3 * saturate(1 - dot(off, off)) + 0.5);
    InterlockedAdd(frame->meter[uint(clamp(step, 0, STEPS - 1))], weight);

    float shown = bright * frame->exposure;
    if (!(shown > 0.5))
        return;
    float level = min(log2(shown) + 1, SPOTS.z - 1);
    uint* spot = counted(spotAt(uint3(uint2(at * float2(SPOTS.xy)), uint(level + 0.5))));
    InterlockedAdd(spot[0], 1);
    InterlockedAdd(spot[1], uint(level * SPOT_PARTS + 0.5));
}
