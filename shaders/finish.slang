// From light to what a screen shows.
import scene;
import spots;

// Colours by how light they are and how much of two pairs of opposites is in them (Oklab, Björn Ottosson, 2020): what lies
// between one and the grey as light as it looks the same but for how intense it is.
static const float3x3 TO_CONES = float3x3(0.4122214708, 0.5363325363, 0.0514459929, 0.2119034982, 0.6806995451,
    0.1073969566, 0.0883024619, 0.2817188376, 0.6299787005);
static const float3x3 FROM_CONES = float3x3(4.0767416621, -3.3077115913, 0.2309699292, -1.2684380046, 2.6097574011,
    -0.3413193965, -0.0041960863, -0.7034186147, 1.7076147010);
static const float3 LIGHTNESS = float3(0.2104542553, 0.7936177850, -0.0040720468);

// A colour more intense than a screen shows loses as much of that as it has to.
float3 shown(float3 c)
{
    if (min(c.r, min(c.g, c.b)) >= 0)
        return c;
    float3 cones = pow(max(mul(TO_CONES, c), 0), 1.0 / 3);
    float grey = dot(cones, LIGHTNESS);
    float less = 0, more = 1;
    for (uint i = 0; i < 8; i++)
    {
        float half = (less + more) / 2;
        float3 root = lerp(grey, cones, half);
        c = mul(FROM_CONES, root * root * root);
        if (min(c.r, min(c.g, c.b)) >= 0)
            less = half;
        else
            more = half;
    }
    float3 root = lerp(grey, cones, less);
    return max(mul(FROM_CONES, root * root * root), 0);
}

// A screen ends at white, light does not: the brightest part of a colour gets there ever more slowly, and what is darker
// stays as it is. Mostly each of the three does so by itself, as in an eye, or on film: so a flame that blinds is yellow
// and then white, and not pink. What is of one of them alone gets paler the further it is beyond.
float3 shoulder(float3 c)
{
    static const float BEGINS = 0.7;
    static const float APART = 0.75;
    static const float PALER = 0.04;
    float most = max(c.r, max(c.g, c.b));
    if (most <= BEGINS)
        return c;
    float rest = 1 - BEGINS;
    float now = 1 - rest * rest / (most + rest - BEGINS);
    float3 each = select(c <= BEGINS, c, 1 - rest * rest / (max(c, BEGINS) + rest - BEGINS));
    float pale = 1 - 1 / (PALER * (most - now) + 1);
    return lerp(lerp(c * (now / most), each, APART), now, pale);
}

// A screen in a room is far darker than what it shows, and an eye sees less contrast in what is darker: so it gets more,
// around what is neither bright nor dark there. A colour stays the same but for how bright it is.
float contrasted(float3 c)
{
    float bright = dot(c, float3(0.2126, 0.7152, 0.0722));
    return bright > 0 ? pow(bright / frame->grey, frame->contrast - 1) : 1;
}

float3 screenCurve(float3 c)
{
    c = saturate(c);
    return select(c <= 0.0031308, c * 12.92, 1.055 * pow(c, 1 / 2.4) - 0.055);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->shown))
        return;
    float3 c = narrow(frame->cleaned != 0 ? clean[pixel].rgb : light[pixel * frame->size / frame->shown].rgb);
    if (frame->view == VIEW_COLOR)
    {
        c *= frame->exposure / frame->held;
        c *= adapted((float2(pixel) + 0.5) / float2(frame->shown), dot(c, float3(0.2126, 0.7152, 0.0722)));
        c *= contrasted(c);
        c = screenCurve(shoulder(shown(c)));
    }
    else if (frame->view == VIEW_PLAIN)
        c = screenCurve(c);
    picture[pixel] = float4(c, 1);
}
