// A first-person layer is projected independently of world depth. Keep
// its silhouette and motion, but keep the points from which we sample
// illumination on the same side of solid geometry as the viewer.
import scene;
import spectral;
import rays;

float3 reachable(float3 place)
{
    float3 eye = frame->state->eyeFrom;
    float3 delta = place - eye;
    float distance = length(delta);
    if (!(distance > 1e-5)) return place;
    float3 along = delta / distance;
    // Leave room for secondary-ray origin offsets even at grazing angles.
    float3 size = abs(place);
    float margin = 0.03 + 4e-6 * max(size.x, max(size.y, size.z));
    float room = 0.12 * frame->unitsPerMeter;
    RayDesc ray;
    ray.Origin = eye;
    ray.Direction = along;
    ray.TMin = 0;
    ray.TMax = distance + room + margin;
    RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, LAYER_WORLD, ray);
    while (query.Proceed())
    {
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE) continue;
        uint instance = query.CandidateInstanceID(), part = query.CandidateGeometryIndex();
        Material* m = frame->materials + materialOf(instance, part);
        // Ignore particles, decals and volumes. Respect holes in cutouts.
        if ((m.flags & MATERIAL_CUTOUT) == 0) continue;
        Veil veil = Veil.at(instance, part, query.CandidatePrimitiveIndex(),
            query.CandidateTriangleBarycentrics(), query.CandidateObjectToWorld3x4());
        float wide = footprint(veil.flat, veil.texelSpread, along, query.CandidateTriangleRayT(), frame->spread);
        if (veil.alpha(m, wide) >= m.cutout) query.CommitNonOpaqueTriangleHit();
    }
    if (query.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return place;
    Hit wall = {};
    wall.instance = query.CommittedInstanceID();
    wall.part = query.CommittedGeometryIndex();
    wall.triangle = query.CommittedPrimitiveIndex();
    wall.toWorld = query.CommittedObjectToWorld3x4();
    float limit = max(0, query.CommittedRayT() - margin / max(abs(dot(along, wall.flat())), 0.01));
    // Compress only the last few centimetres continuously. A hard clamp
    // puts every point at identical depth and pops as the eye moves.
    float range = min(room, 0.5 * limit);
    float start = limit - range;
    if (distance <= start) return place;
    float excess = distance - start;
    return eye + along * (start + range * excess / (range + excess));
}

// Own geometry is deliberately invisible to primary rays. A point
// inside a shoe sees the outside through culled back faces on bounce.
// Query both sides of the actual body near a world hit, including exits.
void contact(uint i)
{
    Seen hit = frame->seen[i];
    if ((hit.layer & (LAYER_WORLD | SEEN_TURNED | SEEN_DEPTHS)) != LAYER_WORLD) return;
    float unit = frame->unitsPerMeter;
    if (distance(hit.place, frame->state->eyeFrom) > 2.5 * unit) return;
    RayDesc ray;
    ray.Direction = unpackDirection(hit.flat);
    // Cast outward from the actual surface. Inside a limb the first
    // crossing is an exit even when the entry side is far behind us.
    ray.Origin = hit.place;
    ray.TMin = 0;
    ray.TMax = 0.40 * unit;
    RayQuery<RAY_FLAG_NONE> body;
    body.TraceRayInline(scene, RAY_FLAG_NONE, LAYER_OWN, ray);
    while (body.Proceed())
    {
        if (body.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE) continue;
        uint instance = body.CandidateInstanceID(), part = body.CandidateGeometryIndex();
        Material* m = frame->materials + materialOf(instance, part);
        if ((m.flags & MATERIAL_CUTOUT) == 0) continue;
        Veil veil = Veil.at(instance, part, body.CandidatePrimitiveIndex(),
            body.CandidateTriangleBarycentrics(), body.CandidateObjectToWorld3x4());
        if (veil.alpha(m, 1) >= m.cutout) body.CommitNonOpaqueTriangleHit();
    }
    if (body.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return;
    float gap = body.CommittedRayT() / unit;
    // A one-sided sleeve, or a distant back face of a view model, is
    // not evidence that the surface is inside a limb. Require the body
    // to span the contact plane, even for double-sided meshes.
    {
        ray.Direction = -ray.Direction;
        ray.TMin = 0.0001 * unit;
        ray.TMax = 0.40 * unit;
        RayQuery<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> behind;
        behind.TraceRayInline(scene, RAY_FLAG_NONE, LAYER_OWN, ray);
        while (behind.Proceed()) {}
        if (behind.CommittedStatus() == COMMITTED_TRIANGLE_HIT
            && behind.CommittedInstanceID() == body.CommittedInstanceID())
            gap = 0;
    }
    if (gap > 0.035) return;
    float visibility = smoothstep(0, 0.035, gap);
    frame->seen[i].color = pack(unpackBands(hit.color) * visibility, 0.5);
    frame->seen[i].clear = pack(unpackBands(hit.clear) * visibility, 0.5);
}

// Ground geometry has zero motion even when a shadow moves across it.
// Reject history on both the advancing and the receding silhouette.
void shadowHistory(uint2 pixel, uint i)
{
    uint pixels = frame->size.x * frame->size.y;
    uint current = (frame->number & 1) * pixels;
    float* masks = frame->depths + 3 * pixels;
    Seen hit = frame->seen[i];
    float blocked = 0;
    if ((hit.layer & (LAYER_WORLD | SEEN_TURNED | SEEN_DEPTHS)) == LAYER_WORLD
        && frame->sunRadius > 0 && distance(hit.place, frame->eye.position) < 16 * frame->unitsPerMeter)
    {
        RayDesc shadow;
        shadow.Origin = hit.place;
        shadow.Direction = frame->sunTowards;
        shadow.TMin = 0.001 * frame->unitsPerMeter;
        shadow.TMax = 19 * frame->unitsPerMeter;
        RayQuery<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> q;
        q.TraceRayInline(scene, RAY_FLAG_NONE, LAYER_OWN, shadow);
        while (q.Proceed()) {}
        blocked = q.CommittedStatus() == COMMITTED_TRIANGLE_HIT ? 1 : 0;
    }
    masks[current+i] = blocked;
    if ((frame->flags & FRAME_CUT) != 0) return;
    int2 at = int2(round(float2(pixel) + motionGuide[pixel]));
    if (any(at < 0) || any(at >= int2(frame->size))) return;
    float prior = masks[pixels-current + at.y * frame->size.x + at.x];
    if (abs(blocked - prior) > 0.5)
    {
        motionGuide[pixel] = 2 * frame->size;
        mirroredGuide[pixel] = 2 * frame->size;
    }
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= frame->size)) return;
    uint i = id.y * frame->size.x + id.x;
    if ((frame->seen[i].layer & (LAYER_HELD | SEEN_TURNED)) == LAYER_HELD)
    {
        frame->seen[i].place = reachable(frame->seen[i].place);
    }
    else contact(i);
    shadowHistory(id.xy, i);
    // Polished surfaces have a separate, compact stream of reflection hits.
    if (i < frame->counts[2].items && (frame->shines[i].layer & (LAYER_HELD | SEEN_TURNED)) == LAYER_HELD)
    {
        frame->shines[i].place = reachable(frame->shines[i].place);
    }
}
