// From light to what a screen shows.
import scene;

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
        c = screenCurve(c * 0.8 * (1 + c / 16) / (1 + c * 0.5));
    else if (frame->view == VIEW_PLAIN)
        c = screenCurve(c);
    picture[pixel] = float4(c, 1);
}
