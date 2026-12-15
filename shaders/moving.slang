// The game's draws of this frame, as its own vertex shaders placed them. The records match specter-render's moving.rs.
import scene;

// What DXVK keeps of a vertex.
struct Captured
{
    float4 place; // in the picture, before the division by w
    float2 uv;
    uint color; // blue lowest
    uint second;
};

// Beside the D3DDECLTYPEs: Source's way to put a normal into two bytes
static const uint NORMAL_FOLDED = 100;

static const uint SHAPE_LIST = 0;
static const uint SHAPE_STRIP = 1;
static const uint SHAPE_FAN = 2;

static const uint MOVED_FLIPPED = 1; // its triangles run the other way round than the scene's
static const uint MOVED_PAINTED = 2; // its vertices' colours count
static const uint MOVED_LINEAR = 4;  // and are light, not on the screen's curve
static const uint MOVED_TWO_SIDED = 8; // its triangles are written twice, once each way round

struct Moved
{
    // The camera it was drawn with; the axes are as long as half the picture's tangents
    float3 eye;
    uint vertices;
    float3 forward;
    uint triangles;
    float3 right;
    uint indexSize; // 0: the vertices are drawn in order
    float3 up;
    uint shape;
    Captured* captured;
    uint64_t indices;
    uint64_t positions; // the game's own numbers, before its vertex shader
    uint64_t normals;
    uint positionStride;
    uint normalStride;
    uint normalType; // D3DDECLTYPE
    uint lowest;     // the index of the first captured vertex
    Vertex* to;      // of all draws
    uint* toIndices; // of this draw
    uint firstVertex;
    float nearer; // moved this far out of what it lies on
    uint flags;
    uint spare;
};

[[vk::push_constant]] ConstantBuffer<Moved*> moved;

// Where a captured vertex is in the world.
float3 placeOf(uint vertex)
{
    float4 at = moved->captured[vertex].place;
    return moved->eye + at.x * moved->right + at.y * moved->up + at.w * moved->forward;
}

uint toCurve(uint c)
{
    float x = c / 255.0;
    return uint(saturate(x <= 0.0031308 ? x * 12.92 : 1.055 * pow(x, 1 / 2.4) - 0.055) * 255 + 0.5);
}

uint load(uint64_t address)
{
    return *(uint*)address;
}

float3 loadPlace(uint64_t address)
{
    return float3(asfloat(load(address)), asfloat(load(address + 4)), asfloat(load(address + 8)));
}

uint packDirection(float3 n)
{
    n /= max(abs(n.x) + abs(n.y) + abs(n.z), 1e-20);
    if (n.z < 0)
        n.xy = (1 - abs(n.yx)) * select(n.xy >= 0, 1.0, -1.0);
    int2 both = int2(round(clamp(n.xy, -1.0, 1.0) * 32767));
    return uint(both.x & 0xffff) | uint(both.y) << 16;
}
