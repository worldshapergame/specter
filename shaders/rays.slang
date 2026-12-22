// Rays through the scene, and what they meet.
import scene;
import spectral;
import random;
import surface;
import relief;
import optics;
import caustic_cells;

// How much of a place on a triangle's plane is each of its corners'.
struct Corners
{
    float3x3 ways; // for each corner: where its share grows, and by how much over so long a way
    float3 shares; // at one place; outside of the triangle some are below 0
    float wide;    // how long its longest side is

    static Corners of(uint3 which, float3x4 toWorld, float3 place)
    {
        Instance* m = frame->instances + which.x;
        uint* index = m.indices + m.parts[which.y].firstIndex + which.z * 3;
        float3 a = mul(toWorld, float4(m.vertices[index[0]].position, 1));
        float3 ab = mul(toWorld, float4(m.vertices[index[1]].position, 1)) - a;
        float3 ac = mul(toWorld, float4(m.vertices[index[2]].position, 1)) - a;
        float3 across = cross(ab, ac);
        float square = max(dot(across, across), 1e-20);
        Corners corners;
        corners.ways[1] = cross(ac, across) / square;
        corners.ways[2] = cross(across, ab) / square;
        corners.ways[0] = -(corners.ways[1] + corners.ways[2]);
        float b = dot(place - a, corners.ways[1]), c = dot(place - a, corners.ways[2]);
        corners.shares = float3(1 - b - c, b, c);
        corners.wide = sqrt(max(dot(ab, ab), max(dot(ac, ac), dot(ac - ab, ac - ab))));
        return corners;
    }

    // Guard the recessed part of relief. Raised edges are tested separately.
    void keep(float3 entry, float3 along, float3 flat, uint layers, inout float end)
    {
        // While it is under its own triangle there is nothing to look for
        float3 falls = -mul(ways, along);
        float3 ends = select(falls > 0, shares / max(falls, 1e-20), 1e20);
        float edge = max(min(ends.x, min(ends.y, ends.z)), 0);
        if (end <= edge)
            return;
        float3 size = abs(entry);
        float small = 8e-6 * max(size.x, max(size.y, size.z));
        // A wall that stands on the edge goes on below it: from a little over the plane, across the edge
        uint at = ends.x <= edge ? 0 : ends.y <= edge ? 1 : 2;
        float3 beyond = -normalize(ways[at]);
        float near = 0.002 * frame->unitsPerMeter + small;
        RayDesc ray;
        ray.Origin = entry + along * edge - flat * (dot(along, flat) * edge) + (flat - beyond) * near;
        ray.Direction = beyond;
        ray.TMin = 0;
        ray.TMax = 1.5 * near;
        RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_FORCE_OPAQUE> walls;
        walls.TraceRayInline(scene, RAY_FLAG_NONE, layers, ray);
        walls.Proceed();
        if (walls.CommittedStatus() == COMMITTED_TRIANGLE_HIT)
        {
            // (and short of the wall by as much as rays keep off what they leave: a place on its own plane would be lit
            // past its foot, by what is behind it)
            end = max(edge - 2 * near / max(dot(along, beyond), 1e-3), 0);
            return;
        }
        // Adjacent coplanar triangles can share the relief. Probe the projected
        // destination on the original plane. At a border or a hard corner fade
        // the excursion back towards the entry instead of losing the hit.
        float3 projected = entry + (along - flat * dot(along, flat)) * end;
        ray.Origin = projected + near * flat;
        ray.Direction = -flat;
        ray.TMin = 0;
        ray.TMax = 2 * near;
        RayQuery<RAY_FLAG_FORCE_OPAQUE> adjacent;
        adjacent.TraceRayInline(scene, RAY_FLAG_NONE, layers, ray);
        adjacent.Proceed();
        if (adjacent.CommittedStatus() != COMMITTED_TRIANGLE_HIT ||
            abs(adjacent.CommittedRayT() - near) > 0.25 * near)
            end = max(edge - small, 0);
    }
};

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

    Course course()
    {
        return courseAt(instance, part, triangle, corner, toWorld);
    }

    // The side of the triangle that the ray met.
    float3 flat()
    {
        Instance* m = frame->instances + instance;
        uint* index = m.indices + m.parts[part].firstIndex + triangle * 3;
        float3 a = m.vertices[index[0]].position;
        return normalize(cross(mul((float3x3)toWorld, m.vertices[index[1]].position - a),
            mul((float3x3)toWorld, m.vertices[index[2]].position - a)));
    }

    [mutating]
    void look()
    {
        surface = surfaceAt(instance, part, triangle, corner, toWorld);
    }

    // As the material's pictures of its bumps have it, and `more`.
    [mutating]
    void bend<P : Print>(Material m, float3 along, P footprint, float2 more = 0)
    {
        ::bend(m, instance, part, triangle, toWorld, along, footprint, more, surface);
    }

    // What a ray sees of the textures there that is `wide` by now.
    Slant print(float3 along, float wide)
    {
        Instance* m = frame->instances + instance;
        uint* index = m.indices + m.parts[part].firstIndex + triangle * 3;
        Vertex a = m.vertices[index[0]], b = m.vertices[index[1]], c = m.vertices[index[2]];
        float3 ab = mul((float3x3)toWorld, b.position - a.position);
        float3 ac = mul((float3x3)toWorld, c.position - a.position);
        float3 across = cross(ab, ac);
        float area = dot(across, across);
        float3 side = cross(surface.flat, along);
        float slant = length(side);
        side = slant > 1e-4 ? side / slant : normalize(ab);
        float3 ahead = cross(surface.flat, side) * (wide / max(abs(dot(along, surface.flat)), 0.01));
        side *= wide;
        // How much nearer to the second and the third corner both go
        float3 toB = cross(ac, across) / max(area, 1e-30), toC = cross(across, ab) / max(area, 1e-30);
        float2 u = b.uv - a.uv, v = c.uv - a.uv;
        return { u * dot(side, toB) + v * dot(side, toC), u * dot(ahead, toB) + v * dot(ahead, toC) };
    }

    // Displace a hit without cutting a hole through its underlying surface.
    [mutating]
    void sink(Material m, float3 from, float3 along, float spread, float footprint, uint layers, uint most, out Dent dent, bool outside = false)
    {
        dent = Dent.none();
        Depth depth = Depth.of(m, surface, footprint);
        if (depth.deep <= 0 || surface.texelSpread <= 0)
            return;
        float3 entry = from + along * distance;
        Corners corners = Corners.of(uint3(instance, part, triangle), toWorld, entry);
        // (the player may have them deeper or less deep, limits and all)
        float by = frame->deeper;
        float deep = min(depth.deep / surface.texelSpread, DEEPEST * frame->unitsPerMeter) * by;
        // A long thin triangle cannot support displacement proportional to
        // its longest edge. The reciprocal of the largest barycentric
        // gradient is the shortest altitude. On smoothly curved meshes
        // the normals already describe the shape across that distance.
        Instance* placed = frame->instances + instance;
        uint* index = placed.indices + placed.parts[part].firstIndex + triangle * 3;
        float3 a = unpackDirection(placed.vertices[index[0]].normal);
        float3 b = unpackDirection(placed.vertices[index[1]].normal);
        float3 c = unpackDirection(placed.vertices[index[2]].normal);
        float bend = max(length(a - b), max(length(a - c), length(b - c)));
        float flatness = 1 - smoothstep(0.01, 0.08, bend);
        float shortest = rcp(max(length(corners.ways[0]), max(length(corners.ways[1]), length(corners.ways[2]))));
        deep = min(deep, OF_TRIANGLES * min(corners.wide, 2 * shortest) * by) * flatness;
        deep *= smoothstep(TOO_FINE, PLAIN_TO_SEE, deep / max(distance * spread, 1e-9));
        if (deep <= 0)
            return;
        // How the texture changes along a way on the triangle
        float2 first = placed.vertices[index[0]].uv;
        float2 ofB = placed.vertices[index[1]].uv - first, ofC = placed.vertices[index[2]].uv - first;

        float upright = max(-dot(along, surface.flat), 0.04);
        float whole = deep / upright; // the way down to the deepest
        float3 grows = mul(corners.ways, along);
        float2 far = (ofB * grows.y + ofC * grows.z) * whole;
        uint width, height;
        textures[NonUniformResourceIndex(depth.which())].GetDimensions(width, height);
        float level = max(log2(max(footprint * sqrt(float(width) * height), 1e-6)), 0);
        float places = length(far * float2(width, height)) * exp2(-level);
        // Put part of the virtual slab above the mesh. Clip its ray interval
        // against the candidate triangle before sampling, so a wrapping UV
        // cannot drag texels over a corner from outside the face.
        float lift = 0.4 * smoothstep(0.04, 0.18, upright);
        float start = -lift * whole;
        float finish = 0;
        if (outside)
        {
            for (int k = 0; k < 3; k++)
            {
                if (abs(grows[k]) < 1e-10)
                {
                    if (corners.shares[k] < 0) return;
                }
                else
                {
                    float edge = -corners.shares[k] / grows[k];
                    if (grows[k] > 0) start = max(start, edge);
                    else finish = min(finish, edge);
                }
            }
            if (start >= finish) return;
        }
        float low = outside ? saturate(start / whole + lift) : 0;
        float high = outside ? saturate(finish / whole + lift) : 1;
        float part = depth.meets(surface.uv - lift * far, far, level, places, most, low, high);
        float end = (part - lift) * whole;
        if (outside)
        {
            if (part > high || end >= 0 || distance + end <= 0) return;
        }
        else if (end > 0)
            corners.keep(entry, along, surface.flat, layers, end);
        else if (::any(corners.shares + grows * end < 0))
        {
            float rise = -end;
            corners.keep(entry, -along, surface.flat, layers, rise);
            end = -rise;
        }
        distance += end;
        corner += grows.yz * end;
        surface.uv += far * (end / whole);

        dent.heights = depth.which();
        dent.level = level;
        dent.high = saturate(1 - lift - end / whole);
        dent.at = surface.uv;
        dent.under = max(0, end * upright);
        dent.deep = deep;
        // (by the side as it is when it was packed)
        float3x3 axes = around(unpackDirection(packDirection(surface.flat)));
        float3 right = mul(corners.ways, axes[0]), up = mul(corners.ways, axes[1]);
        dent.right = (ofB * right.y + ofC * right.z) * deep;
        dent.up = (ofB * up.y + ofC * up.z) * deep;
    }
};

// What a ray that has grown by `spread` on its way sees of a texture at once, as if that was as wide as it is high: where
// it comes in flat it is a long strip, with as much in it.
float footprint(float3 flat, float texelSpread, float3 along, float distance, float spread)
{
    return distance * spread * texelSpread / sqrt(max(abs(dot(along, flat)), 0.01));
}

float footprint(Surface s, float3 along, float distance, float spread)
{
    return footprint(s.flat, s.texelSpread, along, distance, spread);
}

// Says of see-through surfaces a ray comes by whether it stops there.
interface Passing
{
    // `stops`: it does so with any of them
    [mutating]
    bool stops(Material* m, Veil veil, float footprint);

    static bool always();
}

struct StopsAtAll : Passing
{
    [mutating]
    bool stops(Material* m, Veil veil, float footprint) { return true; }

    static bool always() { return true; }
}

// What does nothing but hide what is behind it, as smoke does, may be met or not: the more it hides, the more likely.
struct StopsByChance : Passing
{
    Random random;

    [mutating]
    bool stops(Material* m, Veil veil, float footprint)
    {
        return !only(m, veil.flat) || random.next() < veil.alpha(m, footprint);
    }

    static bool only(Material* m, float3 flat)
    {
        const uint BESIDES = MATERIAL_ADD | MATERIAL_MULTIPLY | MATERIAL_MEDIUM | MATERIAL_MIRROR | MATERIAL_OPENING
            | MATERIAL_CLEAR;
        uint flags = m.flags;
        if ((flags & (MATERIAL_ALPHA | BESIDES)) != MATERIAL_ALPHA || (m.gloss >> 8 & 0xff) != 0)
            return false;
        return drifts(flags, flat) || (all(m.glow == 0) && all(m.glowByAlpha == 0));
    }

