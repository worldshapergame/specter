// What the optics need to know of the scene, once a frame: how much of the sun's disc the eye sees (from 64 places on
// it), and how near what lies in the middle of the picture is, for a camera to focus on (the middle one of 64 places in
// the middle twentieth of the picture).
import scene;
import random;
import rays;
import sight;

static const uint TRIES = 64;
groupshared float seen[TRIES];
groupshared float nearnesses[TRIES];

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Optics* o = optics();
    uint i = id.x;
    float through = 0;
    if ((o->flags & OPTICS_SUN) != 0)
    {
        float3 eye = frame->eye.position;
        float3x3 axes = around(frame->sunTowards);
        float angle = 2.399963 * i, out = frame->sunRadius * sqrt((i + 0.5) / TRIES);
        float3 along = normalize(frame->sunTowards + (axes[0] * cos(angle) + axes[1] * sin(angle)) * out);
        through = passageOfSky(eye, along, LAYER_WORLD | LAYER_HELD);
        if (through > 0)
            through *= passage(eye, along, 1e7, LAYER_FAR);
    }
    seen[i] = through;
    // The middle twentieth: a square 0.224 of the picture across and down
    float2 at = 0.5 + (float2(i % 8, i / 8) + 0.5 - 4) / 8 * 0.224;
    float near = nearness(uint2(at * float2(pictureSize())));
    nearnesses[i] = near;
    GroupMemoryBarrierWithGroupSync();
    uint below = 0;
    float sum = 0;
    for (uint j = 0; j < TRIES; j++)
    {
        float other = nearnesses[j];
        below += other < near || (other == near && j < i) ? 1 : 0;
        sum += seen[j];
    }
    if (below == TRIES / 2)
        o->state[1] = near;
    if (i == 0)
    {
        o->state[0] = sum / TRIES;
        // (nothing spread yet: glare_in says if there is)
        o->state[2] = 0;
    }
}
