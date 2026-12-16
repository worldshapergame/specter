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
    Lit lit = litAt(later.place, later.flat, later.normal, later.layer);
    float away = distance(lit.place, frame->seen[number].place);
    bool sharp = (later.layer & LATER_SHARP) != 0;
    Given given = giving(lit, unpackDirection(later.view), Gloss.unpack(later.gloss), unpackBands(later.color),
        unpackBands(later.clear), away, sharp,
        (later.layer & LATER_MOVING) != 0, float(later.layer >> LATER_GLANCES & 15) / 15, random);
    light[pixel].rgb += exposed(given.all);
}
