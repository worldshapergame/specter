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
    Lit lit = litAt(seen);
    // (and what primary says over its colour: the water it lies in, or that it is water's own surface)
    lit.medium = seen.color.x;
    lit.depths = (seen.color.y & 1) != 0;
    bool glass = (seen.color.y & 2) != 0;
    uint dents = number + frame->size.x * frame->size.y;
    if ((seen.layer & SEEN_DENTED) != 0)
        lit.dent = Dent.unpack(frame->dents[dents]);
    Bands clear = unpackBands(seen.clear);
    float3 view = unpackDirection(seen.view);
    Skin skin = Skin.of(lit.normal, view, Gloss.unpack(seen.gloss), 0, clear.brightness());
    Bands found = clear * KnownGlints().shown(lit, skin, random);

    float share;
    Way way = Way.on(lit, glanced(skin, lit.flat, random.both(), share));
    way.within = lit.medium;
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
        later.layer = (there.far ? LAYER_FAR : LAYER_WORLD) | (there.medium != 0 ? LATER_WET : 0)
            | (there.depths ? SEEN_DEPTHS : 0) | number << 8;
        // (in water its patch is to be kept: shaders/mirrored.slang finds what water it is by that)
        if (there.medium != 0)
            wantCell(there);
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
    float3 glint = exposed(found + way.found);
    if ((frame->flags & 512) != 0)
    {
        uint count = frame->size.x * frame->size.y;
        float* pending = frame->depths + 5 * (count + number);
        // Match the visible boundary, not the stochastic hit behind it.
        ((uint*)frame->depths)[20 * count + (frame->number & 1) * count + number] =
            glass ? packDirection(normalGuide[pixel].xyz) : seen.normal;
        pending[0] = glint.x;
        pending[1] = glint.y;
        pending[2] = glint.z;
        pending[3] = glass ? -1 / max(depthGuide[pixel], 1e-8)
            : distance(frame->eye.position, lit.place) * (lit.depths ? -1 : 1);
        // A reflected object can leave the pane without the pane moving.
        // Match the virtual hit as well as the front boundary in the resolve.
        if (pending[3] < 0)
        {
            float* record = frame->depths + 23 * count + 4 * ((frame->number & 1) * count + number);
            record[3] = way.met ? distance(way.places.now, lit.place) : 0;
        }
        // Negative ranges mark glass and water. Include rays that missed.
        ((uint*)pending)[4] = 0x80000000u | (frame->number << 5);
    }
    else
        lighten(pixel, glint);

    // Where what is mirrored seems to be, behind the surface, and was a frame ago
    if ((seen.layer & SEEN_TURNED) != 0)
        return;
    // A window can transmit empty sky. Its reflection still needs a
    // specular albedo and surface normal for the reconstruction pass.
    if (lit.depths && depthGuide[pixel] == 0)
    {
        float amount = givenBack(Gloss.unpack(seen.gloss), saturate(dot(lit.normal, view)));
        specularGuide[pixel] = saturate(wide(unpackBands(seen.clear).color()) * amount);
        depthGuide[pixel] = 1 / max(lensDepth(frame->eye, lit.place - frame->eye.position), 1);
        normalGuide[pixel] = float4(lit.normal, Gloss.unpack(seen.gloss).rough);
    }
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
