// What falls on what each pixel shows straight from the sun and from lamps.
import scene;
import spectral;
import random;
import rays;
import cells;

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
    Lit lit = litAt(seen);
    uint cell = (seen.layer >> 8) - 1;
    Random random = Random(pixel, frame->number, 4);
    bool moves;
    Bands falls = sunOn(lit, random) + lampsFrom(lit, cell, true, random, moves);
    light[pixel].rgb += (unpackBands(seen.color) * falls).color() / PI;
}