    static bool always() { return false; }
}

// The first surface along a ray that is there where the ray meets it. Holes are passed, see-through surfaces are not.
Hit trace(float3 from, float3 along, float nearest, uint layers, float spread)
{
    StopsAtAll passing = {};
    return trace(from, along, nearest, layers, spread, passing);
}

Hit trace<P : Passing>(float3 from, float3 along, float nearest, uint layers, float spread, inout P passing)
{
    Hit hit = find(from, along, nearest, layers, spread, passing);
    if (hit.any)
        hit.look();
    return hit;
}

// The same, without a look at what it is.
Hit find<P : Passing>(float3 from, float3 along, float nearest, uint layers, float spread, inout P passing)
{
    RayDesc ray;
    ray.Origin = from;
    ray.Direction = along;
    ray.TMin = nearest;
    ray.TMax = 1e7;
    // (what is seen from both sides has triangles for each)
    RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, layers, ray);
    while (query.Proceed())
    {
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE)
            continue;
        uint instance = query.CandidateInstanceID(), part = query.CandidateGeometryIndex();
        Material* m = frame->materials + materialOf(instance, part);
        bool cutout = (m.flags & MATERIAL_CUTOUT) != 0;
        if (!cutout && P.always())
        {
            query.CommitNonOpaqueTriangleHit();
            continue;
        }
        Veil veil = Veil.at(instance, part, query.CandidatePrimitiveIndex(), query.CandidateTriangleBarycentrics(),
            query.CandidateObjectToWorld3x4());
        float wide = footprint(veil.flat, veil.texelSpread, along, query.CandidateTriangleRayT(), spread);
        if (cutout ? veil.alpha(m, wide) >= m.cutout : passing.stops(m, veil, wide))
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
    return hit;
}

// Opaque pixels end the list, negative ranges continue it through glass.
// Never read the next layer without checking that sign (it can be stale).
static const uint VISIBLE_LAYERS = 3;
uint* visibleAt(uint number, uint layer)
{
    uint count = frame->size.x * frame->size.y;
    return (uint*)frame->depths + 31 * count + 6 * (layer * count + number);
}

// Exactly the barycentrics returned by the primary intersection. Rebuilding
// them from a distant world-space point wastes three transformed vertex
// fetches, and can send texture coordinates across a triangle edge.
float* cameraCorner(uint pixel)
{
    return frame->depths + 49 * frame->size.x * frame->size.y + 2 * pixel;
}

Hit cameraSurface(uint* record, uint pixel)
{
    Hit hit = {};
    hit.any = true;
    hit.distance = asfloat(record[0]);
    hit.instance = record[3];
    hit.part = record[4];
    hit.triangle = record[5];
    hit.toWorld = frame->instances[hit.instance].now;
    float* corner = cameraCorner(pixel);
    hit.corner = float2(corner[0],corner[1]);
    hit.look();
    return hit;
}

Hit visibleSurface(uint* record, float3 place, float distance, bool reverse = false)
{
    Hit hit = {};
    hit.any = true;
    hit.distance = distance;
    hit.instance = record[3];
    hit.part = record[4];
    // Every medium has an adjacent triangle with the opposite winding.
    // The light can meet a stored boundary on the side away from the eye.
    hit.triangle = record[5] ^ uint(reverse);
    hit.toWorld = frame->instances[hit.instance].now;
    Corners corner = Corners.of(uint3(hit.instance, hit.part, hit.triangle), hit.toWorld, place);
    hit.corner = corner.shares.yz;
    hit.look();
    return hit;
}

bool projectedPixel(float3 relative, out uint number)
{
    number = 0;
    float2 size = float2(frame->size);
    float2 p;
    if (frame->lens == 2)
    {
        // Panini: 1 + (x/(h+z))^2 = 2h/(h+z). Both coordinates share
        // one reciprocal. The ray length cancels, including past 90 degrees.
        float x = dot(relative, normalize(frame->eye.right));
        float y = -dot(relative, normalize(frame->eye.up));
        float z = dot(relative, frame->eye.forward);
        float denom = length(float2(x,z)) + z;
        if (denom <= 0)
            return false;
        p = size * 0.5 + float2(x,y) * (size.x / (frame->lensWidth * denom)) - frame->jitter;
    }
    else
        p = frame->eye.findAlong(relative, size) - frame->jitter;
    if (!all(p >= 0 && p < size))
        return false;
    number = uint(p.y) * frame->size.x + uint(p.x);
    return true;
}

// Advance in camera-relative steps, intersect each visible plane analytically,
// then verify coverage at the projected crossing. A step may span a large
// surface without missing it. Re-check the actual triangle at silhouettes.
Hit screenHit(float3 from, float3 along, float nearest, float until, uint steps)
{
    Hit miss = {};
    float3 relative = from - frame->eye.position;
    float initial = max(0.007 * length(relative), 0.006 * frame->unitsPerMeter);
    float lo = nearest + max(0.0008 * frame->unitsPerMeter, 0.04 * initial);
    float step = initial;
    float start = lo;
    [loop]
    for (uint i = 0; i < steps && start < until; ++i)
    {
        float end = min(start + step, until);
        uint sample;
        if (!projectedPixel(relative + along * (0.5 * (start + end)), sample))
            break;
        [loop]
        for (uint layer = 0; layer < VISIBLE_LAYERS; ++layer)
        {
            uint* record = visibleAt(sample, layer);
            float depth = asfloat(record[0]);
            if (depth == 0)
                break;
            float3 normal = unpackDirection(record[1]);
            float den = dot(normal, along);
            float t = (asfloat(record[2]) - dot(normal, relative)) / den;
            if ((den < -1e-4 || (depth < 0 && den > 1e-4)) && t >= lo && t < until && t <= end + step && t >= start - step * 0.75)
            {
                float3 crossing = relative + along * t;
                uint q;
                if (projectedPixel(crossing, q))
                {
                    uint* next = visibleAt(q, 0);
                    [loop]
                    for (uint j = 0; j < layer && asfloat(next[0]) < 0; ++j)
                        next = visibleAt(q, j + 1);
                    float d = abs(asfloat(next[0]));
                    if (d > 0 && abs(d - length(crossing)) < d * 0.012 + initial * 0.25 &&
                        dot(normal, unpackDirection(next[1])) > 0.96 &&
                        (den < 0 || (frame->materials[materialOf(next[3], next[4])].flags & MATERIAL_MEDIUM) != 0))
                        return visibleSurface(next, from + along * t, t, den > 0);
                }
            }
            if (depth > 0)
                break;
        }
        start = end;
        step *= steps < 8 ? 2.8 : 2.05;
    }
    return miss;
}

// Of what lies in one plane, as far as numbers tell, the smallest is seen over the rest, whatever the rays meet first.
// This is how one of those stands among them, the first being seen over all.
struct Standing
{
    float size;
    uint3 which; // (of two of the same size the later, as the game draws it over the other)

    static Standing of(uint3 which, float3x4 toWorld)
    {
        Instance* m = frame->instances + which.x;
        Part* p = m.parts + which.y;
        Standing standing;
        standing.which = which;
        float lies = p.lies;
        if (lies < 0)
            standing.size = lies;
        else if (m.sizedTriangles != 0)
            standing.size = lies * asfloat(m.sizes[p.firstIndex / 3 + which.z]) * dot(toWorld[0].xyz, toWorld[0].xyz);
        else
            standing.size = lies * m.sizes[which.y] / 16;
        // (sky is only where nothing else is)
        if ((frame->materials[materialOf(which.x, which.y)].flags & MATERIAL_OPENING) != 0)
            standing.size = 1e30;
        return standing;
    }

    bool before(Standing other)
    {
        if (size != other.size)
            return size < other.size;
        if (which.x != other.which.x)
            return which.x > other.which.x;
        return which.y != other.which.y ? which.y > other.which.y : which.z > other.which.z;
    }
};

// What only darkens what is behind it lets this much through.
float3 darkens(Material m, Shown shown)
{
    return min(m.cutout * (shown.color + shown.glow), 1);
}

// Where a ray has met something.
struct Plane
{
    float distance; // to what the ray met of it first
    float3 flat;
    float slack; // what is no further from it lies in it; 0: nothing has been met
    bool done; // all there is in it has been shown

    static Plane of(Hit hit, float3 from, float3 along)
    {
        Plane plane;
        plane.distance = hit.distance;
        plane.flat = hit.flat();
        float3 size = abs(from + along * hit.distance);
        plane.slack = 0.01 + 4e-6 * max(size.x, max(size.y, size.z));
        plane.done = false;
        return plane;
    }

    bool holds(float3 along, float distance, float3 flat)
    {
        return dot(this.flat, flat) > 0.999 && abs((distance - this.distance) * dot(along, this.flat)) < slack;
    }

    // All of it that a ray comes by
    RayDesc through(float3 from, float3 along)
    {
        RayDesc ray;
        ray.Origin = from;
        ray.Direction = along;
        ray.TMin = distance * 0.999999; // (nothing of it is nearer, or the ray would have met that first)
        ray.TMax = distance + slack / max(abs(dot(along, flat)), 0.02);
        return ray;
    }

    // Which of two marks that only darken what is under them lies over the other makes no difference, and games leave
    // thousands in one place. So this is how much all of them let through that come after the `hit`, up to the first thing
    // there that does more than that. The last of them is the `hit` from then on.
    [mutating]
    float3 darkened(float3 from, float3 along, uint layers, float spread, inout Hit hit)
    {
        Standing shown = Standing.of(uint3(hit.instance, hit.part, hit.triangle), hit.toWorld);
        Standing next, last;
        float3 lets;
        float3x4 lies;
        bool ends = false;
        // Once more where there is something else, now that it is known where
        for (uint again = 0; again < 2; again++)
        {
            lets = 1;
            last = shown;
            lies = hit.toWorld;
            bool known = ends;
            RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_FORCE_NON_OPAQUE> query;
            query.TraceRayInline(scene, RAY_FLAG_NONE, layers, through(from, along));
            while (query.Proceed())
            {
                uint3 which = uint3(query.CandidateInstanceID(), query.CandidateGeometryIndex(),
                    query.CandidatePrimitiveIndex());
                float3x4 toWorld = query.CandidateObjectToWorld3x4();
                Standing standing = Standing.of(which, toWorld);
                if (!shown.before(standing) || (known && !standing.before(next)))
                    continue;
                float at = query.CandidateTriangleRayT();
                Surface s = surfaceAt(which.x, which.y, which.z, query.CandidateTriangleBarycentrics(), toWorld);
                if (!holds(along, at, s.flat))
                    continue;
                Material m = frame->materials[s.material];
                if ((m.flags & MATERIAL_MULTIPLY) == 0)
                {
                    if (!ends || standing.before(next))
                        next = standing;
                    ends = true;
                    continue;
                }
                lets *= darkens(m, shownAt(m, s, footprint(s, along, at, spread)));
                if (last.before(standing))
                {
                    last = standing;
                    lies = toWorld;
                }
            }
            if (known || !ends)
                break;
        }
        done = !ends;
        hit.instance = last.which.x;
        hit.part = last.which.y;
        hit.triangle = last.which.z;
        hit.toWorld = lies;
        return lets;
    }

