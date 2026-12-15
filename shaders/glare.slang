// Lays what dazzles the eye over the picture that is done but for that.
import scene;
import rays;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    bool whole = frame->cleaned != 0;
    uint2 size = whole ? frame->shown : frame->size;
    if (any(pixel >= size))
        return;
    Eye eye = frame->eye;
    float2 at = (pixel + 0.5 + (whole ? 0 : frame->jitter)) / float2(size) * 2 - 1;
    RayDesc ray;
    ray.Origin = eye.position;
    ray.Direction = normalize(eye.forward + at.x * eye.right - at.y * eye.up);
    ray.TMin = 0;
    ray.TMax = 1e7;
    RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, LAYER_GLARE, ray);
    float3 sum = 0;
    while (query.Proceed())
    {
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE)
            continue;
        Surface s = surfaceAt(query.CandidateInstanceID(), query.CandidateGeometryIndex(),
            query.CandidatePrimitiveIndex(), query.CandidateTriangleBarycentrics(), query.CandidateObjectToWorld3x4());
        // (as dazzle.slang left it)
        float seen = s.second;
        if (seen <= 0)
            continue;
        Material m = frame->materials[s.material];
        Shown shown = shownAt(m, s, footprint(s, ray.Direction, query.CandidateTriangleRayT(), frame->spread));
        sum += shown.glow * (seen * ((m.flags & MATERIAL_ALPHA) != 0 ? saturate(shown.alpha) : 1));
    }
    if (all(sum <= 0))
        return;
    float3 more = min(wide(sum) * frame->held, 60000);
    if (whole)
        clean[pixel] = float4(clean[pixel].rgb + more, 1);
    else
        light[pixel] = float4(light[pixel].rgb + more, 1);
}
