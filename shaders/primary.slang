// What the eye meets first, without light: the check that the scene stands where the game's does.
import scene;

// The most see-through surfaces looked through along one ray.
static const uint MOST_LAYERS = 24;

struct Hit
{
    bool any;
    float distance;
    Surface surface;
    uint instance, part, triangle;
    float2 corner;
    float3x4 toWorld;

    Places places()
    {
        return placesAt(instance, part, triangle, corner, toWorld);
    }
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
    hit.instance = query.CommittedInstanceID();
    hit.part = query.CommittedGeometryIndex();
    hit.triangle = query.CommittedPrimitiveIndex();
    hit.corner = query.CommittedTriangleBarycentrics();
    hit.toWorld = query.CommittedObjectToWorld3x4();
    hit.surface = surfaceAt(hit.instance, hit.part, hit.triangle, hit.corner, hit.toWorld);
    return hit;
}

// What a pixel shows most of. What is seen in a mirror is where it seems to be, behind the mirror.
struct Guide
{
    float weight; // how much of the pixel it is
    bool any;     // false: it is the sky
    Hit hit;
    float3 color;
    float3x3 turn; // from the world to where it seems to be
    float3 shift;
};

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
    // From the world to where what the ray meets now seems to be
    float3x3 turn;
    float3 shift;
    Guide guide;

    [mutating]
    void see(Hit hit, float3 shown, float share)
    {
        float weight = dot(clear, float3(0.2126, 0.7152, 0.0722)) * share;
        if (weight <= guide.weight)
            return;
        guide.weight = weight;
        guide.any = true;
        guide.hit = hit;
        guide.color = shown;
        guide.turn = turn;
        guide.shift = shift;
    }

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
                // x - 2 n (n . (x - from)), and then as before
                float3 n = mul(turn, s.flat);
                shift += 2 * dot(from, s.flat) * n;
                turn -= 2 * float3x3(n.x * s.flat, n.y * s.flat, n.z * s.flat);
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
            see(hit, shown.color, a);
            clear *= 1 - a;
            if (all(clear < 0.002))
                return false;
        }
        return false;
    }
};

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->size))
        return;
    Eye eye = frame->eye;
    float2 size = float2(frame->size);
    float2 at = (pixel + 0.5 + frame->jitter) / size * 2 - 1;
    float3 along = normalize(eye.forward + at.x * eye.right - at.y * eye.up);

    Sight sight = {};
    sight.from = eye.position;
    sight.along = along;
    sight.spread = frame->spread;
    sight.clear = 1;
    sight.turn = float3x3(1, 0, 0, 0, 1, 0, 0, 0, 1);
    if (sight.look(LAYER_HELD) && sight.look(LAYER_WORLD) && sight.look(LAYER_FAR))
    {
        sight.color += sight.clear * skyAt(sight.along);
        float weight = dot(sight.clear, float3(0.2126, 0.7152, 0.0722));
        if (weight > sight.guide.weight)
            sight.guide.any = false;
    }
    light[pixel] = float4(sight.color, 1);

    Guide guide = sight.guide;
    if (!guide.any)
    {
        // As far as there is: only the eye's turning moves it
        diffuseGuide[pixel] = 0.5;
        specularGuide[pixel] = 0;
        normalGuide[pixel] = float4(-along, 1);
        depthGuide[pixel] = 0;
        motionGuide[pixel] = frame->before.findAlong(along, size) - eye.findAlong(along, size);
        return;
    }
    Places places = guide.hit.places();
    float3 now = mul(guide.turn, places.now) + guide.shift;
    float3 before = mul(guide.turn, places.before) + guide.shift;
    diffuseGuide[pixel] = guide.color;
    specularGuide[pixel] = 0.04;
    normalGuide[pixel] = float4(mul(guide.turn, guide.hit.surface.normal), 1);
    // 1 a unit away from the eye, 0 at no end
    depthGuide[pixel] = 1 / max(dot(now - eye.position, eye.forward), 1);
    motionGuide[pixel] = frame->before.find(before, size) - eye.find(now, size);
}