    // Finds what is seen in it over the `hit`; or, if that was shown and can be seen through, what is seen next `after` it.
    bool other<P : Passing>(float3 from, float3 along, uint layers, float spread, bool after, inout P passing, inout Hit hit)
    {
        RayQuery<RAY_FLAG_CULL_BACK_FACING_TRIANGLES | RAY_FLAG_FORCE_NON_OPAQUE> query;
        query.TraceRayInline(scene, RAY_FLAG_NONE, layers, through(from, along));
        uint3 met = uint3(hit.instance, hit.part, hit.triangle);
        bool found = false;
        Standing shown, best;
        while (query.Proceed())
        {
            uint3 which = uint3(query.CandidateInstanceID(), query.CandidateGeometryIndex(),
                query.CandidatePrimitiveIndex());
            // (mostly there is nothing else)
            if (all(which == met))
                continue;
            float3x4 toWorld = query.CandidateObjectToWorld3x4();
            float2 corner = query.CandidateTriangleBarycentrics();
            float at = query.CandidateTriangleRayT();
            Veil veil = Veil.at(which.x, which.y, which.z, corner, toWorld);
            if (!holds(along, at, veil.flat))
                continue;
            if (!found)
            {
                shown = Standing.of(met, hit.toWorld);
                best = shown;
            }
            Standing standing = Standing.of(which, toWorld);
            if (after ? !shown.before(standing) || (found && !standing.before(best)) : !standing.before(best))
                continue;
            Material* m = frame->materials + materialOf(which.x, which.y);
            float wide = footprint(veil.flat, veil.texelSpread, along, at, spread);
            if ((m.flags & MATERIAL_CUTOUT) != 0 ? veil.alpha(m, wide) < m.cutout
                : !P.always() && !passing.stops(m, veil, wide))
                continue;
            best = standing;
            found = true;
            hit.distance = at;
            hit.instance = which.x;
            hit.part = which.y;
            hit.triangle = which.z;
            hit.corner = corner;
            hit.toWorld = toWorld;
        }
        return found;
    }
};

// The first surface along a ray, and of those that lie in one plane the smallest. With the `plane` the last `hit` was in,
// what is seen behind that one if it can be seen through: the next larger there, or the first surface further on.
void foremost<P : Passing>(float3 from, float3 along, float nearest, uint layers, float spread, inout P passing,
    inout Plane plane, inout Hit hit)
{
    bool after = plane.slack > 0;
    bool looks = after && !plane.done;
    if (after && plane.done)
        nearest = plane.distance * 1.000001 + 1e-4;
    while (true)
    {
        if (!looks)
        {
            hit = find(from, along, nearest, layers, spread, passing);
            if (!hit.any)
                return;
            Plane met = Plane.of(hit, from, along);
            // (that has been shown)
            if (after && plane.holds(along, hit.distance, met.flat))
            {
                nearest = hit.distance * 1.000001 + 1e-4;
                continue;
            }
            plane = met;
            after = false;
        }
        if (plane.other(from, along, layers, spread, after, passing, hit) || !after)
            break;
        looks = false;
        // On from where the ray got to it, and not from what was shown of it last: that may lie behind something which
        // crosses the plane, and before what has been shown, and the ray would go round between them for ever
        nearest = plane.distance * 1.000001 + 1e-4;
    }
    hit.look();
}

// Whether what a ray comes by so far from its start lies on what it came from, as paint does, or a mark on a wall. That
// does not stand in the light of what is under it: light falls on both at once, and how much the two give back together is
// said by how they are blended.
bool laid(float3 along, float distance, float3 flat)
{
    return distance * abs(dot(along, flat)) < 0.25;
}

// Whether a triangle of a medium is the turned copy the renderer makes of each of its triangles, for the side the game
// does not draw: store.rs makes every medium two-sided, and geometry.rs puts each copy right after its triangle, as
// shaders/moving_triangles.slang does for what the capture moves. (Where the face of water the capture moves says which
// way is into it, its material says so instead)
bool turnedCopy(uint triangle)
{
    return (triangle & 1) != 0;
}

// How many faces of media a ray goes through or is given back by before it ends. Light can be caught for good: in a box of
// water with air round it, a way that meets every face more aslant than the critical angle is given back by each, and
// goes round until the water takes it; where a ray gets that far, the medium it is in takes all that is left of it there,
// as it would in the end. (Through a lens, a pane, a prism or a gem, and back out, light meets far fewer)
static const uint MOST_FACES = 16;
// The same for the ways light comes by after the eye's first: what they bring is weighed by what the faces before gave
// back, a few hundredths for clear matter, so the same few faces show it. (Between the parallel top and floor of a
// box of water, a way more aslant than the critical angle meets four faces each time round)
static const uint MOST_FACES_AFTER = 8;

// Whether a ray going `along` that meets a face of a medium there goes out of it: by the way into the medium where its
// material says that (`inward`, Material.tintByAlpha), else by the side met. What the game draws of a medium is the side
// it is seen from: its surface from outside it, or from within as MATERIAL_LEAVING says; where a ray meets that side, or
// the turned copy of the other, it is on the same side as such an eye.
bool leavesMedium(uint flags, float3 inward, uint triangle, float3 flat, float3 along)
{
    if (any(inward != 0))
        return dot(along, inward) < 0;
    bool drawnSide = (dot(flat, along) < 0) != turnedCopy(triangle);
    return drawnSide == ((flags & MATERIAL_LEAVING) != 0);
}

// The normal a face of a medium has where a ray going `along` meets it: its waves (`wavy`, as its pictures of its bumps
// have them) where both the way given back and the way bent through by `eta` go to their own side of the face (`flat`,
// towards the ray); else the smooth one. (A wave's slope that turns a way back into the face hands it to a neighbouring
// wave, smaller than anything a ray can tell apart: that is left out)
float3 faceNormal(float3 along, float3 wavy, float3 smooth, float3 flat, float eta)
{
    float3 through;
    bool crosses = bent(along, wavy, eta, through);
    bool fits = dot(reflect(along, wavy), flat) > 0 && (!crosses || dot(through, flat) < 0);
    return fits ? wavy : smooth;
}

// How a face of a medium gives back light: as much as water does, or a clear solid by its own gloss, and as smooth as the
// game draws it where it draws it mirroring at all.
Gloss faceOfMedium(Material m, Surface s)
{
    Gloss gloss = glossAt(m, s, 0);
    gloss.rough = gloss.reflects > 0 ? gloss.rough : 0;
    if ((m.flags & MATERIAL_SOLID) == 0)
        gloss.reflects = WATER_BACK;
    gloss.metal = 0;
    return gloss;
}

// Which way the near face of a clear sheet leans where a way going `along` meets it, where light is `eta` times slower
// inside: as its bumps have it (`wavy`); and where the game blurs what is behind it as frosted glass does, by one of the
// tiny faces it is rough with, as often as each is met. (About: as if all of the blur came from one such face of a thin
// sheet, whose tilts are spread as evenly as the game's reads are. A wedge of tilt t turns the way by about (eta - 1) t,
// and reads spread evenly over a width w are as far apart as tilts of alpha / sqrt 2 each way)
float3 nearFace(Material m, float3 wavy, float3 along, float eta, float2 random)
{
    float frost = frostOf(m);
    if (frost <= 0 || eta <= 1)
        return wavy;
    float lean = min(frost / (sqrt(6.0) * (eta - 1)), 1);
    float side = dot(wavy, along) < 0 ? 1 : -1;
    return seenFacet(wavy * side, -along, lean, random) * side;
}

// How many times slower light is in a medium than in air: in water, or in a clear solid by as much as its faces give back
// (as a pane's glass is, surface.slang's throughPane).
float mediumEta(Material m)
{
    if ((m.flags & MATERIAL_SOLID) == 0)
        return WATER_ETA;
    // (as a byte of its gloss, an index goes in steps of 0.03: a lens's focus jumped as its index was slid)
    return m.eta > 0 ? m.eta : indexOf(float(m.gloss >> 8 & 0xff) / 255);
}

// How many times slower light at `band` is in a medium, as mediumEta has it for all wavelengths at once: in water as
// measured, and in a clear solid as window glass's colours part (solidIndex).
float mediumIndex(Material m, uint band)
{
    float eta = mediumEta(m);
    if (band == 4)
        return eta;
    // Closed solids store spectral spread in the otherwise unused coverage slot.
    // Scale the measured departure from the central index, never the light itself.
    return (m.flags & MATERIAL_SOLID) != 0
        ? max(1.0, eta + m.alpha * (solidIndex(eta, band) - eta)) : waterIndex(band);
}

// How wide a way from the eye is, in radians, where its colours part: as one shown pixel, or wider. How sharp textures
// are made (`Frame.spread`, which may be 0) does not change what an eye can tell apart; and between faces that lie the
// same way, the ways of the first and last wavelength differ only by what directions are kept to (packDirection)
float partsWide(float spread)
{
    return max(spread, 2 * length(frame->eye.up) / max(float(frame->shown.y), 1));
}

// Which of the eight wavelengths a way carries, as they part where it goes out of a clear thing whose faces do not lie
// the same way (a prism, cut glass, a ball of glass, waves): those from `lo` up to but not `hi` (`bands` is lo | hi << 4),
// all going one way, that of the one at their middle. Inside such a thing, `face` is the normal of the face the way came
// in by, facing where it came from, turned as the way is wherever it is given back inside: where the way goes out, how
// far its wavelengths have gone apart follows from that, each bent by its own index, from where it came from (Snell's
// law turned round). Where the faces it goes in and out by lie the same way (a pane, a slab, flat water), they come out
// together, and nothing parts. (How far aside they go from each other inside is left out: under a pixel for things
// smaller than a few metres; in large water seen from above, what lies in it would show its colours parting by about a
// pixel)
struct Parting
{
    uint bands;
    uint face;

    // All of them, going `along`, as if that were straight into what it may be in
    static Parting all(float3 along)
    {
        return { ALL_BANDS, packDirection(-along) };
    }

    uint lo() { return bands & 15; }
    uint hi() { return bands >> 4; }

    // How many times slower light at the one that stands for all it carries is in `m`
    float index(Material m)
    {
        return mediumIndex(m, middleBand(lo(), hi()));
    }

    // Into a clear thing by a face whose normal is `normal`, facing where it comes from
    [mutating]
    void into(float3 normal)
    {
        face = packDirection(normal);
    }

    // Given back inside by a face whose normal is `normal`
    [mutating]
    void mirror(float3 normal)
    {
        face = packDirection(reflect(unpackDirection(face), normal));
    }

    // Of `groups` groups of neighbours among the wavelengths it carries, the one `pick` (0 up to 1) falls in goes on, as
    // many times as bright, and none of the rest
    [mutating]
    void keep(uint groups, float pick, inout Bands carried)
    {
        uint lo = this.lo(), hi = this.hi();
        uint k = min(uint(pick * groups), groups - 1);
        uint from = lo + k * (hi - lo) / groups, to = lo + (k + 1) * (hi - lo) / groups;
        bands = from | to << 4;
        carried = carried * bandsFrom(from, to) * float(groups);
    }

    // Into `m` by a face whose normal is `normal` (facing where it comes from), coming `was`. For light that is not seen
    // where it goes out again but where it lands, in there as well (the sun's light into water, onto what lies in it),
    // its wavelengths part there already where their ways go apart by more than `spread` (radians), as `leave` has it.
    [mutating]
    void enter(Material m, float3 was, float3 normal, float spread, inout Random random, inout Bands carried)
    {
        face = packDirection(normal);
        uint lo = this.lo(), hi = this.hi();
        if (hi - lo < 2)
            return;
        float3 first, last;
        bent(was, normal, mediumIndex(m, lo), first);
        bent(was, normal, mediumIndex(m, hi - 1), last);
        uint groups = partsOver(length(first - last), spread, hi - lo);
        if (groups >= 2)
            keep(groups, random.next(), carried);
    }

    // Going out of `m` by a face whose normal is `normal` (facing in), coming `was`, bent by `eta` in there (`index`):
    // where its wavelengths part by more than `spread` (radians), how wide the way is, they go on in groups of neighbours,
    // one for each `spread` they part (partsOver), of which one goes on by chance, as many times as bright and with none
    // of the rest: `along` is its way. Which one is `pick` (0 up to 1), or where that is below 0 the next of `random`.
    // 0: nothing parted; 1: parted; 2: parted, but the group that goes on cannot get out there (all of it comes back in).
    [mutating]
    uint leave(Material m, float3 was, float3 normal, float eta, float spread, float pick, inout Random random,
        inout float3 along, inout Bands carried)
    {
        uint lo = this.lo(), hi = this.hi();
        if (hi - lo < 2)
            return 0;
        float3 into = unpackDirection(face);
        float3 back;
        bent(-was, -into, 1 / eta, back);
        float3 first, last;
        bool firstOut = through(-back, into, normal, mediumIndex(m, lo), first);
        bool lastOut = through(-back, into, normal, mediumIndex(m, hi - 1), last);
        if (!firstOut && !lastOut)
            return 0;
        // (where the one gets out and the other does not, they part as far as can be)
        uint groups = partsOver(firstOut && lastOut ? length(first - last) : 2, spread, hi - lo);
        if (groups < 2)
            return 0;
        keep(groups, pick < 0 ? random.next() : pick, carried);
        float3 on;
        if (!through(-back, into, normal, index(m), on))
            return 2;
        along = on;
        return 1;
    }
};

