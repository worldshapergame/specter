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
    uint number = (later.layer & ~SEEN_DEPTHS) >> 8;
    uint2 pixel = uint2(number % frame->size.x, number / frame->size.x);
    Random random = Random(pixel, frame->number, 3);
    Lit lit = litAt(later.place, later.flat, later.normal, later.layer);
    // (its patch was met in this frame, by the way that found it)
    if ((later.layer & LATER_WET) != 0)
        lit.medium = waterOf(lit);
    lit.depths = (later.layer & SEEN_DEPTHS) != 0;
    float away = distance(lit.place, frame->seen[number].place);
    Given given = giving(lit, unpackDirection(later.view), Gloss.unpack(later.gloss), unpackBands(later.color),
        unpackBands(later.clear), away, false,
        (later.layer & LATER_MOVING) != 0, float(later.layer >> LATER_GLANCES & 15) / 15, random);
    lighten(pixel, exposed(given.all));
}
