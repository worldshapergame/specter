// Finds where the picture shows what was hidden a frame ago, and tells what cleans it to remember nothing there. It would
// find that by itself where a thing moves; but of one that is gone from one frame to the next its edges stay for long.
import scene;
import spectral;
import surface;
import rays;

// How far apart two distances may be and still be of one thing, as a part of them.
static const float SAME = 0.01;

// What a pixel showed a frame ago may still be there, and only the rays of this one go by it, as with the wires of a fence:
// the ray of then tells.
bool stillThere(int2 at, float depth)
{
    Eye eye = frame->before;
    float2 on = (at + 0.5 + frame->jitterBefore) / float2(frame->size) * 2 - 1;
    float3 along = normalize(eye.forward + on.x * eye.right - on.y * eye.up);
    float far = depth > 0 ? 1 / (depth * dot(along, eye.forward)) : 1e7;
    float least = far * (1 - SAME), most = far * (1 + SAME);
    RayDesc ray;
    ray.Origin = eye.position;
    ray.Direction = along;
    ray.TMin = 0;
    ray.TMax = most;
    RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, LAYER_HELD | LAYER_WORLD | LAYER_FAR, ray);
    bool through = false;
    while (query.Proceed())
    {
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE)
            continue;
        uint instance = query.CandidateInstanceID(), part = query.CandidateGeometryIndex();
        Material* m = frame->materials + materialOf(instance, part);
        if ((m.flags & MATERIAL_CUTOUT) == 0)
        {
            through = through || query.CandidateTriangleRayT() > least;
            continue;
        }
        Veil veil = Veil.at(instance, part, query.CandidatePrimitiveIndex(), query.CandidateTriangleBarycentrics(),
            query.CandidateObjectToWorld3x4());
        float wide = query.CandidateTriangleRayT() * frame->spread / max(abs(dot(along, veil.flat)), 0.1) * veil.texelSpread;
        if (veil.alpha(m, wide) >= m.cutout)
            query.CommitNonOpaqueTriangleHit();
    }
    if (query.CommittedStatus() == COMMITTED_TRIANGLE_HIT)
        return query.CommittedRayT() > least;
    return through || depth <= 0;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    int2 pixel = int2(id.xy);
    int2 size = int2(frame->size);
    if (any(pixel >= size))
        return;
    uint pixels = frame->size.x * frame->size.y;
    float* before = frame->depths + ((frame->number + 1) & 1) * pixels;
    float* expected = frame->depths + 2 * pixels;
    // How near and how far what is about here was. (Each frame's rays go through other places of their pixels, so one pixel
    // more is looked at to either side than of the frame before.)
    float nearest = 0, farthest = 1;
    for (int y = -2; y <= 2; y++)
        for (int x = -2; x <= 2; x++)
        {
            int2 at = clamp(pixel + int2(x, y), 0, size - 1);
            float there = expected[at.y * size.x + at.x];
            nearest = max(nearest, there);
            farthest = min(farthest, there);
        }
    float room = (nearest - farthest) * 0.5;
    nearest = nearest * (1 + SAME) + room;
    farthest = farthest * (1 - SAME) - room;
    // What was nearer than all that, and if there is nothing, what was further away
    int2 was = int2(floor(pixel + 0.5 + motionGuide[pixel]));
    int2 near = 0, far = 0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 at = clamp(was + int2(x, y), 0, size - 1);
            float there = before[at.y * size.x + at.x];
            if (there > nearest)
            {
                nearest = there;
                near = at + 1;
            }
            if (there < farthest)
            {
                farthest = there;
                far = at + 1;
            }
        }
    int2 other = any(near > 0) ? near : far;
    if (all(other == 0) || stillThere(other - 1, any(near > 0) ? nearest : farthest))
        return;
    // From outside the picture, where there is nothing to remember
    motionGuide[pixel] = 2 * frame->size;
    mirroredGuide[pixel] = 2 * frame->size;
}
