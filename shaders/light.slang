// What falls on what each pixel shows straight from the sun and from lamps.
import scene;
import spectral;
import random;
import surface;
import rays;
import cells;
import relief;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->size))
        return;
    uint number = pixel.y * frame->size.x + pixel.x;
    Seen seen = frame->seen[number];
    if (all(seen.color == 0) && all(seen.clear == 0))
        return;
    Lit lit = litAt(seen);
    if ((seen.layer & SEEN_DENTED) != 0)
        lit.dent = Dent.unpack(frame->dents[number]);
    uint cell = (seen.layer >> 8) - 1;
    Random random = Random(pixel, frame->number, 4);
    Bands even = unpackBands(seen.color) * (1 / PI);
    Bands clear = unpackBands(seen.clear);
    Skin skin = Skin.of(lit.normal, unpackDirection(seen.view), Gloss.unpack(seen.gloss), even.brightness() * PI,
        clear.brightness());
    float mirrored;
    Bands falls = sunOn(lit, skin, random, mirrored, true);
    Bands shows = falls * (even + clear * mirrored);
    bool moves;
    falls = lampsFrom(lit, skin, cell, true, true, 0, random, moves, mirrored);
    shows = shows + falls * (even + clear * mirrored);
    // (and what water and clear solids bent of lamps' light, or mirrors turned: as matt)
    bool known;
    shows = shows + lampsBent(lit, true, known) * even;
    lighten(pixel, exposed(shows));
}
