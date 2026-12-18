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

// How far the eye may go in a frame and still be followed through the faces it goes through, in meters. Further, what
// it is in is looked for anew
static const float JUMP = 2;
// In so many frames in a row the nearest face seen says, from away from it, that the eye is not in what it is taken to be
// in, before it is not
static const uint DOUBT = 4;

// How far off a face a ray that leaves it begins: as outOf has it
float leave(float3 place)
{
    return dot(outOf(place, float3(0, 0, 1)) - place, float3(0, 0, 1));
}

// The eye, moved as little as takes it as far off a face of a medium as rays leave one by, to the `side` of it that it
// is found on, where it is nearer to the face than twice that: so no ray from the eye meets that face as if from the
// other side, and the eye is in what all of them begin in
float3 offFace(float3 eye, float3 at, float3 side)
{
    float off = leave(at);
    float beyond = dot(eye - at, side);
    return abs(beyond) < 2 * off ? eye + side * max(off - beyond, 0) : eye;
}

// Of the faces of media that the eye went through on its way from where it was, the last that it is further past than
// rays leave a face by: nearer, it is as much on the one side as on the other, and stays in what it was in. What the
// eye is in past that face (0 air, else the medium's material, 1 more), where it is, and its normal on the side the eye
// is on now
struct Crossing
{
    bool any;
    uint into;
    float3 at;
    float3 side;
};

Crossing crossing(float3 was, float3 eye)
{
    Crossing last = {};
    float3 way = eye - was;
    float whole = length(way);
    if (whole <= 0)
        return last;
    float3 along = way / whole;
    RayDesc ray;
    ray.Origin = was;
    ray.Direction = along;
    ray.TMin = 0;
    ray.TMax = whole;
    float latest = -1;
    float past = whole - leave(eye);
    RayQuery<RAY_FLAG_CULL_OPAQUE> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, LAYER_WORLD, ray);
    while (query.Proceed())
    {
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE)
            continue;
        uint instance = query.CandidateInstanceID(), part = query.CandidateGeometryIndex();
        uint material = materialOf(instance, part);
        Material* m = frame->materials + material;
        float at = query.CandidateTriangleRayT();
        // (of a medium's face and its turned copy, the one that faces the way, as waterOn has it)
        if ((m.flags & MATERIAL_MEDIUM) == 0 || !query.CandidateTriangleFrontFace() || at <= latest || at > past)
            continue;
        uint triangle = query.CandidatePrimitiveIndex();
        float3 flat = surfaceAt(instance, part, triangle, query.CandidateTriangleBarycentrics(),
            query.CandidateObjectToWorld3x4()).flat;
        latest = at;
        last.any = true;
        last.into = leavesMedium(m.flags, m.tintByAlpha, triangle, flat, along) ? 0 : material + 1;
        last.at = was + along * at;
        last.side = dot(flat, along) > 0 ? flat : -flat;
    }
    return last;
}

// What the eye is in. It changes only where the eye goes through a face of a medium on its own way from where it was a
// frame ago, by the side it goes through that face on. Where nothing is known of that (the first frame of a scene, or
// the eye went further than JUMP), the faces of media that the eye sees first in any of so many ways evenly round it
// say it: the nearest, by the side it is met on. Faces seen elsewhere, which may show a medium on the side it is not
// on, do not make it change in a moment; but where the eye went by a way no face was on (through a wall, as a ghost
// does), the nearest face, seen from away from it for DOUBT frames in a row, says it: from inside a medium, the eye is in
// that; from outside the very medium the eye is taken to be in, it is not in that. The face it is decided by, or the
// one seen nearest, moves the eye's rays off itself to the eye's side, so they cannot meet it as if from the other side,
// wherever on the face the eye is. (Not yet: a face that moves through an eye that stays, as water rising; and an eye
// in water that is looked for anew and sees no face of it, as in a flooded tunnel under rock, is taken to be in air.
// Must be made universal)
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
    bool seen = nearest != 0xffffffff;
    uint found = leaves ? material + 1 : 0;
    float3 at = eye + along * hit.distance;
    // (the ray met the side that faces it: the eye is on the other)
    float3 away = dot(flat, along) < 0 ? -flat : flat;
    // What the eye was in a frame ago, if that was of this scene and it has not gone far since
    uint before = state->eyeIn;
    bool follows = state->eyeKnown != 0 && (frame->flags & FRAME_AFRESH) == 0
        && length(eye - state->eyeWas) <= JUMP * frame->unitsPerMeter
        && (before == 0 || (frame->materials[max(before, 1) - 1].flags & MATERIAL_MEDIUM) != 0);
    Crossing crossed = {};
    if (follows)
        crossed = crossing(state->eyeWas, eye);
    float3 from = eye;
    bool doubts = false;
    if (crossed.any)
    {
        state->eyeIn = crossed.into;
        state->eyeAt = crossed.at;
        state->eyeOut = packDirection(crossed.into != 0 ? -crossed.side : crossed.side);
        from = offFace(eye, crossed.at, crossed.side);
    }
    else if (follows)
    {
        // In what it was in. The nearest face seen, if it says so too, is where that medium's surface is now; if it
        // says otherwise, the eye is on it, as much on the one side as on the other, and is taken to its own
        if (seen && found == before)
        {
            if (found != 0)
            {
                state->eyeAt = at;
                state->eyeOut = packDirection(away);
            }
            from = offFace(eye, at, -away);
        }
        else if (seen)
        {
            // (a face of something else, seen from outside, says nothing of what the eye is in)
            bool says = found != 0 || material + 1 == before;
            doubts = says && hit.distance > 4 * leave(at);
            if (doubts && state->eyeDoubt + 1 >= DOUBT)
            {
                state->eyeIn = found;
                state->eyeAt = at;
                state->eyeOut = packDirection(away);
                from = offFace(eye, at, -away);
                doubts = false;
            }
            else
                from = offFace(eye, at, away);
        }
    }
    else
    {
        state->eyeIn = found;
        state->eyeAt = at;
        state->eyeOut = packDirection(away);
        if (seen)
            from = offFace(eye, at, -away);
    }
    state->eyeDoubt = doubts ? state->eyeDoubt + 1 : 0;
    // (where the eye is taken to be, so a way back from there goes through what it was taken through)
    state->eyeWas = from;
    state->eyeKnown = 1;
    state->eyeFrom = from;
}

[shader("compute")]
[numthreads(ROUND_EYE, 1, 1)]
void main(uint lane : SV_GroupIndex)
{
    findEyeIn(lane);
    if (lane == 1 && frame->blur > 0)
    {
        // Where the eye was while light was gathered, for primary
        State* state = frame->state;
        Eye now = frame->eye;
        bool follows = frame->blurBy == BLUR_EYE;
        float3 gaze = state->gazeAway > 0 ? now.position + normalize(now.forward) * state->gazeAway : 0;
        for (uint i = 0; i < 4; i++)
        {
            float frames = frame->blur * (i % 2 == 0 ? 0.5 : 1);
            state->blurEyes[i] = eyeBack(now, frame->before, frames, follows && i < 2, gaze, state->gazeStep);
        }
    }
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
