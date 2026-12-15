// Draws the lamps the viewer holds back towards them where a wall is in the way, as a hand is.
import scene;
import surface;
import rays;

// As near as a hand gets to a wall of its own will, how far the viewer's own body reaches, and how near the lamp gets to
// the wall at last: in meters
static const float ROOM = 0.75;
static const float FRONT = 0.25;
static const float LAST = 0.05;

[shader("compute")]
[numthreads(1, 1, 1)]
void main()
{
    for (uint i = frame->lampsFixed; i < frame->lampCount; i++)
    {
        if (frame->lamps[i].carried == 0)
            continue;
        float3 eye = frame->eye.position;
        float3 out = frame->lamps[i].place - eye;
        float whole = max(length(out), 1e-3);
        float3 along = out / whole;
        Hit hit = trace(eye, along, 0, LAYER_WORLD, 0);
        float space = hit.any ? hit.distance : 1e7;
        float meter = frame->unitsPerMeter;
        float wanted = min(whole, max(space - ROOM * meter, FRONT * meter));
        // A hand takes a moment, but never goes through the wall
        float* held = &frame->state->held[(frame->lamps[i].carried - 1) % HANDS];
        float now = *held > 0 ? lerp(*held, wanted, 0.2) : wanted;
        now = clamp(now, 0, max(space - LAST * meter, 0));
        *held = now;
        frame->lamps[i].place = eye + along * now;
    }
}
