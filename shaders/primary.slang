// What the eye meets first, without light: the check that the scene stands where the game's does.
import scene;

static const uint VIEW_COLOR = 0;
static const uint VIEW_NORMAL = 1;
static const uint VIEW_MATERIAL = 2;

// The most see-through surfaces looked through along one ray.
static const uint MOST_LAYERS = 24;

struct Hit
{
    bool any;
    float distance;
    Surface surface;
};

float footprint(Surface s, float3 along, float distance, float spread)
{
    return distance * spread / max(abs(dot(along, s.flat)), 0.1) * s.texelSpread;
}

// The first surface along a ray that is there where the ray meets it. Holes are passed, see-through surfaces are not.
Hit trace(float3 from, float3 along, float nearest, uint layer, float spread)
{
    RayDesc ray;
    ray.Origin = from;
    ray.Direction = along;
    ray.TMin = nearest;
    ray.TMax = 1e7;
    // (what is seen from both sides has triangles for each)
    RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, layer, ray);
    while (query.Proceed())
    {
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE)
            continue;
        Surface s = surfaceAt(query.CandidateInstanceID(), query.CandidateGeometryIndex(),
            query.CandidatePrimitiveIndex(), query.CandidateTriangleBarycentrics(), query.CandidateObjectToWorld3x4());
        Material m = frame->materials[s.material];
        if ((m.flags & MATERIAL_CUTOUT) == 0
            || shownAt(m, s, footprint(s, along, query.CandidateTriangleRayT(), spread)).alpha >= m.cutout)
            query.CommitNonOpaqueTriangleHit();
    }
    Hit hit = {};
    if (query.CommittedStatus() != COMMITTED_TRIANGLE_HIT)
        return hit;
    hit.any = true;
    hit.distance = query.CommittedRayT();
    hit.surface = surfaceAt(query.CommittedInstanceID(), query.CommittedGeometryIndex(),
        query.CommittedPrimitiveIndex(), query.CommittedTriangleBarycentrics(), query.CommittedObjectToWorld3x4());
    return hit;
}

float3 screenCurve(float3 c)
{
    c = saturate(c);
    return select(c <= 0.0031308, c * 12.92, 1.055 * pow(c, 1 / 2.4) - 0.055);
}

// What a ray has gathered, and how much of what lies further on still reaches the eye.
struct Sight
{
    float3 from;
    float3 along;
    float spread;
    float3 color;
    float3 clear;
    uint layers;
    // LAYER_OWN, once it has been turned back
    uint own;
    // The water the ray is in, if half is not 0, and how far along the ray it began
    float3 within;
    float half;
    float since;

    [mutating]
    void fade(float3 to, float by, float length)
    {
        float gone = 1 - exp2(-length / by);
        color += clear * gone * to;
        clear *= 1 - gone;
    }

    // Looks along one layer; false once nothing further on can be seen.
    [mutating]
    bool look(uint layer)
    {
        float nearest = 0;
        for (; layers < MOST_LAYERS; layers++)
        {
            Hit hit = trace(from, along, nearest, layer | own, spread);
            Material m = {};
            if (hit.any)
                m = frame->materials[hit.surface.material];
            if (!hit.any || (m.flags & MATERIAL_OPENING) != 0)
            {
                if (half > 0)
                    fade(within, half, 1e9);
                return true;
            }
            Surface s = hit.surface;
            nearest = hit.distance * 1.000001 + 1e-4;
            if ((m.flags & MATERIAL_MEDIUM) != 0 && frame->view == VIEW_COLOR)
            {
                bool leaving = (m.flags & MATERIAL_LEAVING) != 0;
                if (leaving)
                    fade(m.glow, m.half, hit.distance - since);
                within = m.glow;
                half = leaving ? 0 : m.half;
                since = hit.distance;
                continue;
            }
            if (half > 0)
                fade(within, half, hit.distance - since);
            since = hit.distance;
            Shown shown = shownAt(m, s, footprint(s, along, hit.distance, spread));
            float3 c = shown.color + shown.glow;
            if (frame->view == VIEW_NORMAL)
                c = s.normal * 0.5 + 0.5;
            else if (frame->view == VIEW_MATERIAL)
                c = frac(float3(0.61803, 0.75488, 0.56984) * (s.material + 1));
            else if ((m.flags & MATERIAL_MIRROR) != 0)
            {
                from += along * hit.distance;
                along = reflect(along, s.flat);
                from += along * 1e-2;
                nearest = 0;
                own = LAYER_OWN;
                since = 0;
                continue;
            }
            if ((m.flags & MATERIAL_MULTIPLY) != 0)
            {
                clear *= m.cutout * c;
                continue;
            }
            float a = (m.flags & MATERIAL_ALPHA) != 0 ? saturate(shown.alpha) : 1;
            color += clear * c * ((m.flags & MATERIAL_PREMULTIPLIED) != 0 ? 1 : a);
            if ((m.flags & MATERIAL_ADD) != 0)
                continue;
            clear *= 1 - a;
            if (all(clear < 0.002))
                return false;
        }
        return false;
    }
};

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 pixel : SV_DispatchThreadID)
{
    if (any(pixel.xy >= uint2(frame->width, frame->height)))
        return;
    float2 at = (pixel.xy + 0.5) / float2(frame->width, frame->height) * 2 - 1;
    float3 along = normalize(frame->forward + at.x * frame->right - at.y * frame->up);
    float spread = 2 * length(frame->up) / frame->height;

    Sight sight = {};
    sight.from = frame->position;
    sight.along = along;
    sight.spread = spread;
    sight.clear = 1;
    if (sight.look(LAYER_HELD) && sight.look(LAYER_WORLD) && sight.look(LAYER_FAR))
        sight.color += sight.clear * skyAt(sight.along);
    picture[pixel.xy] = float4(frame->view == VIEW_COLOR ? screenCurve(sight.color) : sight.color, 1);
}
