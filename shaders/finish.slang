// From light to what a screen shows.
import scene;
import screen;
import spots;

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
        c = shown(shoulder(c));
        c = screenCurve(c, pixel);
    }
    else if (frame->view == VIEW_PLAIN)
        c = screenCurve(onScreen(c / frame->held), pixel);
    picture[pixel] = float4(c, 1);
}
