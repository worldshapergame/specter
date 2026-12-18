// How much light the picture of the sky sends down: the mean of its brightness as a surface facing up sees it. And how
// much of it is plain: gradients that are painted, with nothing in front of them (no clouds, no hills, no photograph's
// detail) - there the air's own light stands in for it (rays.slang skyBands).
import scene;
import random;

static const uint SIDE = 8;
static const uint EACH = 16;
// Of every so many of those places, one is looked at closely
static const uint CLOSELY = 4;
// How far apart three places are whose middle is told apart from a smooth change between the outer two, and how far
// apart the five are of which each is the darkest (in radians): so that single bright points, as painted stars or a
// painted sun, are not detail
static const float APART = 0.03;
static const float NEAR = 0.008;
// By how much of itself the middle must stand out, for the place to be more than a smooth change
static const float STANDS_OUT = 0.06;
// The share of the sky that may have detail and still be plain, and from where on it is not plain at all
static const float FEW = 0.04;
static const float MANY = 0.12;
// How much of the way to what each frame finds of it is gone in a frame
static const float FOLLOW = 0.1;
groupshared float parts[SIDE * SIDE];
groupshared uint busy;

// The darkest of five places close together about `along`
float steady(float3 along, float3 across, float3 down)
{
    float3 weights = float3(0.2126, 0.7152, 0.0722);
    float least = dot(skyAt(along), weights);
    least = min(least, dot(skyAt(normalize(along + NEAR * across)), weights));
    least = min(least, dot(skyAt(normalize(along - NEAR * across)), weights));
    least = min(least, dot(skyAt(normalize(along + NEAR * down)), weights));
    least = min(least, dot(skyAt(normalize(along - NEAR * down)), weights));
    return least;
}

[shader("compute")]
[numthreads(SIDE, SIDE, 1)]
void main(uint3 id : SV_DispatchThreadID, uint index : SV_GroupIndex)
{
    if (index == 0)
        busy = 0;
    GroupMemoryBarrierWithGroupSync();
    float sum = 0;
    uint detailed = 0;
    for (uint i = 0; i < EACH; i++)
    {
        float2 at = (id.xy + (float2(i % 4, i / 4) + 0.5) / 4) / SIDE;
        float3 along = leaving(float3(0, 0, 1), at);
        sum += dot(skyAt(along), float3(0.2126, 0.7152, 0.0722));
        if (i % CLOSELY != 0)
            continue;
        float3x3 axes = around(along);
        float3 across = axes[0], down = axes[1];
        float middle = steady(along, across, down);
        float sideways = steady(normalize(along - APART * across), across, down)
            + steady(normalize(along + APART * across), across, down) - 2 * middle;
        float upways = steady(normalize(along - APART * down), across, down)
            + steady(normalize(along + APART * down), across, down) - 2 * middle;
        if (max(abs(sideways), abs(upways)) > STANDS_OUT * max(middle, 1e-6))
            detailed++;
    }
    parts[index] = sum;
    InterlockedAdd(busy, detailed);
    GroupMemoryBarrierWithGroupSync();
    if (index != 0)
        return;
    float all = 0;
    for (uint i = 0; i < SIDE * SIDE; i++)
        all += parts[i];
    State* state = frame->state;
    state->skyMean = all / (EACH * SIDE * SIDE);
    float share = float(busy) / (SIDE * SIDE * EACH / CLOSELY);
    float plain = 1 - smoothstep(FEW, MANY, share);
    state->skyPlain = (frame->flags & FRAME_AFRESH) != 0 ? plain : lerp(state->skyPlain, plain, FOLLOW);
}
