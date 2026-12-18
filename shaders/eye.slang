// How much of the picture is how bright, and where, and how brightly it is lit: what the eye gets used to.
import scene;
import spots;
import eye_steps;

// One of so many pixels, across and down, is looked at
static const uint EVERY = 4;

uint stepOf(float bright)
{
    float step = bright > 0 ? (log2(bright) - DARKEST) * ((STEPS - 2) / (BRIGHTEST - DARKEST)) + 1 : 0;
    return uint(clamp(step, 0, STEPS - 1));
}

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
    // (what is in the middle counts for more: that is where one looks)
    float2 at = (float2(pixel) + 0.5) / float2(size);
    float2 off = at * 2 - 1;
    uint weight = 1 + uint(3 * saturate(1 - dot(off, off)) + 0.5);
    InterlockedAdd(frame->meter[stepOf(bright)], weight);

    // How brightly it is lit there: as bright as a white surface would be, which is what of the light falling on it a
    // surface sends back over how much of it that is. Only where a surface is seen: the sky and what glows say nothing
    // of it, nor what sends back too little to tell; and only where it sends most of it back to all sides, as a matte
    // surface does: a mirror (water, glass, metal) tells only of the light from one way, not of all that falls on it.
    uint2 traced = min(pixel * frame->size / size, frame->size - 1);
    float3 matte = narrow(diffuseGuide[traced]);
    float3 back = matte + narrow(specularGuide[traced]);
    float sent = dot(back, float3(0.2126, 0.7152, 0.0722));
    bool spread = dot(matte, float3(0.2126, 0.7152, 0.0722)) > 0.5 * sent;
    if (depthGuide[traced] > 0 && sent > 0.02 && spread && bright > 0)
    {
        uint step = stepOf(bright / sent);
        InterlockedAdd(frame->meter[STEPS + step], weight);
        // And its colour: of each of red, green and blue, all the light that came back over all that white light would
        // have, summed before they are divided. (Divided at each pixel, what sends back little of one, as a yellow
        // little blue, tells of it from that little and from the gloss beside it, which sends back all alike: the
        // light would be taken as bluer than it is)
        // (rounded up or down as a pixel's place has it, Jimenez's gradient noise: rounded alike, as all of a plain wall
        // would be, what sends back little of one would be counted as a few shades too many or too few of it)
        float scale = SHADES * weight * exp2(-middleOf(step));
        float by = frac(52.9829189 * frac(dot(float2(pixel), float2(0.06711056, 0.00583715))));
        for (uint i = 0; i < 3; i++)
        {
            InterlockedAdd(frame->meter[(2 + i) * STEPS + step], uint(min(c[i] * scale, 8 * SHADES * weight) + by));
            InterlockedAdd(frame->meter[(5 + i) * STEPS + step], uint(back[i] * SHADES * weight + by));
        }
    }

    float shown = bright * frame->exposure;
    if (!(shown > 0.5))
        return;
    float level = min(log2(shown) + 1, SPOTS.z - 1);
    uint* spot = counted(spotAt(uint3(uint2(at * float2(SPOTS.xy)), uint(level + 0.5))));
    InterlockedAdd(spot[0], 1);
    InterlockedAdd(spot[1], uint(level * SPOT_PARTS + 0.5));
}
