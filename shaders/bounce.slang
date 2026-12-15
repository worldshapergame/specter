// Where light comes from to what each pixel shows, over one other surface: from there, what its patch remembers.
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
    uint number = pixel.y * frame->size.x + pixel.x;
    Seen seen = frame->seen[number];
    if (all(seen.color == 0))
        return;
    Lit lit = litAt(seen);
    uint cell = wantCell(lit);
    frame->seen[number].layer = seen.layer | (cell + 1) << 8;
    Random random = Random(pixel, frame->number, 1);
    Way way;
    way.from = lit.start();
    way.along = leaving(lit.normal, random.both());
    way.spread = 0.2;
    way.layers = lit.far ? LAYER_FAR : LAYER_WORLD | LAYER_OPENING;
    way.own = LAYER_OWN;
    way.carried = unpackBands(seen.color);
    way.found = Bands(0);
    if (dot(way.along, lit.flat) <= 0)
        return;
    Lit there;
    Bands color;
    if (way.next(random, there, color))
    {
        Bands carried = way.carried * color * (1 / PI);
        uint other = meetCell(there);
        Gist gist = {};
        if (other != NONE)
            gist = frame->cells.gists[other];
        if ((gist.flags & (GIST_READY | GIST_SPLIT)) == GIST_READY
            && hasDirect(gist, there, distance(there.place, lit.place)) && !anyMoving(there))
            way.found = way.found + carried * gist.all;
        else
        {
            Seen later;
            later.place = there.place;
            later.flat = packDirection(there.flat);
            later.color = pack(carried, random.next());
            later.normal = packDirection(there.normal);
            later.layer = (there.far ? LAYER_FAR : LAYER_WORLD) | number << 8;
            if (any(later.color != 0))
                frame->later[Count.add(frame->counts + 1)] = later;
        }
    }
    light[pixel].rgb += way.found.color();
}
