// Where light comes from to what each pixel shows, over one other surface: from there, what its patch remembers.
import scene;
import spectral;
import random;
import surface;
import rays;
import cells;

// What is less than such a part of the light on a patch, or less bright, white being 1, is mostly left out, and counts
// for more when it is not
static const float MATTERS = 0.25;
static const float BARELY = 0.002;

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
    uint cell = wantCell(lit);
    frame->seen[number].layer = seen.layer | (cell + 1) << 8;
    Random random = Random(pixel, frame->number, 1);
    // Now and then as if from a mirror, as often as that matters
    Bands even = unpackBands(seen.color) * (1 / PI);
    Bands clear = unpackBands(seen.clear);
    Gloss gloss = Gloss.unpack(seen.gloss);
    Skin skin = Skin.of(lit.normal, unpackDirection(seen.view), gloss, even.brightness() * PI, clear.brightness());
    float glance = skin.clear * givenBack(gloss, skin.upright);
    glance /= max(glance + skin.even, 1e-12);
    float share;
    float3 along = random.next() < glance ? skin.glance(random.both(), share) : leaving(lit.normal, random.both());
    float upright = dot(along, lit.normal);
    if (upright <= 0 || dot(along, lit.flat) <= 0)
        return;
    float likely = (1 - glance) * upright / PI + (glance > 0 ? glance * skin.chance(along) : 0);
    Way way = Way.on(lit, along);
    way.carried = (even + clear * skin.mirrors(along, 0)) * (upright / max(likely, 1e-9));
    Lit there;
    Bands color;
    if (way.next(NoGlints(), random, there, color, gloss))
    {
        even = way.carried * color * (1 / PI);
        uint other = meetCell(there);
        Gist gist = {};
        float asked = 1;
        uint how = 0;
        if (other != NONE)
            gist = frame->cells.gists[other];
        if ((gist.flags & (GIST_READY | GIST_SPLIT)) == GIST_READY
            && hasDirect(gist, there, distance(there.place, lit.place)))
        {
            Skin back = Skin.of(there.normal, -way.along, gloss, 0, 1);
            float part = givenBack(gloss, back.upright);
            Bands known = givenOn(gist, back, part, even, way.carried);
            way.found = way.found + known;
            // What moving lamps bring there is looked for as often as that matters beside the rest, and so is what it
            // mirrors of other surfaces
            float most = movingOn(there);
            float least = max(MATTERS * gist.all.brightness(), BARELY * PI / frame->exposure);
            float looks = glances(gist, part, way.carried, known);
            asked = max(min(most / least, 1), looks);
            how = LATER_MOVING | uint(min(ceil(looks / max(asked, 1e-9) * 15), 15)) << LATER_GLANCES;
        }
        if (random.next() < asked)
        {
            even = even * (1 / asked);
            way.carried = way.carried * (1 / asked);
            Seen later;
            later.place = there.place;
            later.flat = packDirection(there.flat);
            later.color = pack(even, random.next());
            later.normal = packDirection(there.normal);
            later.layer = (there.far ? LAYER_FAR : LAYER_WORLD) | how | number << 8;
            later.clear = pack(way.carried, random.next());
            later.view = packDirection(-way.along);
            later.gloss = gloss.pack();
            if (any(later.color != 0) || gloss.reflects > 0)
                frame->later[Count.add(frame->counts + 1)] = later;
        }
    }
    light[pixel].rgb += exposed(way.found);
}