// What a medium takes of light of each wavelength over each unit of length. Water: what pure water takes, and what is
// dissolved in it. A clear solid: as its material holds it, worked out once for all (store.rs's GpuMaterial::solid).
Bands mediumTakes(Material m)
{
    if ((m.flags & MATERIAL_SOLID) == 0)
        return waterTakes(m.more, frame->unitsPerMeter);
    return Bands(float4(m.tint, m.cutout), float4(m.glowByAlpha, m.more));
}

// Of light falling evenly on a medium, how much its depths give back the way it came, at each wavelength: in water, as
// much as what is dissolved in it sends back of what it scatters, against all that water and that take (waterGivesBack);
// in a clear solid, nothing.
Bands mediumGivesBack(Material m)
{
    if ((m.flags & MATERIAL_SOLID) != 0)
        return Bands(0);
    return waterGivesBack(m.more, m.glow, frame->unitsPerMeter);
}

// The water or clear solid a shadow ray goes through: up to where it first goes out of it, and from where it last goes
// into it; and which it is, its material's number and 1, 0 where the ray met none. (Where it goes out and in again
// between the two, that part is counted as if it were all in it; such places are few)
struct Wet
{
    float leaves;
    float enters;
    uint medium;

    static Wet dry()
    {
        Wet wet = { 1e30, -1, 0 };
        return wet;
    }

    // A way as one number, where it lies on an eight-sided shape folded out flat, to 1/65535 of that across: well
    // within a hundredth of a degree
    static uint way(float3 n)
    {
        n /= abs(n.x) + abs(n.y) + abs(n.z);
        float2 sides = float2(n.x >= 0 ? 1 : -1, n.y >= 0 ? 1 : -1);
        float2 flat = n.z >= 0 ? n.xy : (1 - abs(n.yx)) * sides;
        uint2 at = uint2(round(saturate(flat * 0.5 + 0.5) * 65535));
        return at.x | at.y << 16;
    }

    static float3 wayOf(uint packed)
    {
        float2 flat = float2(packed & 0xffff, packed >> 16) / 65535 * 2 - 1;
        float3 n = float3(flat, 1 - abs(flat.x) - abs(flat.y));
        float folded = saturate(-n.z);
        n.x += n.x >= 0 ? -folded : folded;
        n.y += n.y >= 0 ? -folded : folded;
        return normalize(n);
    }

    // Whether light that came through it along the ray (from `from` in the `layers`, `along`, from its far end) came
    // from `towards` as straight as so wide a source (`radius`, as an angle) is, where light is `eta` times slower in it:
    // where it was in by one face and out by another, bent at both, only where those lie as good as the same way. (Where
    // it was in by one face only, as into water, or not known, taken so: little is known there of where else it went)
    bool straight(float3 from, float3 along, uint layers, float3 towards, float radius, float eta)
    {
        bool goesOut = leaves < 1e30, goesIn = enters >= 0;
        if (!(goesIn && goesOut && enters < leaves))
            return true;
        float3 inside, out, inBy, outBy;
        faces(from, along, layers, inBy, outBy);
        if (!bent(along, dot(along, inBy) < 0 ? inBy : -inBy, eta, inside)
            || !bent(inside, dot(inside, outBy) < 0 ? outBy : -outBy, 1 / eta, out))
            return false;
        return dot(out, towards) >= 1 - 0.5 * radius * radius;
    }

    // Which way the faces lie that the ray went in by where it `enters` and out by where it `leaves`, as `lets` found
    // them: looked for again only here, where it matters, for every shadow ray that carried them would take that much
    // longer. (The same ray meets them at the same distances. Of two such faces just as far, the first that this walk
    // meets; and each as one number, `Wet.way`, as `lets` had them)
    void faces(float3 from, float3 along, uint layers, out float3 inBy, out float3 outBy)
    {
        inBy = along;
        outBy = along;
        RayDesc ray;
        ray.Origin = from;
        ray.Direction = along;
        ray.TMin = 0;
        ray.TMax = 1e7;
        RayQuery<RAY_FLAG_CULL_OPAQUE> query;
        query.TraceRayInline(scene, RAY_FLAG_NONE, layers, ray);
        bool foundIn = false, foundOut = false;
        while (query.Proceed())
        {
            if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE)
                continue;
            float at = query.CandidateTriangleRayT();
            if ((at != leaves || foundOut) && (at != enters || foundIn))
                continue;
            uint instance = query.CandidateInstanceID(), part = query.CandidateGeometryIndex();
            Material* m = frame->materials + materialOf(instance, part);
            if ((m.flags & MATERIAL_MEDIUM) == 0 || !query.CandidateTriangleFrontFace())
                continue;
            uint triangle = query.CandidatePrimitiveIndex();
            Surface s = surfaceAt(instance, part, triangle, query.CandidateTriangleBarycentrics(),
                query.CandidateObjectToWorld3x4());
            bool goesOut = leavesMedium(m.flags, m.tintByAlpha, triangle, s.flat, along);
            if (goesOut ? at != leaves || foundOut : at != enters || foundIn)
                continue;
            if (goesOut)
                outBy = wayOf(way(s.flat));
            else
                inBy = wayOf(way(s.flat));
            foundOut = foundOut || goesOut;
            foundIn = foundIn || !goesOut;
            if (foundIn && foundOut)
                query.Abort();
        }
    }

    // What gets through of it, to a place so far along the ray
    Bands kept(float distance)
    {
        if (medium == 0)
            return Bands(1);
        bool goesOut = leaves < 1e30, goesIn = enters >= 0;
        // (in from outside, and out again; or out, and maybe in again further on)
        float length = goesIn && goesOut && enters < leaves ? leaves - enters
            : (goesOut ? leaves : 0) + (goesIn ? max(distance - enters, 0) : 0);
        return keptOver(mediumTakes(frame->materials[medium - 1]), length);
    }
}

// How much gets through what a shadow ray may have met so far from its start, and what has no holes for light stops it.
float lets(uint instance, uint part, uint triangle, bool front, float2 corner, float3x4 toWorld, float3 along,
    float distance)
{
    Wet wet = Wet.dry();
    return lets(instance, part, triangle, front, corner, toWorld, along, distance, wet);
}

// The same, and the water it goes through.
float lets(uint instance, uint part, uint triangle, bool front, float2 corner, float3x4 toWorld, float3 along,
    float distance, inout Wet wet)
{
    uint material = materialOf(instance, part);
    Material* m = frame->materials + material;
    uint flags = m.flags;
    // (what is only there to shine does not stop light)
    if ((flags & (MATERIAL_ADD | MATERIAL_MEDIUM)) == MATERIAL_ADD)
        return 1;
    bool cutout = (flags & (MATERIAL_CUTOUT | MATERIAL_MEDIUM)) == MATERIAL_CUTOUT;
    const uint BESIDES = MATERIAL_MULTIPLY | MATERIAL_MEDIUM | MATERIAL_PREMULTIPLIED | MATERIAL_CLEAR;
    if (cutout || ((flags & (MATERIAL_ALPHA | BESIDES)) == MATERIAL_ALPHA && (m.gloss >> 8 & 0xff) == 0))
    {
        Veil veil = Veil.at(instance, part, triangle, corner, toWorld);
        if (!cutout && laid(along, distance, veil.flat))
            return 1;
        float alpha = veil.alpha(m, 0.05 * veil.texelSpread);
        return cutout ? (alpha >= m.cutout ? 0 : 1) : 1 - saturate(alpha);
    }
    if ((flags & (MATERIAL_ALPHA | MATERIAL_MULTIPLY | MATERIAL_MEDIUM)) == 0)
        return 0;
    bool medium = (flags & MATERIAL_MEDIUM) != 0;
    // (the turned copy of a medium's face lies where the face does: it is the same crossing, and of the two only one faces
    // the ray, the one a ray that stops at what faces it meets)
    if (medium && !front)
        return 1;
    Surface s = surfaceAt(instance, part, triangle, corner, toWorld);
    if (medium)
    {
        if (leavesMedium(flags, m.tintByAlpha, triangle, s.flat, along))
            wet.leaves = min(wet.leaves, distance);
        else
            wet.enters = max(wet.enters, distance);
        wet.medium = material + 1;
    }
    else if (laid(along, distance, s.flat))
        return 1;
    return lets(s, *m, along);
}

// The same, where more has to be known of it.
float lets(Surface s, Material m, float3 along)
{
    // What glass and water mirror away does not get through
    float by = 1;
    if ((m.flags & (MATERIAL_MEDIUM | MATERIAL_ALPHA)) != 0 && (m.gloss >> 8 & 0xff) != 0)
    {
        Gloss gloss = glossAt(m, s, 0.05 * s.texelSpread);
        float upright = abs(dot(s.normal, along));
        by = (m.flags & MATERIAL_MEDIUM) != 0 ? 1 - givenBack(gloss, upright) : throughPane(gloss, upright);
    }
    if ((m.flags & MATERIAL_MEDIUM) != 0)
        return by;
    Shown shown = shownAt(m, s, 0.05 * s.texelSpread);
    if ((m.flags & MATERIAL_MULTIPLY) != 0)
        return dot(darkens(m, shown), float3(0.2126, 0.7152, 0.0722));
    // (clear matter lets through what its colours say)
    if ((m.flags & MATERIAL_CLEAR) != 0)
        return by * dot(saturate(shown.color), float3(0.2126, 0.7152, 0.0722));
    if ((m.flags & MATERIAL_ALPHA) != 0)
    {
        // Flames are clear, however much of what is behind them they outshine: only what hides more of it than it shines,
        // as smoke does that is drawn with them, stops light
        float shines = flames(m) ? max(shown.glow.x, max(shown.glow.y, shown.glow.z)) / m.bright : 0;
        return by * (1 - saturate(saturate(shown.alpha) - shines));
    }
    return 0;
}

// Light that is nearly gone goes on by chance only, and counts for more when it does.
void thins(inout float through, float3 from, float3 along)
{
    const float FEW = 0.25;
    if (through >= FEW || through <= 0)
        return;
    uint2 of = asuint(along.xy) ^ asuint(from.yz) ^ uint2(asuint(through), asuint(along.z));
    Random random = Random(of, frame->number, 10);
    through = random.next() * FEW < through ? FEW : 0;
}

