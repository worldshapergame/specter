// The light that falls on what each pixel shows.
import scene;
import spectral;
import random;
import rays;

Bands bounced(Lit lit, inout Random random)
{
    Way way;
    way.from = lit.start();
    way.along = leaving(lit.normal, random.both());
    way.spread = 0.2;
    way.layers = lit.far ? LAYER_FAR : LAYER_WORLD | LAYER_OPENING;
    way.own = LAYER_OWN;
    way.carried = Bands(1);
    way.found = Bands(0);
    if (dot(way.along, lit.flat) <= 0)
        return way.found;
    Lit there;
    Bands color;
    if (way.next(random, there, color))
        way.found = way.found + way.carried * color * (sunOn(there, random) + lampsOn(there, random)) * (1 / PI);
    return way.found * PI;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->size))
        return;
    Seen seen = frame->seen[pixel.y * frame->size.x + pixel.x];
    if (all(seen.color == 0))
        return;
    Lit lit;
    lit.place = seen.place;
    lit.flat = unpackDirection(seen.flat);
    lit.normal = unpackDirection(seen.normal);
    lit.far = seen.layer == LAYER_FAR;
    Random random = Random(pixel, frame->number, 1);
    Bands falls = sunOn(lit, random) + lampsOn(lit, random) + bounced(lit, random);
    light[pixel].rgb += (unpackBands(seen.color) * falls).color() / PI;
}
