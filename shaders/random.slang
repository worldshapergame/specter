// Numbers that look like chance: O'Neill's PCG, seeded by the pixel and the frame.

struct Random
{
    uint state;

    __init() { state = 0; }

    __init(uint2 pixel, uint number, uint kind)
    {
        state = mix(pixel.x + mix(pixel.y + mix(number + mix(kind))));
    }

    static uint step(uint v)
    {
        return v * 747796405u + 2891336453u;
    }

    static uint stir(uint v)
    {
        uint word = (v >> ((v >> 28) + 4) ^ v) * 277803737u;
        return word >> 22 ^ word;
    }

    static uint mix(uint v)
    {
        return stir(step(v));
    }

    // From 0 up to but not 1.
    [mutating]
    float next()
    {
        // (what comes out never goes back in: so every state comes by before one comes again, and no path goes in circles)
        state = step(state);
        return float(stir(state) >> 8) * 0x1p-24;
    }

    [mutating]
    float2 both()
    {
        float first = next();
        return float2(first, next());
    }
};

static const float PI = 3.14159265;

// Evenly on a disc as wide as 2.
float2 onDisc(float2 random)
{
    float angle = 2 * PI * random.x;
    return sqrt(random.y) * float2(cos(angle), sin(angle));
}

float3 onBall(float2 random)
{
    float z = 1 - 2 * random.x;
    float angle = 2 * PI * random.y;
    return float3(sqrt(max(1 - z * z, 0)) * float2(cos(angle), sin(angle)), z);
}

// Two axes that stand upright on a direction and each other (Duff and others, 2017).
float3x3 around(float3 n)
{
    float side = n.z >= 0 ? 1 : -1;
    float a = -1 / (side + n.z), b = n.x * n.y * a;
    return float3x3(1 + side * n.x * n.x * a, side * b, -side * n.x, b, side + n.y * n.y * a, -n.y, n.x, n.y, n.z);
}

// Directions from a surface as light leaves a matt one: the more the more upright.
float3 leaving(float3 normal, float2 random)
{
    float2 at = onDisc(random);
    return normalize(mul(float3(at, sqrt(max(1 - dot(at, at), 0))), around(normal)));
}
