// Where light comes from to what each pixel shows, over one other surface: from there, what its patch remembers.
import scene;
import spectral;
import random;
import surface;
import rays;
import cells;
import relief;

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
    // (primary says over the layer what water it lies in; from here on, what patch it is in is said there)
    lit.medium = (seen.layer & ~SEEN_DEPTHS) >> 8;
    lit.depths = (seen.layer & SEEN_DEPTHS) != 0;
    uint cell = wantCell(lit);
    frame->seen[number].layer = seen.layer & 0xff | (cell + 1) << 8;
    Random random = Random(pixel, frame->number, 1);
    if ((frame->flags & FRAME_DIRECT_ONLY) != 0)
    {
        // offer() already removed the specular share from the diffuse colour.
        if ((seen.layer & SEEN_DENTED) != 0)
            lit.dent = Dent.unpack(frame->dents[number]);
        Bands matt = unpackBands(seen.color) * (1 / PI);
        lighten(pixel, exposed(visibleSky(lit, matt, random)));
        return;
    }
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
    if (upright <= 0)
        return;
    float likely = (1 - glance) * upright / PI + (glance > 0 ? glance * skin.chance(along) : 0);
    Way way = Way.on(lit, above(along, lit.flat));
    way.within = lit.medium;
    float specular = skin.mirrors(along, 0);
    way.carried = (even + clear * specular) * (upright / max(likely, 1e-9));
    if ((seen.layer & SEEN_DENTED) != 0
        && random.next() >= Dent.unpack(frame->dents[number]).lets(along, lit.flat))
    {
        // It comes from what stands beside it on the same surface, which gets about as much light, and gives as much back
        if (cell == NONE || (frame->cells.gists[cell].flags & GIST_READY) == 0)
            return;
        // (a half of all light comes flatter than by this much)
        Bands back = even * PI + clear * givenBack(gloss, 0.7);
        back = Bands(min(back.low, 0.95), min(back.high, 0.95));
        lighten(pixel, exposed(way.carried * back * frame->cells.gists[cell].all * (1 / PI)));
        return;
    }
    Lit there;
    if (way.next(NoGlints(), random, there, even, clear, gloss))
    {
        even = even * (1 / PI);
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
            Bands known = givenOn(gist, back, part, even, clear);
            way.found = way.found + known;
            // What moving lamps bring there is looked for as often as that matters beside the rest, and so is what it
            // mirrors of other surfaces
            float most = movingOn(there);
            float least = max(MATTERS * gist.all.brightness(), BARELY * PI / frame->exposure);
            float looks = glances(gist, part, clear, known);
            asked = max(min(most / least, 1), looks);
            how = LATER_MOVING | uint(min(ceil(looks / max(asked, 1e-9) * 15), 15)) << LATER_GLANCES;
        }
        if (random.next() < asked)
        {
            even = even * (1 / asked);
            clear = clear * (1 / asked);
            Seen later;
            later.place = there.place;
            later.flat = packDirection(there.flat);
            later.color = pack(even, random.next());
            later.normal = packDirection(there.normal);
            later.layer = (there.far ? LAYER_FAR : LAYER_WORLD) | how | (there.medium != 0 ? LATER_WET : 0)
                | (there.depths ? SEEN_DEPTHS : 0) | number << 8;
            later.clear = pack(clear, random.next());
            later.view = packDirection(-way.along);
            later.gloss = gloss.pack();
            if (any(later.color != 0) || gloss.reflects > 0)
                frame->later[Count.add(frame->counts + 1)] = later;
        }
    }
    else if (way.missedScreen && frame->probeCount != 0 && specular > 0 && any(seen.clear != 0))
    {
        // This estimator carries diffuse and glossy energy on the same ray.
        // Replace the specular share of the old sky fallback only.
        Hit miss = {};
        Bands fill;
        if (filledGap(miss, way.from, way.along, 0, fill) > 0)
        {
            Bands prior = way.along.z > 0 ? skyBands(way.along) : Bands(0);
            Bands reflected = unpackBands(seen.clear) * (specular * upright / max(likely, 1e-9));
            way.found = way.found + reflected * (fill + prior * -1);
        }
    }
    lighten(pixel, exposed(way.found));
}
