// The light that comes over places whose patches could not say how much there is.
import scene;
import spectral;
import random;
import rays;
import cells;

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= frame->counts[1].items)
        return;
    Seen later = frame->later[id.x];
    uint number = later.layer >> 8;
    uint2 pixel = uint2(number % frame->size.x, number / frame->size.x);
    Random random = Random(pixel, frame->number, 3);
    Lit lit = litAt(later);
    float away = distance(lit.place, frame->seen[number].place);
    light[pixel].rgb += (unpackBands(later.color) * falling(lit, away, random).all).color();
}
