// The game's draws of this frame, as its own vertex shaders placed them. The records match specter-render's moving.rs.
import scene;

// What DXVK keeps of a vertex.
struct Captured
{
    float4 place; // in the picture, before the division by w
    float2 uv;
    uint color; // blue lowest
    uint alpha; // in its highest byte, or how much of the second texture shows, in any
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
static const uint MOVED_PAINTED_ALPHA = 16; // its vertices' alpha counts
static const uint MOVED_SECOND = 32; // how much of its second texture shows is in there
static const uint MOVED_DYED = 64; // its vertices' colours say how much of each of three dyes it has
static const uint MOVED_SECOND_AT = 8; // and these bits of the flags say from which bit on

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
    float nearer; // moved out of what it lies on by this share of how far it is from the eye
    uint flags;
    float backing; // thickness for explicit crystal on an open sheet, otherwise zero
    uint* size; // how large it is: as in Instance
    // Of one that is dyed, as shares of its tint: its colour where its vertices' red, green and blue are nothing, then
    // where each of them is full
    float dye[12];
};

[[vk::push_constant]] ConstantBuffer<Moved*> moved;

// Where a captured vertex is in the world.
float3 placeOf(uint vertex)
{
    float4 at = moved->captured[vertex].place;
    return moved->eye + at.x * moved->right + at.y * moved->up + at.w * moved->forward;
}

uint curveOf(float x)
{
    return uint(saturate(x <= 0.0031308 ? x * 12.92 : 1.055 * pow(x, 1 / 2.4) - 0.055) * 255 + 0.5);
}

uint toCurve(uint c)
{
    return curveOf(c / 255.0);
}

float3 dyeOf(uint which)
{
    return float3(moved->dye[3 * which], moved->dye[3 * which + 1], moved->dye[3 * which + 2]);
}

uint load(uint64_t address)
{
    return *(uint*)address;
}

float3 loadPlace(uint64_t address)
{
    return float3(asfloat(load(address)), asfloat(load(address + 4)), asfloat(load(address + 8)));
}
