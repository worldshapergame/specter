// How much of the picture is how bright: what the eye gets used to. The steps match specter-core's eye.rs.
import scene;

static const uint STEPS = 128;
static const float DARKEST = -22;
static const float BRIGHTEST = 20;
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
    float3 c = (frame->cleaned != 0 ? clean[pixel].rgb : light[pixel].rgb) / frame->held;
    float bright = dot(c, float3(0.2126, 0.7152, 0.0722));
    float step = bright > 0 ? (log2(bright) - DARKEST) * ((STEPS - 2) / (BRIGHTEST - DARKEST)) + 1 : 0;
    // (what is in the middle counts for more: that is where one looks)
    float2 off = (float2(pixel) + 0.5) / float2(size) * 2 - 1;
    uint weight = 1 + uint(3 * saturate(1 - dot(off, off)) + 0.5);
    InterlockedAdd(frame->meter[uint(clamp(step, 0, STEPS - 1))], weight);
}
