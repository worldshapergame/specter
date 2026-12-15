// What the eye meets first, without light: the check that the scene stands where the game's does.
import scene;

static const uint VIEW_COLOR = 0;
static const uint VIEW_NORMAL = 1;
static const uint VIEW_MATERIAL = 2;

struct Hit
{
    bool any;
    float distance;
    Surface surface;
    bool front;
};

// The first surface along a ray that is there where the ray meets it.
Hit trace(float3 from, float3 along, uint layer, float spread, float travelled)
{
    RayDesc ray;
    ray.Origin = from;
    ray.Direction = along;
    ray.TMin = 0;
    ray.TMax = 1e7;
    RayQuery<RAY_FLAG_NONE> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, layer, ray);
    while (query.Proceed())
    {
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE)
            continue;
        Surface s = surfaceAt(query.CandidateInstanceID(), query.CandidateGeometryIndex(),
            query.CandidatePrimitiveIndex(), query.CandidateTriangleBarycentrics(), query.CandidateObjectToWorld3x4());
        Material m = frame->materials[s.material];
        float width = (travelled + query.CandidateTriangleRayT()) * spread / max(abs(dot(along, s.flat)), 0.1);
        float alpha = colorAt(m, s.uv, s.second, width * s.texelSpread).a;
        if (alpha >= ((m.flags & MATERIAL_CUTOUT) != 0 ? m.cutout : 0.5))
            query.CommitNonOpaqueTriangleHit();
    }
    Hit hit = {};
    if (query.CommittedStatus() != COMMITTED_TRIANGLE_HIT)
        return hit;
    hit.any = true;
    hit.distance = query.CommittedRayT();
    hit.surface = surfaceAt(query.CommittedInstanceID(), query.CommittedGeometryIndex(),
        query.CommittedPrimitiveIndex(), query.CommittedTriangleBarycentrics(), query.CommittedObjectToWorld3x4());
    hit.front = dot(along, hit.surface.flat) < 0;
    return hit;
}

float3 screenCurve(float3 c)
{
    c = saturate(c);
    return select(c <= 0.0031308, c * 12.92, 1.055 * pow(c, 1 / 2.4) - 0.055);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 pixel : SV_DispatchThreadID)
{
    if (any(pixel.xy >= uint2(frame->width, frame->height)))
        return;
    float2 at = (pixel.xy + 0.5) / float2(frame->width, frame->height) * 2 - 1;
    float3 along = normalize(frame->forward + at.x * frame->right - at.y * frame->up);
    float spread = 2 * length(frame->up) / frame->height;

    Hit hit = trace(frame->position, along, LAYER_WORLD, spread, 0);
    float travelled = 0;
    if (!hit.any || (frame->materials[hit.surface.material].flags & MATERIAL_OPENING) != 0)
        hit = trace(frame->position, along, LAYER_FAR, spread, 0);

    float3 color = float3(0.25, 0.4, 0.7);
    if (hit.any)
    {
        Surface s = hit.surface;
        float width = (travelled + hit.distance) * spread / max(abs(dot(along, s.flat)), 0.1);
        if (frame->view == VIEW_NORMAL)
            color = s.normal * 0.5 + 0.5;
        else if (frame->view == VIEW_MATERIAL)
            color = frac(float3(0.61803, 0.75488, 0.56984) * (s.material + 1));
        else
            color = colorAt(frame->materials[s.material], s.uv, s.second, width * s.texelSpread).rgb;
    }
    picture[pixel.xy] = float4(frame->view == VIEW_COLOR ? screenCurve(color) : color, 1);
}
