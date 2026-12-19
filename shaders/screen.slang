// What a screen shows of a colour, and the codes that make it give that light: crates/specter-render/src/screen.rs says
// how and why, makes the tables, and does all this the same way on the CPU for its tests.
import random;
import scene;

// For each lightness (down, J from 0 to 100) and hue (across, h from -π to π): the most colourful the screen shows, and
// the most colourful any light is (the spectral locus), both as CAM16's M.
[[vk::binding(17, 0)]] Texture2D<float2> screenEdge;
// A row of the light each code gives (red, green, blue, as a share of white); then a row of all else, read below.
[[vk::binding(18, 0)]] Texture2D<float4> screenNumbers;

static const int EDGE_J = 129;
static const int EDGE_H = 361;
static const int CODES = 256;

float4 screenNumber(int at)
{
    return screenNumbers.Load(int3(at % CODES, at / CODES, 0));
}

float3x3 screenMatrix(int at)
{
    return float3x3(screenNumber(at).xyz, screenNumber(at + 1).xyz, screenNumber(at + 2).xyz);
}

// A cone signal after the eye's compression, and back (CAM16 without its +0.1, which cancels but in t).
float3 response(float3 x, float level)
{
    float3 f = pow(level * abs(x) / 100, 0.42);
    return sign(x) * 400 * f / (f + 27.13);
}

float3 unresponse(float3 y, float level)
{
    y = clamp(y, -399.999, 399.999);
    return sign(y) * 100 / level * pow(27.13 * abs(y) / (400 - abs(y)), 1 / 0.42);
}

float2 screenEdgeAt(float lightness, float hue)
{
    float2 at = float2((hue + PI) / (2 * PI) * (EDGE_H - 1), lightness / 100 * (EDGE_J - 1));
    at = clamp(at, 0, float2(EDGE_H - 1, EDGE_J - 1));
    int2 low = min(int2(at), int2(EDGE_H - 2, EDGE_J - 2));
    float2 part = at - float2(low);
    float2 near = lerp(screenEdge.Load(int3(low, 0)), screenEdge.Load(int3(low + int2(1, 0), 0)), part.x);
    float2 far = lerp(screenEdge.Load(int3(low + int2(0, 1), 0)), screenEdge.Load(int3(low + int2(1, 1), 0)), part.x);
    return lerp(near, far, part.y);
}

// A colour (linear sRGB, white 1, as the eye used to the screen sees it) as the screen is to show it, in the screen's own
// linear red, green and blue. One more colourful than the screen shows keeps how light it looks and its hue, and loses
// only colourfulness, smoothly from the knee on; one within the knee stays exactly as it is.
float3 shown(float3 c)
{
    float4 cam = screenNumber(CODES + 9);   // F_L, N_bb, A_w, c z
    float4 more = screenNumber(CODES + 10); // 50000/13 N_c N_cb, (1.64 - 0.29^n)^0.73, F_L^0.25, the knee
    float3 r = response(mul(screenMatrix(CODES), c), cam.x);
    float lightness = 100 * pow(max((2 * r.x + r.y + r.z / 20) * cam.y / cam.z, 0), cam.w);
    if (!(lightness > 0))
        return 0;
    lightness = min(lightness, 100);
    float a = r.x - 12 * r.y / 11 + r.z / 11;
    float b = (r.x + r.y - 2 * r.z) / 9;
    float hue = atan2(b, a);
    float eccentric = 0.25 * (cos(hue + 2) + 3.8);
    float t = more.x * eccentric * sqrt(a * a + b * b) / (r.x + r.y + 1.05 * r.z + 0.305);
    float colourful = pow(max(t, 0), 0.9) * sqrt(lightness / 100) * more.y * more.z;
    float2 edge = screenEdgeAt(lightness, hue);
    float most = max(edge.x, 1e-6);
    float x = colourful / most;
    float knee = more.w;
    if (x <= knee)
        return saturate(mul(screenMatrix(CODES + 6), c));
    // Squeezed: the knee stays, the most there is goes to the screen's edge (ACES's power curve)
    float power = screenNumber(CODES + 11).x;
    float reach = max(edge.y / most, 1.0001);
    float room = (reach - knee) / pow(max(pow((reach - knee) / (1 - knee), power) - 1, 1e-9), 1 / power);
    float d = (x - knee) / room;
    colourful = min(knee + room * d / pow(1 + pow(d, power), 1 / power), 1) * most;
    // and back (CAM16's inverse, Li et al. 2017), straight to the screen's red, green and blue
    t = pow(colourful / more.z / (sqrt(lightness / 100) * more.y), 1 / 0.9);
    float p2 = cam.z * pow(lightness / 100, 1 / cam.w) / cam.y + 0.305;
    float s, co;
    sincos(hue, s, co);
    float gamma = t > 0 ? 23 * p2 * t / (23 * more.x * eccentric + 11 * t * co + 108 * t * s) : 0;
    a = gamma * co;
    b = gamma * s;
    float3 responses = (460 * p2 + float3(451, -891, -220) * a + float3(288, -261, -6300) * b) / 1403 - 0.1;
    float3 back = mul(screenMatrix(CODES + 3), unresponse(responses, cam.x));
    return select(isfinite(back), saturate(back), 0);
}

// A colour in the screen's own red, green and blue, as it is when nothing more is to be done with it.
float3 onScreen(float3 c)
{
    return saturate(mul(screenMatrix(CODES + 6), c));
}

// The pixel's threshold: Jimenez's interleaved gradient noise (2014), fixed on the screen.
float screenThreshold(uint2 pixel)
{
    return frac(52.9829189 * frac(0.06711056 * float(pixel.x) + 0.00583715 * float(pixel.y)));
}

float screenLight(int code, uint channel)
{
    return screenNumbers.Load(int3(code, 0, 0))[channel];
}

// The codes for light the screen is to give (its own linear red, green and blue, white 1): of the two codes around each,
// the upper one as often as makes what the screen gives that light on average, as the screen's own curve says. One
// threshold for the pixel, the same for all three: a grey stays grey, and where there is no light the code is 0.
float3 screenCurve(float3 c, uint2 pixel)
{
    float threshold = screenThreshold(pixel);
    float3 guess = screenNumber(CODES + 11).yzw;
    float3 codes;
    for (uint i = 0; i < 3; i++)
    {
        float light = c[i];
        int below = clamp(int(255 * pow(saturate(light), 1 / guess[i])), 0, CODES - 2);
        // (down to where the code gives no more than this light, up to where the next gives more)
        for (int step = 0; step < CODES && below > 0 && screenLight(below, i) > light; step++)
            below--;
        for (int step = 0; step < CODES && below < CODES - 2 && screenLight(below + 1, i) <= light; step++)
            below++;
        float low = screenLight(below, i);
        float high = screenLight(below + 1, i);
        float share = high > low ? saturate((light - low) / (high - low)) : 0;
        codes[i] = below + (threshold < share ? 1 : 0);
    }
    return codes / (CODES - 1);
}

// The codes for a colour (linear sRGB, white 1) by sRGB's own formula (IEC 61966-2-1), without any table: what is beyond
// what a screen shows is cut off.
float3 plainCurve(float3 c, uint2 pixel)
{
    c = saturate(c);
    float3 codes = 255 * select(c <= 0.0031308, 12.92 * c, 1.055 * pow(max(c, 1e-9), 1 / 2.4) - 0.055);
    return (floor(codes) + select(screenThreshold(pixel) < frac(codes), 1, 0)) / 255;
}
