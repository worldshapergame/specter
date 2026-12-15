// The scene as the kernels see it. The records match specter-render's geometry.rs and renderer.rs.

struct Vertex
{
    float3 position;
    uint normal;
    float2 uv;
    float second;
    uint spare;
};

struct Part
{
    uint firstIndex;
    uint material;
};

static const uint OWN_MATERIAL = 0xffffffff;

struct Instance
{
    Vertex* vertices;
    uint* indices;
    Part* parts;
    Vertex* verticesBefore;
    uint material; // OWN_MATERIAL: as the parts say
    uint spare;
    float3x4 before;
};

static const uint MATERIAL_OPENING = 1;
static const uint MATERIAL_CUTOUT = 2;
static const uint MATERIAL_ALPHA = 4;
static const uint MATERIAL_ADD = 8;
static const uint MATERIAL_TWO_SIDED = 16;
static const uint MATERIAL_UNLIT = 32;

struct Material
{
    float3 tint;
    float alpha;
    int base;
    int base2;
    uint flags;
    float cutout;
};

struct Frame
{
    float3 position;
    float unitsPerMeter;
    float3 forward;
    uint width;
    float3 right; // (as long as the tangent of half the picture's width)
    uint height;
    float3 up;
    uint view;
    Instance* instances;
    Material* materials;
};

static const uint LAYER_WORLD = 1;
static const uint LAYER_FAR = 2;

[[vk::binding(0, 0)]] RaytracingAccelerationStructure scene;
[[vk::binding(1, 0)]] [[vk::image_format("rgba8")]] RWTexture2D<float4> picture;
[[vk::binding(2, 0)]] SamplerState smooth;
[[vk::binding(0, 1)]] Texture2D textures[];

[[vk::push_constant]] ConstantBuffer<Frame*> frame;

float3 unpackDirection(uint packed)
{
    int2 both = int2(int(packed << 16) >> 16, int(packed) >> 16);
    float2 p = max(float2(both) / 32767.0, -1.0);
    float3 n = float3(p, 1.0 - abs(p.x) - abs(p.y));
    if (n.z < 0)
        n.xy = (1.0 - abs(n.yx)) * select(n.xy >= 0, 1.0, -1.0);
    return normalize(n);
}

// A place on a triangle, read from the instance it belongs to.
struct Surface
{
    float3 flat;   // the triangle's own normal, in the world, on the side it is seen from outside
    float3 normal; // the one between its corners
    float2 uv;
    float second;
    uint material;
    float texelSpread; // texture widths crossed by one unit of length along the surface
};

Surface surfaceAt(uint instance, uint part, uint triangle, float2 corner, float3x4 toWorld)
{
    Instance m = frame->instances[instance];
    Part p = m.parts[part];
    uint first = p.firstIndex + triangle * 3;
    Vertex a = m.vertices[m.indices[first]];
    Vertex b = m.vertices[m.indices[first + 1]];
    Vertex c = m.vertices[m.indices[first + 2]];
    float3 w = float3(1 - corner.x - corner.y, corner);
    float3 ab = mul((float3x3)toWorld, b.position - a.position);
    float3 ac = mul((float3x3)toWorld, c.position - a.position);
    float3 across = cross(ab, ac);
    float area = length(across);

    Surface s;
    s.flat = across / max(area, 1e-20);
    float3 n = unpackDirection(a.normal) * w.x + unpackDirection(b.normal) * w.y + unpackDirection(c.normal) * w.z;
    // (instances are turned, moved and scaled evenly, so a normal goes the way a length does)
    s.normal = normalize(mul((float3x3)toWorld, n));
    s.uv = a.uv * w.x + b.uv * w.y + c.uv * w.z;
    s.second = a.second * w.x + b.second * w.y + c.second * w.z;
    s.material = m.material == OWN_MATERIAL ? p.material : m.material;
    float2 u = b.uv - a.uv, v = c.uv - a.uv;
    s.texelSpread = sqrt(abs(u.x * v.y - u.y * v.x) / max(area, 1e-20));
    return s;
}

// A material's texture where a ray as wide as `footprint` (in texture widths) meets it: colour without light, and alpha.
float4 colorAt(Material m, float2 uv, float second, float footprint)
{
    float4 color = 1;
    if (m.base >= 0)
    {
        Texture2D t = textures[NonUniformResourceIndex(m.base)];
        uint width, height;
        t.GetDimensions(width, height);
        color = t.SampleLevel(smooth, uv, log2(max(footprint * sqrt(float(width) * height), 1e-6)));
    }
    if (m.base2 >= 0 && second > 0)
    {
        Texture2D t = textures[NonUniformResourceIndex(m.base2)];
        uint width, height;
        t.GetDimensions(width, height);
        float4 other = t.SampleLevel(smooth, uv, log2(max(footprint * sqrt(float(width) * height), 1e-6)));
        color = lerp(color, other, second);
    }
    return color * float4(m.tint, m.alpha);
}
