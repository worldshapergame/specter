// From light to what a screen shows.
import scene;
import spots;

// A screen ends at white, light does not: the brightest part of a colour gets there ever more slowly, and what is darker
// stays as it is. Mostly each of the three does so by itself, as in an eye, or on film: so a flame that blinds is yellow
// and then white, and not pink. What is of one of them alone gets paler the further it is beyond.
float3 shoulder(float3 c)
{
    static const float BEGINS = 0.7;
    static const float APART = 0.75;
    static const float PALER = 0.04;
    // (what is more intense than a screen shows loses as much as it has to, not its brightness)
    float bright = max(dot(c, float3(0.2126, 0.7152, 0.0722)), 0);
    float least = min(c.r, min(c.g, c.b));
    if (least < 0)
        c = bright + (c - bright) * (bright / max(bright - least, 1e-12));
    float most = max(c.r, max(c.g, c.b));
    if (most <= BEGINS)
        return c;
    float rest = 1 - BEGINS;
    float now = 1 - rest * rest / (most + rest - BEGINS);
    float3 each = select(c <= BEGINS, c, 1 - rest * rest / (max(c, BEGINS) + rest - BEGINS));
    float pale = 1 - 1 / (PALER * (most - now) + 1);
    return lerp(lerp(c * (now / most), each, APART), now, pale);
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
    float3 c = frame->cleaned != 0 ? clean[pixel].rgb : light[pixel * frame->size / frame->shown].rgb;
    if (frame->view == VIEW_COLOR)
    {
        c *= frame->exposure / frame->held;
        c *= adapted((float2(pixel) + 0.5) / float2(frame->shown), dot(c, float3(0.2126, 0.7152, 0.0722)));
        c = screenCurve(shoulder(c));
    }
    else if (frame->view == VIEW_PLAIN)
        c = screenCurve(c);
    picture[pixel] = float4(c, 1);
}
