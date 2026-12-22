// Writes the triangles of a captured draw out plainly, and turns the game's normals the way its vertex shader turned the
// triangles they belong to. What lies on something else is moved out of it a little.
import scene;
import moving;

uint corner(uint number)
{
    if (moved->indexSize == 0)
        return number;
    uint64_t at = moved->indices + uint64_t(number) * moved->indexSize;
    uint value = load(at & ~uint64_t(3));
    if (moved->indexSize == 2)
        value = value >> (uint(at & 2) * 8) & 0xffff;
    return value - moved->lowest;
}

// The game's own normal of a vertex, or nothing.
float3 normalOf(uint vertex)
{
    if (moved->normals == 0)
        return 0;
    uint64_t at = moved->normals + uint64_t(vertex) * moved->normalStride;
    uint4 bytes = load(at) >> uint4(0, 8, 16, 24) & 0xff;
    switch (moved->normalType)
    {
    case 2: // three numbers
    case 3:
        return loadPlace(at);
    case 4: // a colour, blue lowest
        return float3(bytes.zyx) / 127.5 - 1;
    case 8:
        return float3(bytes.xyz) / 127.5 - 1;
    case 10: // four signed 16-bit numbers
    {
        uint xy = load(at), z = load(at + 4);
        return float3(int3(int(xy << 16) >> 16, int(xy) >> 16, int(z << 16) >> 16)) / 32767.0;
    }
    case NORMAL_FOLDED:
    {
        // Each byte holds a size, its sign, and the sign of something else: the first of z, the second of the binormal
        int2 both = int2(bytes.xy) - 128;
        int2 far = select(both < 0, -both - 1, both) - 64;
        float2 n = float2(select(far < 0, -far - 1, far)) / 63.0;
        float z = 1 - n.x - n.y;
        return float3(select(far < 0, -n, n), both.x < 0 ? -z : z);
    }
    default:
        return 0;
    }
}

void settle(uint vertex, float3 normal, bool outwards)
{
    uint at = moved->firstVertex + vertex;
    moved->to[at].normal = packDirection(normal);
    if (moved->backing > 0)
    {
        Vertex back = moved->to[at];
        back.position = placeOf(vertex) - normal * moved->backing;
        back.normal = packDirection(-normal);
        moved->to[at + moved->vertices] = back;
    }
    if (outwards)
    {
        float3 place = placeOf(vertex);
        moved->to[at].position = place + normal * (moved->nearer * length(place - moved->eye));
    }
}

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint triangle = id.x;
    if (triangle >= moved->triangles)
        return;
    uint3 at;
    if (moved->shape == SHAPE_LIST)
        at = triangle * 3 + uint3(0, 1, 2);
    else if (moved->shape == SHAPE_STRIP)
        at = triangle + ((triangle & 1) != 0 ? uint3(1, 0, 2) : uint3(0, 1, 2));
    else
        at = uint3(0, triangle + 1, triangle + 2);
    uint3 v = uint3(corner(at.x), corner(at.y), corner(at.z));
    if ((moved->flags & MOVED_FLIPPED) != 0)
        v = v.xzy;
    // (an index outside what was captured would be the game's own mistake: a triangle of no size)
    if (any(v >= moved->vertices))
        v = 0;
    uint first = moved->firstVertex;
    // (each triangle's turned copy right after it, as in the still scene: so a kernel tells the copy by its odd number,
    // rays.slang's turnedCopy)
    bool twice = (moved->flags & MOVED_TWO_SIDED) != 0;
    uint put = twice ? triangle * 2 : triangle;
    for (uint i = 0; i < 3; i++)
        moved->toIndices[put * 3 + i] = first + v[i];
    if (twice)
        for (uint i = 0; i < 3; i++)
            moved->toIndices[(put + 1) * 3 + i] = first + v[(3 - i) % 3];

    if (moved->backing > 0)
    {
        // The second interface faces the other way. Keep even/odd pairs intact.
        uint back = (2 * moved->triangles + put) * 3;
        for (uint j = 0; j < 3; j++)
        {
            moved->toIndices[back + j] = first + moved->vertices + v[(3-j)%3];
            moved->toIndices[back + 3 + j] = first + moved->vertices + v[j];
        }
    }

    bool outwards = moved->nearer > 0 && (moved->flags & MOVED_TWO_SIDED) == 0;
    // (not from where a neighbour may have moved them to)
    float3 a = placeOf(v.x), ab = placeOf(v.y) - a, ac = placeOf(v.z) - a;
    float3 across = cross(ab, ac);
    float area = length(across);
    if (!(area > 0))
        return;
    // Sixteenths of half of it, and no more than a number holds for all
    InterlockedAdd(*moved->size, uint(min(area * 4, 4e9 / moved->triangles)) + 1);
    float3 flat = across / area;
    if (moved->positions == 0)
    {
        for (uint i = 0; i < 3; i++)
            settle(v[i], flat, outwards);
        return;
    }
    // A direction stays the same mix of the triangle's two edges and what stands on it
    float3 p = loadPlace(moved->positions + uint64_t(v.x) * moved->positionStride);
    float3 u = loadPlace(moved->positions + uint64_t(v.y) * moved->positionStride) - p;
    float3 w = loadPlace(moved->positions + uint64_t(v.z) * moved->positionStride) - p;
    float3 up = cross(u, w);
    float size = dot(up, up);
    float grown = size > 0 ? sqrt(area / sqrt(size)) : 0;
    for (uint i = 0; i < 3; i++)
    {
        float3 n = normalOf(v[i]);
        float3 turned = flat;
        if (size > 0 && grown > 0 && dot(n, n) > 0.1)
        {
            float3 mix = float3(dot(cross(n, w), up), dot(cross(u, n), up), dot(n, up) * sqrt(1 / size)) / float3(size, size, 1);
            turned = (mix.x * ab + mix.y * ac) / grown + mix.z * flat;
            // A normal on the far side of its own triangle is none
            turned = dot(turned, turned) > 1e-6 && dot(turned, flat) > -0.2 * length(turned) ? normalize(turned) : flat;
        }
        settle(v[i], turned, outwards);
    }
}
