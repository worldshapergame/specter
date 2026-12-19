// From light to what a screen shows.
import scene;
import appearance;
import screen;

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
        if ((frame->flags & FRAME_AS_IT_IS) == 0)
            c = appearance(c, pixel);
        else
            c = saturate(c * frame->exposure / frame->held);
        if ((frame->flags & FRAME_NO_TABLES) == 0)
            c = screenCurve(shown(c), pixel);
        else
            c = plainCurve(c, pixel);
    }
    else if (frame->view == VIEW_PLAIN)
        c = screenCurve(onScreen(c / frame->held), pixel);
    picture[pixel] = float4(c, 1);
}