// How much light gets from one place to another: walls stop it from either side, see-through surfaces let some by.
// A screen-space visibility query can prove a blocker, never the absence
// of one behind it or outside the view. Reject projected plane extensions
// and silhouettes by testing the actual triangle at the crossing. Leave
// cutouts, layered glass and missed intervals to ordinary visibility.
bool screenBlocked(float3 from, float3 along, float until, uint layers)
{
    if ((layers & LAYER_WORLD) == 0)
        return false;
    float3 relative = from - frame->eye.position;
    float step = max(0.012 * length(relative), 0.02 * frame->unitsPerMeter);
    float start = step * 0.18;
    [loop]
    for (uint i = 0; i < 6 && start < until; ++i)
    {
        float end = min(start + step, until);
        uint pixel;
        if (!projectedPixel(relative + along * (0.5 * (start + end)), pixel))
            break;
        uint* record = visibleAt(pixel, 0);
        if (asfloat(record[0]) > 0)
        {
            float3 normal = unpackDirection(record[1]);
            float den = dot(normal, along);
            float t = (asfloat(record[2]) - dot(normal, relative)) / den;
            if (abs(den) > 1e-4 && t >= start && t < end)
            {
                uint q;
                if (projectedPixel(relative + along * t, q))
                {
                    uint* next = visibleAt(q, 0);
                    if (asfloat(next[0]) > 0 && (frame->materials[materialOf(next[3], next[4])].flags & MATERIAL_CUTOUT) == 0)
                    {
                        Instance* inst = frame->instances + next[3];
                        uint* indices = inst.indices + inst.parts[next[4]].firstIndex + next[5] * 3;
                        float3 a = mul(inst.now, float4(inst.vertices[indices[0]].position, 1));
                        float3 ab = mul(inst.now, float4(inst.vertices[indices[1]].position, 1)) - a;
                        float3 ac = mul(inst.now, float4(inst.vertices[indices[2]].position, 1)) - a;
                        float3 p = cross(along, ac);
                        float det = dot(ab, p);
                        float3 r = from - a;
                        float3 v = cross(r, ab);
                        float3 hit = float3(dot(r,p), dot(along,v), dot(ac,v)) / det;
                        if (abs(det) > 1e-8 && min(hit.x, hit.y) > 0 && hit.x + hit.y < 1 &&
                            hit.z > start && hit.z < end)
                            return true;
                    }
                }
            }
        }
        start = end;
        step *= 2.8;
    }
    return false;
}

float passage(float3 from, float3 along, float distance, uint layers)
{
    Wet wet = Wet.dry();
    return passage(from, along, distance, layers, wet);
}

// The same, and what of each wavelength the water on the way lets by: as much as `wet` says, if this is not 0.
float passage(float3 from, float3 along, float distance, uint layers, out Wet wet, bool worldOnly = false)
{
    wet = Wet.dry();
    if (!worldOnly && (frame->flags & FRAME_SCREEN_PATHS) != 0 && screenBlocked(from, along, distance, layers))
        return 0;
    RayDesc ray;
    ray.Origin = from;
    ray.Direction = along;
    ray.TMin = 0;
    ray.TMax = distance;
    RayQuery<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, layers, ray);
    float through = 1;
    while (query.Proceed())
    {
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE)
            continue;
        through *= lets(query.CandidateInstanceID(), query.CandidateGeometryIndex(), query.CandidatePrimitiveIndex(),
            query.CandidateTriangleFrontFace(), query.CandidateTriangleBarycentrics(), query.CandidateObjectToWorld3x4(),
            along, query.CandidateTriangleRayT(), wet);
        thins(through, from, along);
        if (through <= 0)
            query.CommitNonOpaqueTriangleHit();
    }
    return query.CommittedStatus() == COMMITTED_TRIANGLE_HIT ? 0 : through;
}

// How much light gets to a place in the world from behind the sky. Where the game says where its world ends, that is
// where a ray meets such an end before anything else, and nowhere else; so no light gets in where the map's maker left a
// wall out.
float passageOfSky(float3 from, float3 along, uint layers)
{
    Wet wet = Wet.dry();
    return passageOfSky(from, along, layers, wet);
}

// The same, and the water on the way, as `passage` has it.
float passageOfSky(float3 from, float3 along, uint layers, out Wet wet, bool worldOnly = false)
{
    if ((frame->flags & FRAME_CLOSED) == 0)
        return passage(from, along, 1e7, layers, wet, worldOnly);
    wet = Wet.dry();
    if (!worldOnly && (frame->flags & FRAME_SCREEN_PATHS) != 0 && screenBlocked(from, along, 1e7, layers))
        return 0;
    RayDesc ray;
    ray.Origin = from;
    ray.Direction = along;
    ray.TMin = 0;
    ray.TMax = 1e7;
    RayQuery<RAY_FLAG_NONE> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, layers | LAYER_OPENING, ray);
    float through = 1;
    while (query.Proceed())
    {
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE)
            continue;
        through *= lets(query.CandidateInstanceID(), query.CandidateGeometryIndex(), query.CandidatePrimitiveIndex(),
            query.CandidateTriangleFrontFace(), query.CandidateTriangleBarycentrics(), query.CandidateObjectToWorld3x4(),
            along, query.CandidateTriangleRayT(), wet);
        thins(through, from, along);
        if (through <= 0)
            query.Abort();
    }
    bool opens = query.CommittedStatus() == COMMITTED_TRIANGLE_HIT
        && query.CommittedInstanceContributionToHitGroupIndex() == OPENS && query.CommittedTriangleFrontFace();
    return opens ? through : 0;
}

// The water on a way, whatever else stands on it: the way through it of the light that gets by all that. (Where it is
// remembered how often light gets somewhere apart from what of it water takes, as on a patch: a ray that something
// stops before it is out of the water does not find that.)
Wet waterOn(float3 from, float3 along, float distance, uint layers)
{
    Wet wet = Wet.dry();
    RayDesc ray;
    ray.Origin = from;
    ray.Direction = along;
    ray.TMin = 0;
    ray.TMax = distance;
    RayQuery<RAY_FLAG_CULL_OPAQUE> query;
    query.TraceRayInline(scene, RAY_FLAG_NONE, layers, ray);
    while (query.Proceed())
    {
        if (query.CandidateType() != CANDIDATE_NON_OPAQUE_TRIANGLE)
            continue;
        uint instance = query.CandidateInstanceID(), part = query.CandidateGeometryIndex();
        uint material = materialOf(instance, part);
        Material* m = frame->materials + material;
        // (of a medium's face and its turned copy, as `lets` has it, the one that faces the ray)
        if ((m.flags & MATERIAL_MEDIUM) == 0 || !query.CandidateTriangleFrontFace())
            continue;
        uint triangle = query.CandidatePrimitiveIndex();
        Surface s = surfaceAt(instance, part, triangle, query.CandidateTriangleBarycentrics(),
            query.CandidateObjectToWorld3x4());
        float at = query.CandidateTriangleRayT();
        if (leavesMedium(m.flags, m.tintByAlpha, triangle, s.flat, along))
            wet.leaves = min(wet.leaves, at);
        else
            wet.enters = max(wet.enters, at);
        wet.medium = material + 1;
    }
    return wet;
}

// What the renderer says of an instance that is an end of the world.
static const uint OPENS = 1;

// A place far enough out of a surface that a ray from there does not meet it again.
float3 outOf(float3 place, float3 flat)
{
    float3 size = abs(place);
    return place + flat * (0.03 + 4e-6 * max(size.x, max(size.y, size.z)));
}

// Where a ray met something: a hair before that, so that in a corner it is not behind the other wall.
float3 reached(float3 from, float3 along, float distance)
{
    float3 at = from + along * distance;
    float3 size = abs(at);
    return at - along * min(0.004 + 2e-6 * max(size.x, max(size.y, size.z)), distance);
}

// A surface that light falls on.
struct Lit
{
    float3 place;
    float3 flat;
    float3 normal;
    bool far; // in the surroundings
    Dent dent; // where under that place it is in truth
    uint3 which; // the triangle, if that is known
    // The water it lies in, if this is not 0: its material, 1 more. (Read only where it is known to be said: Way.within)
    uint medium;
    // It is water's surface, met from above: as what stands for the depths under it, which give back of the light that
    // falls on that (Shore), or as itself where it mirrors. Its patch is of what falls there
    bool depths;

    float3 start()
    {
        return outOf(place, flat);
    }

    // What of the scene can stand in its light
    uint layers()
    {
        return far ? LAYER_FAR : LAYER_WORLD | LAYER_OWN;
    }
};

Lit litAt(float3 place, uint flat, uint normal, uint layer)
{
    Lit lit;
    lit.place = place;
    lit.flat = unpackDirection(flat);
    lit.normal = unpackDirection(normal);
    lit.far = (layer & LAYER_FAR) != 0;
    lit.dent = Dent.none();
    lit.which = 0;
    lit.medium = 0;
    lit.depths = false;
    return lit;
}

Lit litAt(Seen seen)
{
    return litAt(seen.place, seen.flat, seen.normal, seen.layer);
}

// A normal may lean so far that a way goes into the surface itself. There it would meet the next bump, and go on.
float3 above(float3 along, float3 flat)
{
    float into = dot(along, flat);
    return into <= 0 ? normalize(along - (2 * into - 1e-3) * flat) : along;
}

// Which way light goes on that came along a way to a surface that gives it back as from a mirror, for each that comes
// evenly from all around; and how much of it does.
float3 glanced(Skin skin, float3 flat, float2 random, out float share)
{
    return above(skin.glance(random, share), flat);
}

// Keep the direct sun, cached surface lighting and shafts on the same visibility
// rule. Other sky samples, lamp shadows, reflections and caustics retain their paths.
float sunlightPassage(float3 from, float3 along, uint layers, out Wet wet)
{
    return passageOfSky(from, along, layers, wet, (frame->flags & FRAME_WORLD_SUN) != 0);
}

// The sun's light on a surface straight from it, coming `along`; `wet`: the water or clear solid on the way.
Bands sunStraight(Lit lit, float3 along, out Wet wet)
{
    wet = Wet.dry();
    float upright = dot(along, lit.normal);
    if (frame->sun.most() <= 0 || upright <= 0 || dot(along, lit.flat) <= 0)
        return Bands(0);
    float3 from = lit.start();
    float open = lit.dent.lets(along, lit.flat);
    if (open <= 0)
        return Bands(0);
    float through = lit.far ? passage(from, along, 1e7, LAYER_FAR, wet) : sunlightPassage(from, along, lit.layers(), wet);
    if (through <= 0)
        return Bands(0);
    return frame->sun * wet.kept(1e7) * (open * through * upright);
}

// The sun's light on a surface. `mirrored`: how bright that is for each of it, as from a mirror. `looked`: the eye
// looks at it, so paths from the sun are sent to it where they are needed, and the light they bring to it is kept from
// now on.
Bands sunOn(Lit lit, Skin skin, inout Random random, out float mirrored, bool looked)
{
    mirrored = skin.mirrors(frame->sunTowards, frame->sunRadius);
    float3 along = normalize(frame->sunTowards
        + mul(float3(onDisc(random.both()) * frame->sunRadius, 0), around(frame->sunTowards)));
    Wet wet;
    Bands falls = sunStraight(lit, along, wet);
    if ((frame->flags & FRAME_CAUSTICS) == 0 || lit.far)
        return falls;
    // And what water and clear solids bent to it, or mirrors turned, as shaders/caustics.slang's paths from the sun
    // found. Where the way to the sun goes through such a face, it is one or the other: once paths were sent from all
    // places the sun's light may come from to it by way of the face of it nearest the sun (`far`), and what they
    // brought is known, that, else the way straight through alone, so that nothing is counted twice: where that way
    // still comes from the sun (`Wet.straight`), else what paths brought so far. Bent light is taken as matt: only what
    // came straight is mirrored
    bool covers = false, straight = true;
    if (wet.medium != 0)
    {
        Material m = frame->materials[wet.medium - 1];
        float far = max(wet.leaves < 1e30 ? wet.leaves : 0, wet.enters);
        covers = causticsCover(lit.place, far, causticAside(mediumEta(m), (m.flags & MATERIAL_SOLID) != 0), looked);
        straight = wet.straight(lit.start(), along, lit.layers(), frame->sunTowards, frame->sunRadius, mediumEta(m));
    }
    bool known;
    Bands bent = causticAt(lit.place, lit.flat, looked, FROM_SUN, wet.medium == 0, known);
    if (wet.medium != 0 && !(covers && known) && straight)
        return falls;
    if (wet.medium != 0)
        falls = Bands(0);
    if (bent.most() <= 0)
        return falls;
    mirrored *= falls.brightness() / max(falls.brightness() + bent.brightness(), 1e-30);
    return falls + bent;
}

Bands sunOn(Lit lit, Skin skin, inout Random random, out float mirrored)
{
    return sunOn(lit, skin, random, mirrored, false);
}

// What falls on a surface from a place in a lamp, if nothing is in between.
struct Arriving
{
    float3 along;
    float distance;
    Bands light;
};

