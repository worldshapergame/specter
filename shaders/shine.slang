// What mirrors by itself: the sun and lamps in it, and what a ray meets that goes on from there.
import scene;
import spectral;
import random;
import surface;
import rays;
import cells;
import relief;

// What is less bright than this in a pixel, white being 1, is mostly left out, and counts for more when it is not
static const float FAINT = 0.02;

struct KnownGlints : Glints
{
    Bands shown(Lit lit, Skin skin, inout Random random)
    {
        Bands all = Bands(0);
        float mirrored;
        float bright = skin.worth(frame->sunTowards, frame->sunRadius) * max(dot(lit.normal, frame->sunTowards), 0)
            * frame->sun.brightness();
        float least = FAINT / frame->exposure;
        float kept = min(bright / least, 1);
        if (random.next() < kept)
        {
            Bands falls = sunOn(lit, skin, random, mirrored);
            all = falls * (mirrored / kept);
        }
        bool moves;
        Bands falls = lampsFrom(lit, skin, wantCell(lit), true, false, least, random, moves, mirrored);
        return all + falls * mirrored;
    }

    static bool sharp() { return true; }

    // (as the eye's own picture does: scene.slang's SEEN_PARTS)
    static bool splits() { return SEEN_PARTS; }

    static uint places() { return 16; }
};

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= frame->counts[2].items)
        return;
    Seen seen = frame->shines[id.x];
    uint number = seen.layer >> 8;
    uint2 pixel = uint2(number % frame->size.x, number / frame->size.x);
    Random random = Random(pixel, frame->number, 7);
    // (not yet what water it lies in, as primary tells bounce.slang, for the patch KnownGlints wants. Must be made
    // universal)
    Lit lit = litAt(seen);
    uint dents = number + frame->size.x * frame->size.y;
    if ((seen.layer & SEEN_DENTED) != 0)
        lit.dent = Dent.unpack(frame->dents[dents]);
    Bands clear = unpackBands(seen.clear);
    float3 view = unpackDirection(seen.view);
    Skin skin = Skin.of(lit.normal, view, Gloss.unpack(seen.gloss), 0, clear.brightness());
    Bands found = clear * KnownGlints().shown(lit, skin, random);

    float share;
    Way way = Way.on(lit, glanced(skin, lit.flat, random.both(), share));
    way.spread = max(skin.lean, frame->spread);
    way.carried = clear * share;
    way.glows = true;
    way.follows = true;
    Lit there;
    Bands even;
    Gloss gloss;
    bool on = way.next(KnownGlints(), random, there, even, clear, gloss);
    if (on)
    {
        Seen later;
        later.place = there.place;
        later.flat = packDirection(there.flat);
        later.color = pack(even * (1 / PI), random.next());
        later.normal = packDirection(there.normal);
        // (Not yet: what water it lies in, nor that it stands for water's depths, as bounce.slang tells its own: so
        // that shaders/mirrored.slang looks at its patch, and not at one of what lies out of water there. Must be made
        // universal)
        later.layer = (there.far ? LAYER_FAR : LAYER_WORLD) | number << 8;
        if (there.dent.any())
        {
            later.layer |= SEEN_DENTED;
            frame->dents[dents + frame->size.x * frame->size.y] = there.dent.pack();
        }
        later.clear = pack(clear, random.next());
        later.view = packDirection(-way.along);
        later.gloss = gloss.pack();
        if (any(later.color != 0) || gloss.reflects > 0)
            frame->later[frame->size.x * frame->size.y + Count.add(frame->counts + 3)] = later;
    }
    lighten(pixel, exposed(found + way.found));

    // Where what is mirrored seems to be, behind the surface, and was a frame ago
    if ((seen.layer & SEEN_TURNED) != 0)
        return;
    float2 size = float2(frame->size);
    if (way.met)
    {
        float3 now = way.places.now - 2 * dot(way.places.now - lit.place, lit.normal) * lit.normal;
        float3 before = way.places.before - 2 * dot(way.places.before - lit.place, lit.normal) * lit.normal;
        mirroredGuide[pixel] = frame->before.find(before, size) - frame->eye.find(now, size);
    }
    else
        mirroredGuide[pixel] = frame->before.findAlong(-view, size) - frame->eye.findAlong(-view, size);
}
