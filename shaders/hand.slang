// Puts the lamps the viewer holds where a hand would: past their own arms and what else they hold, which would stand in
// the light, and back towards them where a wall is in the way. And before that finds what the eye is in.
import scene;
import random;
import surface;
import rays;

// As near as a hand gets to a wall of its own will, how far the viewer's own body reaches, and how near the lamp gets to
// the wall at last: in meters
static const float ROOM = 0.75;
static const float FRONT = 0.25;
static const float LAST = 0.05;
// As far ahead as they may have something in their hands, how far around the lamp's way that is looked for, and how far
// past it the lamp is held
static const float REACH = 1.5;
static const float AROUND = 0.3;
static const float PAST = 0.03;
static const uint RINGS = 4;
static const uint ON_RING = 8;

// How far from the eye a lamp has to be for the viewer's own body to leave its beam alone. Looked for from ahead: what is
// met first is what reaches furthest.
float pastBody(Lamp lamp, float3 eye, float3 along, float least)
{
    float meter = frame->unitsPerMeter;
    // How far ahead its beam is as wide as far
    float narrow = lamp.throws != 0 ? length(lamp.right) : lamp.outer / sqrt(max(1 - lamp.outer * lamp.outer, 1e-6));
    float3x3 axes = around(along);
    float most = least;
    for (uint i = 0; i < RINGS * ON_RING; i++)
    {
        float wide = AROUND * meter * float(i / ON_RING) / (RINGS - 1);
        float angle = 2 * PI * float(i % ON_RING) / ON_RING;
        float3 from = eye + along * (REACH * meter) + (axes[0] * cos(angle) + axes[1] * sin(angle)) * wide;
        Hit hit = trace(from, -along, 0, LAYER_OWN, 0);
        if (hit.any)
            most = max(most, (REACH + PAST) * meter - hit.distance - wide * narrow);
    }
    return most;
}

// How many ways round the eye it looks at once for what it is in
static const uint ROUND_EYE = 32;

groupshared uint nearestFace;

// What the eye is in. Of the faces of media that the eye sees first in any of so many ways evenly round it, the nearest
// says: from the side such a face is met on, a ray goes out of its medium or into it, and so the eye is in it or not.
// Found anew each frame from nothing kept, so the first frame of a map knows it as well as any. (An eye in water that
// sees no face of it in any of those ways, as in a flooded tunnel under rock, is taken to be in air: must be made
// universal)
void findEyeIn(uint lane)
{
    if (lane == 0)
        nearestFace = 0xffffffff;
    GroupMemoryBarrierWithGroupSync();
    float3 eye = frame->eye.position;
    float up = 1 - (2 * lane + 1) / float(ROUND_EYE);
    float wide = sqrt(max(1 - up * up, 0));
    float angle = lane * 2.39996323;
    float3 along = float3(wide * cos(angle), wide * sin(angle), up);
    StopsAtAll passing = {};
    Hit hit = find(eye, along, 0, LAYER_WORLD, 0, passing);
    uint material = 0;
    float3 flat = 0;
    bool leaves = false;
    uint key = 0xffffffff;
    if (hit.any)
    {
        material = materialOf(hit.instance, hit.part);
        uint flags = frame->materials[material].flags;
        if ((flags & MATERIAL_MEDIUM) != 0)
        {
            flat = hit.flat();
            leaves = leavesMedium(flags, frame->materials[material].tintByAlpha, hit.triangle, flat, along);
            key = asuint(hit.distance) & ~(ROUND_EYE - 1) | lane;
        }
    }
    InterlockedMin(nearestFace, key);
    GroupMemoryBarrierWithGroupSync();
    uint nearest = nearestFace;
    if (nearest == 0xffffffff ? lane != 0 : (nearest & (ROUND_EYE - 1)) != lane)
        return;
    State* state = frame->state;
    state->eyeIn = leaves ? material + 1 : 0;
    state->eyeAt = eye + along * hit.distance;
    // (the ray met the side that faces it)
    state->eyeOut = packDirection(dot(flat, along) < 0 ? -flat : flat);
}

[shader("compute")]
[numthreads(ROUND_EYE, 1, 1)]
void main(uint lane : SV_GroupIndex)
{
    findEyeIn(lane);
    if (lane != 0)
        return;
    for (uint i = frame->lampsFixed; i < frame->lampCount; i++)
    {
        if (frame->lamps[i].carried == 0)
            continue;
        float3 eye = frame->eye.position;
        float3 out = frame->lamps[i].place - eye;
        float whole = max(length(out), 1e-3);
        float3 along = out / whole;
        whole = pastBody(frame->lamps[i], eye, along, whole);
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