Arriving arriving(Lit lit, Lamp lamp, float3 place)
{
    Arriving a;
    float3 way = place - lit.place;
    float square = max(dot(way, way), 1e-6);
    a.distance = sqrt(square);
    a.along = way / a.distance;
    float strength = max(dot(a.along, lit.normal), 0) * (dot(a.along, lit.flat) > 0 ? 1 : 0)
        / max(square, lamp.radius * lamp.radius);
    if (lamp.power > 0)
    {
        float within = dot(-a.along, lamp.along);
        strength *= within > lamp.outer
            ? within * pow(saturate((within - lamp.outer) / max(lamp.inner - lamp.outer, 1e-4)), lamp.power) : 0;
    }
    a.light = lamp.strength * strength;
    if (lamp.throws != 0 && strength > 0)
    {
        // (where on the picture, from the middle of its lens: the light comes from all over the bulb, but the lens
        // shows the picture as sharp as it is. From where on the bulb the light is looked for, the picture's fine lines
        // would move about by the bulb's size each time, and come out as a blur)
        float3 leaves = normalize(lit.place - lamp.place);
        float ahead = dot(leaves, lamp.along);
        float2 at = float2(dot(leaves, lamp.right), -dot(leaves, lamp.up)) / max(ahead, 1e-4);
        bool within = ahead > 0 && all(abs(at) < 1);
        a.light = within ? a.light * surfaceBands(textures[NonUniformResourceIndex(lamp.picture)]
            .SampleLevel(smooth, at * 0.5 + 0.5, 0).rgb) : Bands(0);
    }
    return a;
}

// How much of the strength of something that glows there would be on a surface with nothing in between, about; and how
// much that matters.
float reach(Lit lit, Skin skin, Glow* glow)
{
    float3 way = glow.middle - lit.place;
    float square = max(dot(way, way), 1e-6);
    float less = rsqrt(square);
    float3 along = way * less;
    // (some of it may be over the horizon where its middle is not)
    float wide = glow.radius * less;
    if (lit.far || dot(along, lit.flat) <= -wide)
        return 0;
    return saturate(dot(along, lit.normal) + wide) / max(square, glow.square) * skin.worth(along, wide);
}

// How much of its light there is on a surface, shadows included: from one place on it, for all.
Bands glowOn(Lit lit, Skin skin, uint which, inout Random random, out float mirrored)
{
    Glow* glow = frame->glows + which;
    Spark spark = glow.sparks[min(uint(random.next() * SPARKS), SPARKS - 1)];
    float3 way = spark.place - lit.place;
    float square = max(dot(way, way), 1e-6);
    float away = sqrt(square);
    float3 along = way / away;
    mirrored = skin.mirrors(along, sqrt(glow.square) / away);
    float strength = dot(along, lit.flat) > 0 ? max(dot(along, lit.normal), 0) / max(square, glow.square) : 0;
    if (spark.flat != 0)
        strength *= max(-dot(along, unpackDirection(spark.flat)), 0);
    if (strength > 0)
        strength *= lit.dent.lets(along, lit.flat);
    if (strength <= 0)
        return Bands(0);
    // (neither does what shines stop its own light, nor who holds it)
    float before = 0.1 + 0.001 * away + (glow.held != 0 ? HOLD * frame->unitsPerMeter : 0);
    float until = max(away - before, 0);
    Wet wet;
    float through = passage(lit.start(), along, until, lit.layers(), wet);
    if (through <= 0)
        return Bands(0);
    return glow.strength * wet.kept(until) * (strength * through);
}

// How far what the viewer holds is from whatever of them could be in its light, in meters.
static const float HOLD = 0.4;

// What water and clear solids bent of lamps' light to a surface, or mirrors turned, as the paths shaders/caustics.slang
// sends from the lamps it picks found; `known`: whether that is known there. If `looked`, patches for it are made where
// those paths came near of late.
Bands lampsBent(Lit lit, bool looked, out bool known)
{
    known = false;
    if ((frame->flags & FRAME_CAUSTICS) == 0 || lit.far)
        return Bands(0);
    return causticAt(lit.place, lit.flat, looked, FROM_LAMPS, known);
}

// Whether a lamp's light that went through water or a clear solid on its way to a surface comes from shaders/caustics.slang's
// paths there, and is to be left out where it comes straight.
bool lampBentThere(Lit lit, uint which, Wet wet)
{
    if (wet.medium == 0 || (frame->flags & FRAME_CAUSTICS) == 0 || lit.far || !lampBends(which))
        return false;
    bool known;
    causticAt(lit.place, lit.flat, false, FROM_LAMPS, known);
    return known;
}

// All lamps' light on a surface: one of them, picked by how much it would bring, for all; and so that of what else `glows`;
// and what water and clear solids bent of it, and mirrors turned. (That is taken as matt: only what came straight is
// mirrored)
Bands lampsOn(Lit lit, Skin skin, bool glows, inout Random random, out float mirrored)
{
    return lampsOn(lit, skin, glows, false, random, mirrored);
}

// The same; and if `looked`, patches of the light lamps' paths bring are made there, where they came near of late.
Bands lampsOn(Lit lit, Skin skin, bool glows, bool looked, inout Random random, out float mirrored)
{
    bool known;
    Bands bent = lampsBent(lit, looked, known);
    Bands falls = lampsStraight(lit, skin, glows, random, mirrored);
    if (bent.most() <= 0)
        return falls;
    mirrored *= falls.brightness() / max(falls.brightness() + bent.brightness(), 1e-30);
    return falls + bent;
}

// The same, of what comes straight from them.
Bands lampsStraight(Lit lit, Skin skin, bool glows, inout Random random, out float mirrored)
{
    mirrored = 0;
    float sum = 0;
    Arriving picked = {};
    float picks = 0;
    uint which = 0;
    float3 at = onBall(random.both());
    for (uint i = 0; i < frame->lampCount; i++)
    {
        Lamp lamp = frame->lamps[i];
        Arriving a = arriving(lit, lamp, lamp.place + at * lamp.radius);
        float much = (lamp.far != 0) == lit.far ? a.light.brightness() : 0;
        if (much <= 0)
            continue;
        float3 way = lamp.place - lit.place;
        float away = length(way);
        float wide = lamp.radius / max(away, lamp.radius);
        much *= skin.worth(way / max(away, 1e-3), wide);
        sum += much;
        if (much > 0 && random.next() * sum < much)
        {
            picked = a;
            picks = much;
            which = i;
        }
    }
    uint glowing = NONE;
    for (uint i = 0; glows && i < frame->state->glows; i++)
    {
        float much = frame->glows[i].bright * reach(lit, skin, frame->glows + i);
        sum += much;
        if (much > 0 && random.next() * sum < much)
        {
            picks = much;
            glowing = i;
        }
    }
    if (glowing != NONE)
        return glowOn(lit, skin, glowing, random, mirrored) * (sum / picks);
    if (picks <= 0)
        return Bands(0);
    Lamp lamp = frame->lamps[which];
    float3 way = lamp.place - lit.place;
    float away = length(way);
    mirrored = skin.mirrors(way / max(away, 1e-3), lamp.radius / max(away, lamp.radius));
    float through = lit.dent.lets(picked.along, lit.flat);
    if (through <= 0)
        return Bands(0);
    float until = max(picked.distance - lamp.holder, 0);
    Wet wet;
    through *= passage(lit.start(), picked.along, until, lit.layers(), wet);
    if (through <= 0 || lampBentThere(lit, which, wet))
        return Bands(0);
    return picked.light * wet.kept(until) * (through * sum / picks);
}

Bands skyBands(float3 along)
{
    float plain = airPlain();
    Bands air = plain > 0 ? airAt(along) : Bands(0);
    if (plain >= 1)
        return air;
    Bands picture = frame->skyPlain;
    if (frame.sky >= 0)
        picture = lightBands(skyAt(along) * (frame->skyStrength / max(frame->state->skyMean, 1e-6)));
    return plain > 0 ? picture * (1 - plain) + air * plain : picture;
}

// Only reflection rays may call this. A visible sky sample remains live,
// just like visible geometry. At the viewport edge only the portion of a
// reflected footprint outside the available buffer is missing.
float reflectionGap(Hit hit, float3 from, float3 along, float cone)
{
    if (frame->probeCount == 0)
        return 0;
    if (!hit.any)
    {
        uint p;
        if (along.z > 0 && projectedPixel(along, p) && asfloat(visibleAt(p, 0)[0]) == 0)
            return 0;
        return 1;
    }
    float3 relative = from + hit.distance * along - frame->eye.position;
    float2 size = float2(frame->size);
    float2 pixel = frame->eye.findAlong(relative, size) - frame->jitter;
    float2 edge = min(pixel, size - pixel);
    float radius = clamp(cone * hit.distance / max(frame->spread * length(relative), 1e-5), 1.0, 6.0);
    return 1 - smoothstep(0.0, radius, min(edge.x, edge.y));
}

// Compact inverse-distance interpolation. Fade the second sample to zero
// at the third one's distance, avoiding a step when neighbours exchange.
Bands probeLight(float3 place, float3 along)
{
    float3 d = 1e30;
    uint2 slots = 0;
    [loop]
    for (uint i = 0; i < frame->probeCount; ++i)
    {
        uint4 record = frame->probes[i];
        float3 delta = place - asfloat(record.xyz);
        float r = dot(delta, delta);
        if (r < d.x)
        {
            d = float3(r, d.xy);
            slots = uint2(record.w, slots.x);
        }
        else if (r < d.y)
        {
            d.zy = float2(d.y, r);
            slots.y = record.w;
        }
        else
            d.z = min(d.z, r);
    }
    float3 color = environmentAt(slots.x, along);
    if (frame->probeCount > 1)
    {
        float2 weight = saturate(1 - d.xy / max(d.z, 1e-6));
        weight = weight * weight / max(d.xy, 1e-5);
        float blend = weight.y / max(weight.x + weight.y, 1e-20);
        if (blend > 0)
            color = lerp(color, environmentAt(slots.y, along), blend);
    }
    return lightBands(color * frame->probeWhite);
}

// A black placeholder cannot replace a visible footprint, including
// the partial footprint at a screen edge. Retain the source radiance.
float filledGap(Hit hit, float3 from, float3 along, float cone, out Bands fill)
{
    fill = Bands(0);
    float gap = reflectionGap(hit, from, along, cone);
    if (gap > 0)
    {
        fill = probeLight(from, along);
        if (!(fill.most() > 0))
            return 0;
    }
    return gap;
}

// How much of the sky is the air's own light: where there is a table of it and the game's picture of the sky is plain.
// (Where there is no picture, the sky is as even as it is told to be: made scenes keep what they say)
float airPlain()
{
    if (frame->airFit <= 0 || frame.sky < 0)
        return 0;
    return saturate(frame->state->skyPlain);
}

static const uint AIR_ROWS = 48;
static const uint AIR_COLUMNS = 24;
static const float AIR_NIGHT = 2e-4 / 134640.0; // specter_core::air::NIGHT_GLOW
static const float HAZE_G = 0.70;

