// Makes one light of all that shines about one place, for each such place.
import scene;
import spectral;
import random;
import rays;
import cells;

// How near what the viewer holds gets to a wall, in meters
static const float LAST = 0.05;

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint group = id.x;
    Bands whole = Bands(0);
    float bright = 0, dense = 0, square = 0;
    float3 middle = 0, first = 0;
    // Some of the places, the brighter the more
    uint picked[SPARKS];
    Random random = Random(uint2(group, 0), frame->number, 9);
    for (uint four = 0; four * 4 < frame->emberCount; four++)
    {
        uint4 groups = frame->groups[four];
        if (all(groups != group))
            continue;
        for (uint i = 0; i < 4; i++)
        {
            uint at = four * 4 + i;
            if (groups[i] != group || at >= frame->emberCount)
                continue;
            Ember ember = frame->embers[at];
            Bands light = unpackBands(ember.light);
            float much = light.brightness();
            if (bright == 0)
                first = ember.place;
            whole = whole + light;
            bright += much;
            float3 apart = ember.place - first;
            middle += much * apart;
            // (a triangle is as far from its own middle as 2/9 of what it covers, on average and squared)
            square += much * (dot(apart, apart) + ember.area * (2.0 / 9));
            dense += much * much / max(ember.area, 1e-6);
            for (uint spark = 0; spark < SPARKS; spark++)
                if (random.next() * bright < much)
                    picked[spark] = at;
        }
    }
    if (bright <= 0)
        return;
    middle /= bright;
    // As much as a round, even disc covers whose parts are as far from its middle
    square = max(square / bright - dot(middle, middle), 1e-6);
    float covers = 2 * PI * square;
    middle += first;
    // (no more than they cover if none lies over another, all as bright as where most of their light comes from)
    covers = min(covers, bright * bright / max(dense, 1e-20));
    Glow glow = {};
    if ((group & GROUP_FLAMES) != 0)
    {
        float by = frame->flaming(whole.most() / covers / frame->flame);
        whole = whole * by;
        bright *= by;
    }
    glow.strength = whole;
    glow.bright = bright;
    glow.square = covers / PI;
    for (uint spark = 0; spark < SPARKS; spark++)
    {
        glow.sparks[spark].place = frame->embers[picked[spark]].place;
        glow.sparks[spark].flat = frame->embers[picked[spark]].flat;
    }
    glow.radius = 2 * sqrt(square);
    glow.held = (group & GROUP_HELD) != 0 ? 1 : 0;
    if (glow.held != 0)
    {
        // What is drawn over everything may be inside a wall: then it is as far before it as there is room
        float3 eye = frame->eye.position;
        float3 out = middle - eye;
        float far = max(length(out), 1e-3);
        Hit hit = trace(eye, out / far, 0, LAYER_WORLD, 0);
        float room = hit.any ? max(hit.distance - LAST * frame->unitsPerMeter, 0) : far;
        if (room < far)
        {
            float by = room / far;
            middle = eye + out * by;
            for (uint spark = 0; spark < SPARKS; spark++)
                glow.sparks[spark].place = eye + (glow.sparks[spark].place - eye) * by;
        }
    }
    glow.middle = middle;
    uint at;
    InterlockedAdd(frame->state->glows, 1, at);
    frame->glows[at] = glow;
}
