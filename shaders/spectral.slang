// Light by wavelength: at eight of them, each as a share of what daylight has there. White is eight ones. The numbers
// match specter-core's spectral.rs.

struct Bands
{
    float4 low;
    float4 high;

    __init() { low = 0; high = 0; }
    __init(float all) { low = all; high = all; }
    __init(float4 a, float4 b) { low = a; high = b; }

    float most()
    {
        float4 m = max(low, high);
        return max(max(m.x, m.y), max(m.z, m.w));
    }

    // What of it is more than none.
    Bands there() { return Bands(max(low, 0), max(high, 0)); }

    // As red, green and blue without a curve. The most intense colours lie outside of what those can show: below 0.
    float3 color()
    {
        return float3(dot(low, RED_LOW) + dot(high, RED_HIGH), dot(low, GREEN_LOW) + dot(high, GREEN_HIGH),
            dot(low, BLUE_LOW) + dot(high, BLUE_HIGH));
    }

    // How bright an eye finds it; white is 1.
    float brightness()
    {
        return max(dot(low, 0.2126 * RED_LOW + 0.7152 * GREEN_LOW + 0.0722 * BLUE_LOW)
                + dot(high, 0.2126 * RED_HIGH + 0.7152 * GREEN_HIGH + 0.0722 * BLUE_HIGH), 0);
    }
};

static const float4 RED_LOW = float4(0.01863, 0.04345, -0.00924, -0.29259);
static const float4 RED_HIGH = float4(-0.14964, 0.60742, 0.62056, 0.16141);
static const float4 GREEN_LOW = float4(-0.01591, -0.04339, -0.01728, 0.26792);
static const float4 GREEN_HIGH = float4(0.66945, 0.19120, -0.03549, -0.01650);
static const float4 BLUE_LOW = float4(0.11377, 0.34914, 0.55272, 0.11049);
static const float4 BLUE_HIGH = float4(-0.08432, -0.03156, -0.00955, -0.00069);

Bands operator+(Bands a, Bands b) { return Bands(a.low + b.low, a.high + b.high); }
Bands operator*(Bands a, Bands b) { return Bands(a.low * b.low, a.high * b.high); }
Bands operator*(Bands a, float b) { return Bands(a.low * b, a.high * b); }

// What a surface of each colour gives back of each wavelength. A step is even on the square root of the light.
[[vk::binding(11, 0)]] Texture3D<float4> surfacesLow;
[[vk::binding(12, 0)]] Texture3D<float4> surfacesHigh;
[[vk::binding(13, 0)]] SamplerState within;

static const float STEPS = 32;

Bands surfaceBands(float3 color)
{
    float3 at = sqrt(saturate(color)) * ((STEPS - 1) / STEPS) + 0.5 / STEPS;
    return Bands(surfacesLow.SampleLevel(within, at, 0), surfacesHigh.SampleLevel(within, at, 0));
}

// The light of something that shines in this colour, however brightly.
Bands lightBands(float3 color)
{
    float strength = 2 * max(color.r, max(color.g, color.b));
    if (strength <= 0)
        return Bands(0);
    return surfaceBands(color / strength) * strength;
}

// Eight numbers in 64 bits: seven bits each, and a power of two for all. `random`, from 0 to 1, decides which way each is
// rounded, so that it is right on average.
uint2 pack(Bands bands, float random)
{
    float most = bands.most();
    if (!(most > 1e-18))
        return 0;
    int power = int(ceil(log2(most)));
    float scale = exp2(7.0 - power);
    uint4 low = uint4(clamp(bands.low * scale * (127.0 / 128) + random, 0, 127));
    uint4 high = uint4(clamp(bands.high * scale * (127.0 / 128) + random, 0, 127));
    uint bits = uint(clamp(power + 64, 1, 127));
    return uint2(low.x | low.y << 7 | low.z << 14 | low.w << 21 | (bits & 15) << 28,
        high.x | high.y << 7 | high.z << 14 | high.w << 21 | bits >> 4 << 28);
}

Bands unpackBands(uint2 packed)
{
    int power = int(packed.x >> 28 | packed.y >> 28 << 4) - 64;
    float scale = exp2(float(power)) / 127;
    return Bands(float4(packed.x >> uint4(0, 7, 14, 21) & 127) * scale,
        float4(packed.y >> uint4(0, 7, 14, 21) & 127) * scale);
}