// The light of the air from way `along`, as specter_core::air::look reads its table: the rows by the sine of the way's
// height, their square root; the columns by its angle around from the sun's, theirs.
Bands airAt(float3 along)
{
    float3 up = frame->airUp, sun = frame->airSun;
    float high = dot(along, up);
    float3 flat = along - high * up, sunFlat = sun - dot(sun, up) * up;
    float sizes = dot(flat, flat) * dot(sunFlat, sunFlat);
    float around = sizes > 1e-12 ? acos(clamp(dot(flat, sunFlat) * rsqrt(sizes), -1, 1)) : 0;
    float x = sqrt(saturate(high)) * (AIR_ROWS - 1), y = sqrt(around / PI) * (AIR_COLUMNS - 1);
    uint i = min(uint(x), AIR_ROWS - 2), j = min(uint(y), AIR_COLUMNS - 2);
    float fx = x - i, fy = y - j;
    float4* at = frame->air + (i * AIR_COLUMNS + j) * 4;
    float4* above = at + AIR_COLUMNS * 4;
    float w00 = (1 - fx) * (1 - fy), w01 = (1 - fx) * fy, w10 = fx * (1 - fy), w11 = fx * fy;
    Bands rest = Bands(at[0] * w00 + at[4] * w01 + above[0] * w10 + above[4] * w11,
        at[1] * w00 + at[5] * w01 + above[1] * w10 + above[5] * w11);
    Bands haze = Bands(at[2] * w00 + at[6] * w01 + above[2] * w10 + above[6] * w11,
        at[3] * w00 + at[7] * w01 + above[3] * w10 + above[7] * w11);
    // (the haze's phase: Cornette and Shanks', as specter_core::air::haze_phase)
    float c = dot(along, sun), g2 = HAZE_G * HAZE_G, q = 1 + g2 - 2 * HAZE_G * c;
    float phase = 3 / (8 * PI) * (1 - g2) / (2 + g2) * (1 + c * c) / (q * sqrt(q));
    return (rest + haze * phase + Bands(AIR_NIGHT * (1 + milkyWay(along)))) * frame->airFit;
}

// The galaxy's north pole and its middle, among the stars (J2000: 192.86, +27.13 and 266.40, -28.94 degrees)
static const float3 GALAXY_POLE = float3(-0.8676, -0.1981, 0.4560);
static const float3 GALAXY_MIDDLE = float3(-0.0549, -0.8734, -0.4838);

// The Milky Way, over the night's own light where the stars show: the light of the stars too many and too faint to tell
// apart along the galaxy's plane. Roughly: about as bright again as the night's own light in its band, twice toward its
// middle in Sagittarius, seven degrees wide each way; smooth, without its dark lanes.
float milkyWay(float3 along)
{
    if (frame->starsOn <= 0)
        return 0;
    float3 way = float3(dot(along, frame->starsX), dot(along, frame->starsY), dot(along, frame->starsZ));
    float across = dot(way, GALAXY_POLE);
    float3 flat = way - across * GALAXY_POLE;
    float middle = dot(flat, GALAXY_MIDDLE) * rsqrt(max(dot(flat, flat), 1e-12));
    return exp(-abs(asin(clamp(across, -1, 1))) / 0.12) * (0.7 + 1.3 * pow(saturate(0.5 + 0.5 * middle), 4));
}

// The stars where the eye looks, as much as the sky is the air's (in a painted sky's stead): each a small blur as wide
// as the eye sees it, with all its light, through the air there (Kasten and Young's air mass, 1989).
Bands starsSeen(float3 along)
{
    float plain = airPlain();
    float high = dot(along, frame->airUp);
    if (frame->starsOn <= 0 || plain <= 0 || high < 0 || (frame->flags & FRAME_NIGHT_STARS) != 0)
        return Bands(0);
    float3 way = float3(dot(along, frame->starsX), dot(along, frame->starsY), dot(along, frame->starsZ));
    uint cell = frame->starCells[starCell(way)];
    uint* list = frame->starCells + 6 * STAR_CELLS * STAR_CELLS + (cell & 0xFFFF);
    float wide = frame->starsWide;
    float spread = 1 / (2 * wide * wide);
    Bands sum = Bands(0);
    for (uint i = 0; i < cell >> 16; i++)
    {
        Star star = frame->stars[list[i]];
        float3 apart = way - star.way;
        float far = dot(apart, apart) * spread;
        if (far < 12)
            sum = sum + star.light * exp(-far);
    }
    float degrees = asin(saturate(high)) * (180 / PI);
    float mass = 1 / (high + 0.50572 * pow(degrees + 6.07995, -1.6364));
    Bands through = Bands(exp(-frame->starsDepth.low * mass), exp(-frame->starsDepth.high * mass));
    return sum * through * (plain * frame->starsOn * spread / PI);
}

// The sun's disc where the eye looks at it, as much as the sky is the air's (whose table has no sun in it): the light
// that falls on a surface facing it, over the disc's solid angle.
Bands sunSeen(float3 along)
{
    // Do not feed the night light into the solar disc, RR or the glare kernel.
    if ((frame->flags & FRAME_MOON_LIGHT) != 0)
        return Bands(0);
    float plain = airPlain();
    float radius = frame->sunRadius;
    if (plain <= 0 || radius <= 0 || dot(along, frame->sunTowards) < cos(radius))
        return Bands(0);
    return frame->sun * (plain / (PI * radius * radius));
}

// The sun and lamps as they show in what mirrors by itself, where a ray comes by.
interface Glints
{
    // How bright, for each that is carried from there
    Bands shown(Lit lit, Skin skin, inout Random random);

    // Whether what the ray meets can be told apart in the picture
    static bool sharp();

    // Whether its wavelengths part where they go out of what bends them unlike each other (Parting): where the way is
    // seen, or is the reference. (Light that only gets to a surface and goes on is not: its colours come together again)
    static bool splits();

    // And in how many places to look how deep it is
    static uint places();
};

struct NoGlints : Glints
{
    Bands shown(Lit lit, Skin skin, inout Random random) { return Bands(0); }

    static bool sharp() { return false; }

    static bool splits() { return false; }

    static uint places() { return 0; }
};

struct AllGlints : Glints
{
    Bands shown(Lit lit, Skin skin, inout Random random)
    {
        float sun, lamps;
        Bands a = sunOn(lit, skin, random, sun);
        Bands b = lampsOn(lit, skin, false, random, lamps);
        return a * sun + b * lamps;
    }

    static bool sharp() { return true; }

    static bool splits() { return true; }

    static uint places() { return 256; }
};

// Where a way met the face of the water it is in, as a Lit gives it back. (Packed: a way keeps this all along, in water
// or not, and a whole Lit more took the passes that follow ways over 128 registers, so that a quarter fewer of them run
// at once)
struct Shore
{
    float3 place;
    uint flat, normal; // packed
    uint3 which;
    bool far;

    static Shore of(Lit at, float3 flat, float3 normal)
    {
        return { at.place, packDirection(flat), packDirection(normal), at.which, at.far };
    }

    Lit lit()
    {
        Lit lit = litAt(place, flat, normal, far ? LAYER_FAR : 0);
        lit.which = which;
        lit.depths = true;
        return lit;
    }
};

// A ray on its way through the scene, against the light's.
struct Way
{
    float3 from;
    float3 along;
    float spread;
    uint layers;
    uint own;      // LAYER_OWN, once the ray does not come straight from the eye
    Bands carried; // how much of what comes from further on gets back to its start
    Bands found;   // and what light already has been found
    bool glows;    // it comes straight from the eye, or a mirror: so it meets even what is looked for otherwise
    bool follows;  // it is kept where the first thing it met is, and was
    bool missedScreen;  // first unoccluded miss, for the mixed glossy/diffuse estimator
    bool met;
    Places places;
    // The water it begins in, if this is not 0: its material, 1 more, as Lit.medium of where it begins says. Ways from
    // what is kept for later, and from patches, are not told: they only learn they were under water where they go out
    uint within;

    // Along a way that light came from to a surface, against it.
    static Way on(Lit lit, float3 along)
    {
        Way way;
        way.from = lit.start();
        way.along = along;
        way.spread = 0.2;
        way.layers = lit.far ? LAYER_FAR : LAYER_WORLD | LAYER_OPENING;
        way.own = LAYER_OWN;
        way.carried = Bands(1);
        way.found = Bands(0);
        way.glows = false;
        way.follows = false;
        way.missedScreen = false;
        way.met = false;
        way.places = {};
        way.within = 0;
        return way;
    }

    [mutating]
    void meet(Hit hit)
    {
        if (follows && !met)
            places = hit.places();
        met = true;
    }

    // Whether it is mirrored by a surface that does so by itself, as all `metal` does that is so smooth. If so it goes on
    // from there, unless it `ends`. `sheen`: what metal makes of it.
    [mutating]
    bool mirrors<G : Glints>(Lit here, Gloss gloss, bool pane, bool metal, Bands sheen, G glints, inout Random random,
        out bool ends)
    {
        ends = false;
        if (gloss.reflects <= 0 || gloss.rough >= POLISHED)
            return false;
        Skin skin = Skin.of(here.normal, -along, gloss, 0, carried.brightness());
        // (a pane's far face gives back the same way as the near one)
        float once = givenBack(gloss, skin.upright);
        float part = pane ? givenBackByPane(gloss, skin.upright) : once;
        found = found + carried * sheen * glints.shown(here, skin, random) * (part / max(once, 1e-6));
        if (!metal && random.next() >= part)
            return false;
        float share;
        along = glanced(skin, here.flat, random.both(), share);
        carried = carried * sheen * (metal ? share : share / max(once, 1e-6));
        glows = true;
        from = here.start();
        spread = max(spread, skin.lean);
        own = LAYER_OWN;
        // However many mirror it, chance ends it, and the sooner the less is left
        float left = min(carried.most(), 0.98);
        ends = random.next() >= left;
        carried = carried * (1 / max(left, 1e-6));
        return true;
    }

    // Goes on to the next surface that light falls on, and gathers what shines on the way. False: there is none. `even`:
    // how much of what that surface gives back evenly gets back to the start, if nothing mirrors; and `clear`, of what it
    // does as from a mirror.
    [mutating]
    bool next<G : Glints>(G glints, inout Random random, out Lit lit, out Bands even, out Bands clear, out Gloss gloss)
    {
        Bands flamed = Bands(0);
        float onScreen = 0;
        bool on = follow(glints, random, lit, even, clear, gloss, flamed, onScreen);
        if (onScreen > 0)
            found = found + flamed * frame->flaming(onScreen);
        return on;
    }

    // The same; `flamed` is what came from flames, and `onScreen` how bright that is on the game's.
    [mutating]
    bool follow<G : Glints>(G glints, inout Random random, out Lit lit, out Bands even, out Bands clear,
        out Gloss gloss, inout Bands flamed, inout float onScreen)
    {
        lit = {};
        gloss = {};
        even = Bands(0);
        clear = Bands(0);
        float nearest = 0;
        // The water it is in, if `inWater` is not 0: its surface, and its material, 1 more. Where the ray gets stuck in it
        // is picked by what all wavelengths take on the whole, and each counts for as much more or less as it takes less
        // or more: so far along the ray that is (below 0 until it is picked), and so far it is counted yet. What its
        // depths give back of that comes from its surface, as if it lay there: `surfaced` once that is known
        Shore water = {};
        uint inWater = 0;
        bool surfaced = false;
        float stuck = -1;
        float since = 0;
        // (looking on in the world from the same place, the water is counted on from where it was)
        bool onward = false;
        // (straight from the eye, it begins in what the eye is in: its surface is where the eye found that, and lies in
        // the air)
        if (own == 0 && frame->state->eyeIn != 0)
        {
            inWater = frame->state->eyeIn;
            water.place = frame->state->eyeAt;
            water.flat = frame->state->eyeOut;
            water.normal = water.flat;
            surfaced = true;
            // (and as an eye sees from within it: by what would be as bright in air, which is less by the square of
            // how many times slower light is in it)
            float eta = mediumEta(frame->materials[inWater - 1]);
            carried = carried * (1 / (eta * eta));
        }
        // (from a place in water, in that; but of where its surface is it knows nothing until it meets that)
        else if (within != 0)
            inWater = within;
        // Which of its wavelengths part where they go out of what bends them, and how far they went apart in there
        bool parts = G.splits() && (frame->flags & FRAME_PARTS) != 0;
        Parting parting = Parting.all(along);
        Plane plane = {};
        Hit hit = {};
        uint faces = 0;
        while (true)
        {
            if (nearest == 0)
            {
                plane = {};
                if (!onward)
                {
                    since = 0;
                    stuck = -1;
                }
                onward = false;
            }
            StopsByChance passing = { random };
            uint met = layers | (layers == LAYER_FAR ? 0 : own);
            bool onScreenRay = (frame->flags & (follows ? FRAME_SCREEN_REFLECTIONS : FRAME_SCREEN_PATHS)) != 0;
            if (onScreenRay)
            {
                hit = screenHit(from, along, nearest, 1e7, follows ? 11 : 7);
                if (G.sharp() && follows && frame->probeCount != 0)
                {
                    Bands fill;
                    float gap = filledGap(hit, from, along, spread, fill);
                    if (gap > 0)
                    {
                        found = found + carried * fill * gap;
                        if (!hit.any)
                            return false;
                        carried = carried * (1 - gap);
                    }
                }
                // A missing exit from glass must not leave the ray inside
                // an absorbing medium. Resolve only the missing segment.
                if (!hit.any && G.sharp() && (inWater != 0 || faces != 0 ||
                    (follows && (frame->flags & FRAME_FILL) != 0 && along.z <= 0)))
                    onScreenRay = false;
            }
            if (!onScreenRay)
            {
                if (G.sharp())
                    foremost(from, along, nearest, met, spread, passing, plane, hit);
                else
                    hit = trace(from, along, nearest, met, spread, passing);
            }
            random = passing.random;
            Material m = {};
            if (hit.any)
                m = frame->materials[hit.surface.material];
            Surface s = hit.surface;
            Lit here;
            here.place = reached(from, along, hit.distance);
            here.flat = s.flat;
            here.normal = s.normal;
            here.far = layers == LAYER_FAR;
            here.dent = Dent.none();
            here.which = uint3(hit.instance, hit.part, hit.triangle);
            here.medium = inWater;
            here.depths = false;
            bool face = hit.any && (m.flags & MATERIAL_MEDIUM) != 0;
            bool leaves = face && leavesMedium(m.flags, m.tintByAlpha, hit.triangle, s.flat, along);
            // (a ray that began under water where that was not said, and not straight from the eye, only knows it did
            // where it goes out; and one that was told so learns there where its surface is)
            if (leaves && (inWater == 0 || !surfaced))
            {
                water = Shore.of(here, -s.flat, -s.normal);
                inWater = hit.surface.material + 1;
                surfaced = true;
            }
            // (where nothing held is met, that says nothing of how far the water goes: the world is looked for from the
            // same place)
            if (inWater != 0 && (hit.any || layers != LAYER_HELD))
            {
                Material* w = frame->materials + (inWater - 1);
                Bands takes = mediumTakes(*w);
                if (surfaced)
                {
                    float mean = takes.brightness();
                    if (stuck < 0)
                        stuck = since - log(max(1 - random.next(), 1e-7)) / mean;
                    bool stops = !hit.any || hit.distance > stuck;
                    float upto = stops ? stuck : max(hit.distance, since);
                    carried = carried * keptOver(takes, upto - since) * exp(mean * (upto - since));
                    since = upto;
                    if (stops)
                    {
                        lit = water.lit();
                        even = carried * takes * (1 / mean) * mediumGivesBack(*w);
                        return true;
                    }
                }
                // (not knowing where its surface is, it only takes: what the depths would give back is left out)
                else if (hit.any)
                {
                    carried = carried * keptOver(takes, max(hit.distance - since, 0));
                    since = max(hit.distance, since);
                }
            }
            if (!hit.any || (m.flags & MATERIAL_OPENING) != 0)
            {
                if (onScreenRay)
                {
                    missedScreen = !hit.any && nearest == 0 && faces == 0 && inWater == 0;
                    if (along.z > 0)
                        found = found + carried * skyBands(along);
                    return false;
                }
                bool through = hit.any || (frame->flags & FRAME_CLOSED) == 0;
                if (layers == LAYER_HELD)
                {
                    layers = LAYER_WORLD | LAYER_OPENING;
                    onward = true;
                }
                else if (layers != LAYER_FAR && through)
                    layers = LAYER_FAR;
                else
                {
                    if (layers == LAYER_FAR)
                        found = found + carried * skyBands(along);
                    return false;
                }
                nearest = 0;
                continue;
            }
            nearest = hit.distance * 1.000001 + 1e-4;
            if (face)
            {
                // (into the water it is in: another face of it in the same place)
                float incidentIndex = 1;
                if (!leaves && inWater != 0)
                {
                    if ((m.flags & MATERIAL_SOLID) == 0 ||
                        (frame->materials[inWater - 1].flags & MATERIAL_SOLID) != 0)
                        continue;
                    // The segment in the liquid ended at this vessel wall.
                    incidentIndex = mediumEta(frame->materials[inWater - 1]);
                    inWater = 0;
                    surfaced = false;
                    stuck = -1;
                }
                // Its waves: the way given back and the way bent through it go as they lean it
                float eta = (parts ? parting.index(m) : mediumEta(m)) / incidentIndex;
                float3 smooth = s.normal;
                hit.bend(m, along, footprint(s, along, hit.distance, spread));
                s.normal = faceNormal(along, hit.surface.normal, smooth, s.flat, leaves ? 1 / eta : eta);
                here.normal = s.normal;
                bool ends = false;
                Lit surface = here;
                surface.depths = true;
                if (!leaves && mirrors(surface, faceOfMedium(m, s), false, false, Bands(1), glints, random, ends))
                {
                    meet(hit);
                    if (ends)
                        return false;
                    nearest = 0;
                    continue;
                }
                float3 at = from + along * hit.distance;
                if (!leaves)
                {
                    water = Shore.of(here, here.flat, here.normal);
                    inWater = hit.surface.material + 1;
                    surfaced = true;
                }
                // Into it the way bends towards the normal; out of it away from that, and beyond a cone round the normal
                // nothing gets out: from within, by chance the face gives the ray back, as much of the time as it does
                float on;
                float upright = max(dot(s.normal, -along), 0.002);
                float3 was = along;
                bool back = leaves && random.next() < dielectric(upright, 1 / eta, on);
                if (!back)
                {
                    bent(was, s.normal, leaves ? 1 / eta : eta, along);
                    // (its colours part where they go out unlike each other; then the group that goes on may not get
                    // out there)
                    if (parts && leaves)
                        back = parting.leave(m, was, s.normal, eta, partsWide(spread), -1, random, along, carried)
                            == 2;
                    else if (parts)
                        parting.into(s.normal);
                }
                if (back)
                {
                    from = outOf(here.place, s.flat);
                    along = reflect(was, s.normal);
                    if (parts)
                        parting.mirror(s.normal);
                }
                else
                {
                    from = outOf(at, -s.flat);
                    // Light that crosses the face is squeezed into a narrower cone on its slower side, and opens out
                    // on the other: so many times brighter or less, by the square of how many times slower it is
                    carried = carried * (leaves ? eta * eta : 1 / (eta * eta));
                    if (leaves)
                        inWater = 0;
                }
                // (caught: the water it is in takes the rest, and gives back of it what its depths do, as from its
                // surface; however far it would go first, all of it is taken in the end. Glass gives nothing back)
                if (++faces >= MOST_FACES_AFTER)
                {
                    if (inWater == 0 || !surfaced)
                        return false;
                    lit = water.lit();
                    even = carried * mediumGivesBack(frame->materials[inWater - 1]);
                    return true;
                }
                nearest = 0;
                continue;
            }
            float wide = footprint(s, along, hit.distance, spread);
            if (G.sharp())
            {
                hit.sink(m, from, along, spread, wide, met, G.places(), here.dent);
                s = hit.surface;
                here.place = reached(from, along, hit.distance) + here.flat * here.dent.under;
            }
            Shown shown = shownAt(m, s, wide);
            if ((m.flags & MATERIAL_MIRROR) != 0)
            {
                meet(hit);
                from = outOf(here.place, s.flat);
                along = reflect(along, s.flat);
                glows = true;
                nearest = 0;
                own = LAYER_OWN;
                carried = carried * SILVER;
                float left = carried.most();
                if (random.next() * max(left, 1) >= left)
                    return false;
                carried = carried * (1 / min(left, 1));
                continue;
            }
            const uint BESIDES = MATERIAL_ADD | MATERIAL_MIRROR;
            bool lies = own != 0 && (m.flags & (MATERIAL_ALPHA | MATERIAL_MULTIPLY)) != 0 && (m.flags & BESIDES) == 0
                && laid(along, hit.distance, s.flat);
            if ((m.flags & MATERIAL_MULTIPLY) != 0)
            {
                float3 lets = darkens(m, shown);
                if (G.sharp())
                    lets *= plane.darkened(from, along, met, spread, hit);
                if (!lies)
                    carried = carried * surfaceBands(lets);
                continue;
            }
            if (lies)
                continue;
            // (seen through something, or over another surface, all its bumps are one)
            if (G.sharp())
            {
                hit.bend(m, along, wide);
                here.normal = hit.surface.normal;
            }
            float upright = max(dot(here.normal, -along), 0.002);
            Gloss polish = glossAt(m, s, wide);
            shown.color = lifted(m, shown.color, polish.lifts);
            float alpha = (m.flags & MATERIAL_ALPHA) != 0 ? saturate(shown.alpha) : 1;
            float share = (m.flags & MATERIAL_PREMULTIPLIED) != 0 ? 1 : alpha;
            if (any(shown.glow > 0) && (glows || (m.flags & MATERIAL_FOUND) == 0))
            {
                float through = letsOut(polish, (m.flags & MATERIAL_ALPHA) != 0, upright);
                // (in water it is as many times brighter as light from air is in there: what gives light keeps how
                // bright it is for an eye, as a lamp behind glass does or what glows with heat. Not so a bare chip
                // that gives out as much into water as into air: must be made universal, where a game shows one)
                if (inWater != 0)
                {
                    float eta = mediumEta(frame->materials[inWater - 1]);
                    through *= eta * eta;
                }
                Bands glow = carried * lightBands(shown.glow) * (share * through);
                if (flames(m))
                {
                    flamed = flamed + glow;
                    onScreen += max(shown.glow.x, max(shown.glow.y, shown.glow.z)) * share * through / frame->flame;
                }
                else
                    found = found + glow;
            }
            // Some of it may be metal, and the rest not: by chance it is the one or the other
            Bands sheen = Bands(1);
            bool metal = polish.metal > 0 && random.next() < polish.metal;
            if (metal)
            {
                polish.metal = 1;
                sheen = asMetal(polish, shown.color, upright);
                shown.color = 0;
            }
            bool ends;
            if (mirrors(here, polish, (m.flags & MATERIAL_ALPHA) != 0, metal, sheen, glints, random, ends))
            {
                meet(hit);
                if (ends)
                    return false;
                nearest = 0;
                continue;
            }
            if ((m.flags & MATERIAL_ADD) != 0)
                continue;
            // (some it would not have met if it did not stop there)
            if (alpha < 1 && !StopsByChance.only(frame->materials + s.material, s.flat) && random.next() >= alpha)
            {
                // (through a pane, but for what its glass takes; and through clear matter, for what it does)
                if ((m.flags & MATERIAL_ALPHA) != 0 && polish.reflects > 0)
                {
                    Bands kept;
                    givenBackByPane(polish, upright, kept);
                    carried = carried * kept;
                }
                // (clear matter has no maps that lift its colours, nor metal: they are still what gets through. Where
                // its bumps lean its near face, the way goes on as through a thin wedge, as Sight.look has it)
                float3 was = along;
                if ((m.flags & MATERIAL_CLEAR) != 0)
                {
                    carried = carried * surfaceBands(saturate(shown.color));
                    float eta = indexOf(polish.reflects);
                    float3 near = G.sharp() ? nearFace(m, here.normal, was, eta, random.both()) : here.normal;
                    if (wedged(was, near, s.normal, eta, along))
                    {
                        from = outOf(here.place, dot(s.flat, was) < 0 ? -s.flat : s.flat);
                        nearest = 0;
                    }
                }
                continue;
            }
            meet(hit);
            lit = here;
            if (polish.rough >= POLISHED)
                gloss = polish;
            even = carried * surfaceBands(shown.color * (share / max(alpha, 1e-3)));
            clear = carried * sheen;
            return true;
        }
    }
};

// What a mirror gives back.
static const float SILVER = 0.96;
