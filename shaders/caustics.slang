// Sends paths of light from the sun through what bends it or mirrors it, and lays down the light of each where it comes
// to a surface that takes it (shaders/caustic_cells.slang). Paths begin on the plane that faces the sun, spread evenly
// over the tiles that are sent paths in this frame (shaders/caustics_plan.slang). Each carries the light that falls on
// its share of the tile, and two neighbours as far from it as the next paths are, for where they go too: so where it
// comes to, it brings its light to as much of the surface as lies between those, however the faces on the way spread or
// gathered it (Igehy, "Tracing ray differentials", 1999: here by the neighbours themselves, on the plane of each face
// it meets). A path that went straight to where it comes to lays nothing down: the sun's own rays have that light.
//
// Where what is in the sun mirrors it, nothing asks for paths: the light goes to some other place. So a few paths over
// all tiles around the eye only look whether there is something under them that mirrors the sun onto something else;
// those tiles are sent paths of their own for a while, and paths sent from them that mirror light keep that up.
import scene;
import spectral;
import random;
import surface;
import optics;
import rays;
import caustic_cells;

// Paths begin so many metres towards the sun from the plane through the eye: beyond all that a scene has. (So far off,
// where a path gets to by its distance is some hundredths of a unit out: where it first meets something is found from
// the corners of what it met, `metAt`.)
static const float BEGIN = 4000;
// A path goes on past so many faces at most.
static const uint EVENTS = 12;
// Its light is laid down over so many patches across at most.
static const uint FOOTPRINT_MOST = 4;

// What may let light by.
static const uint SEEN_THROUGH = MATERIAL_ALPHA | MATERIAL_MULTIPLY | MATERIAL_ADD | MATERIAL_CLEAR;

// A path on its way.
struct Path
{
    float3 from;
    float3 along;
    float3 sun;    // the way to the sun it came from
    Bands flux;
    float3 du, dv; // where its neighbours are, from it
    float3 tu, tv; // and how their ways go apart from its own
    uint slot;     // the tile it was sent from
    uint inside;   // what it goes through, if not 0: the material, 1 more
    Parting parting; // which of its wavelengths it carries, as they part in what bends them unlike each other
    bool turned;   // something bent or mirrored it, so that the sun's own rays do not have its light where it comes to
    bool mirrored; // something mirrored it
    bool checked;  // how much of the sun gets to where it was first turned is counted, as a shadow ray from there finds
    bool moving;   // something it met moved
};

// Whether a ray goes on past a surface it met, but for what that lets by. (What lets light by only by chance, by how
// solid it is, stopped it)
bool passes(Material m, Surface s)
{
    return (m.flags & SEEN_THROUGH) != 0 && (m.flags & MATERIAL_CUTOUT) == 0
        && !StopsByChance.only(frame->materials + s.material, s.flat);
}

// Whether a surface that does not let light by mirrors the sun's light by itself, as `gloss` says: if it is bare metal,
// once that is made of its colour.
bool polished(Gloss gloss)
{
    return gloss.rough < POLISHED && (gloss.reflects > 0 || gloss.metal > 0);
}

// Whether a path's light is thrown by what mirrors as well: not for the slow way, which finds that by rays of its own
// from what is lit (truth.slang), so that the two can be held against each other.
bool thrown()
{
    return frame->caustics.truth == 0;
}

// The normal of a face where a path's neighbour meets it, at `place` on its plane, past its edges as well: with its
// bumps over as much of them as a path stands for (`wide`, in widths of its pictures), and for a medium's face, where
// those fit, as for the path itself (`eta` more than 0).
float3 neighbourNormal(Hit hit, Material m, float3 place, float3 along, float wide, float eta)
{
    Hit near = hit;
    near.corner = Corners.of(uint3(hit.instance, hit.part, hit.triangle), hit.toWorld, place).shares.yz;
    near.look();
    float3 smooth = near.surface.normal;
    near.bend(m, along, wide);
    return eta > 0 ? faceNormal(along, near.surface.normal, smooth, near.surface.flat, eta) : near.surface.normal;
}

// The way on of a neighbour that comes `along` to a face where its normal is `normal`: through it into something `by`
// times slower if `goes`, else back.
float3 neighbourOn(float3 along, float3 normal, float by, bool goes)
{
    float3 on = reflect(along, normal);
    if (goes)
        bent(along, normal, by, on);
    return on;
}

// Whether what a ray met is somewhere else than a frame ago, or was not there then.
bool movedAt(Hit hit)
{
    if (frame->instances[hit.instance].parts[hit.part].shift == NOT_SEEN)
        return true;
    Places places = hit.places();
    return any(abs(places.now - places.before) > 0.01);
}

// Lays a path's light down where it came to a surface, on patches of one size: over as many of them as its neighbours
// are apart, `du` and `dv` from it.
void layAt(float3 at, float3 flat, Bands flux, float3 du, float3 dv, uint size, bool moving, inout Random random)
{
    float width = cellWidth(size);
    float3 steep = abs(flat);
    uint axis = steep.x > steep.y && steep.x > steep.z ? 0 : steep.y > steep.z ? 1 : 2;
    float3 spans = abs(du) + abs(dv);
    spans[axis] = 0;
    float most = max(spans.x, max(spans.y, spans.z));
    uint across = uint(clamp(ceil(most / width), 1, FOOTPRINT_MOST));
    if (across == 1)
    {
        causticLay(at, flat, flux, size, false, moving, random);
        return;
    }
    Bands each = flux * (1 / float(across * across));
    for (uint k = 0; k < across * across; k++)
    {
        float2 part = (float2(k % across, k / across) + 0.5) / across - 0.5;
        causticLay(at + du * part.x + dv * part.y, flat, each, size, true, moving, random);
    }
}

// The same, in the size of patches there is for where it came to, and near where they get twice as wide, in both. Where
// it was mirrored, the tile it came from goes on being sent paths.
void lay(float3 at, float3 flat, Path path, inout Random random)
{
    float level = cellLevel(at);
    uint size = uint(level);
    float rest = level - size;
    layAt(at, flat, path.flux, path.du, path.dv, size, path.moving, random);
    if (rest > 1 - CELL_BOTH)
        layAt(at, flat, path.flux, path.du, path.dv, size + 1, path.moving, random);
    else if (rest < CELL_BOTH && size > 0)
        layAt(at, flat, path.flux, path.du, path.dv, size - 1, path.moving, random);
    // (counted for tests, a wave at a time)
    uint laid = WaveActiveCountBits(true);
    if (WaveIsFirstLane())
        InterlockedAdd(frame->caustics.work->laid, laid);
    uint slot, tiles;
    if (tileOf(at, slot, tiles) && frame->caustics.tiles[slot].lit != frame->number)
        frame->caustics.tiles[slot].lit = frame->number;
    if (path.mirrored)
        causticsMirror(path.slot);
}

// Where a path met something: from the corners of what it met if it came from where paths begin, else by its distance.
float3 metAt(Path path, Hit hit, bool first)
{
    return first ? hit.places().now : path.from + path.along * hit.distance;
}

// Counts how much of the sun gets to where a path is first turned, `at`: false if none does.
bool sees(inout Path path, float3 at)
{
    if (path.checked)
        return path.flux.most() > 0;
    // (from a hair before it, as `reached` has it)
    float3 size = abs(at);
    float3 before = at - path.along * (0.004 + 2e-6 * max(size.x, max(size.y, size.z)));
    float sky = passageOfSky(before, path.sun, LAYER_WORLD | LAYER_OWN);
    path.flux = path.flux * sky;
    path.checked = true;
    return sky > 0;
}

// A path that came to `at` mirrored there, as a surface of `skin` gives it back, and its neighbours by the normals
// where they meet it; `share`: how much of its light goes on.
Path glancedOff(Path path, float3 at, float3 flat, Skin skin, float3 normalU, float3 normalV, inout Random random,
    out float share)
{
    Path on = path;
    float3 was = path.along;
    on.along = glanced(skin, flat, random.both(), share);
    // (its neighbours go off as far from the way a mirror would give it back as that turns them)
    float3 straight = reflect(was, skin.normal);
    on.tu = reflect(normalize(was + path.tu), normalU) - straight;
    on.tv = reflect(normalize(was + path.tv), normalV) - straight;
    on.from = outOf(at, flat);
    on.turned = true;
    on.mirrored = true;
    return on;
}

// Follows a path until its light is laid down or lost. Where a surface gives back some of its light as from a mirror
// and lets the rest by, the first time that happens and `forks`, what it gives back goes on as `other`: true then.
bool follow(inout Path path, bool forks, inout Random random, out Path other)
{
    other = path;
    bool forked = false;
    for (uint event = 0; event < EVENTS; event++)
    {
        StopsByChance passing = { random };
        Hit hit = trace(path.from, path.along, 0, LAYER_WORLD | LAYER_OWN, 0, passing);
        random = passing.random;
        if (!hit.any)
            return forked;
        Surface s = hit.surface;
        Material m = frame->materials[s.material];
        float3 at = metAt(path, hit, event == 0 && !path.turned);
        float facing = min(dot(path.along, s.flat), -1e-3);
        path.du += path.tu * hit.distance;
        path.dv += path.tv * hit.distance;
        path.du -= path.along * (dot(path.du, s.flat) / facing);
        path.dv -= path.along * (dot(path.dv, s.flat) / facing);
        if (path.inside != 0)
            path.flux = path.flux * keptOver(mediumTakes(frame->materials[path.inside - 1]), hit.distance);
        float wide = sqrt(length(cross(path.du, path.dv))) * s.texelSpread;
        bool medium = (m.flags & MATERIAL_MEDIUM) != 0;
        bool leaves = medium && leavesMedium(m.flags, m.tintByAlpha, hit.triangle, s.flat, path.along);
        // (into what it is in: another face of it in the same place)
        if (medium && !leaves && path.inside != 0)
        {
            path.from = outOf(at, -s.flat);
            continue;
        }
        bool mirror = (m.flags & MATERIAL_MIRROR) != 0;
        bool through = !medium && !mirror && passes(m, s);
        if (!medium && !mirror && !through && path.turned)
        {
            lay(at, s.flat, path, random);
            return forked;
        }
        // What does what to it: a medium's face bends it, a mirror gives it back, a pane gives back some the first time
        // a path meets one, and so does what is polished, all of it for bare metal (the rest the sun's own rays have)
        Gloss gloss = {};
        if (medium)
            gloss = faceOfMedium(m, s);
        else if (!mirror && thrown() && (!through || (forks && !forked)))
            gloss = glossAt(m, s, wide);
        bool pane = through && (m.flags & MATERIAL_ALPHA) != 0 && gloss.reflects > 0 && gloss.rough < POLISHED
            && forks && !forked && thrown();
        bool polish = !medium && !mirror && !through && polished(gloss) && thrown();
        if (!medium && !mirror && !pane && !polish)
        {
            if (!through)
                return forked;
            // What lets light by: before the first face that turns it, the shadow ray from there counts it; after that,
            // as shadow rays do
            if (path.checked)
            {
                float by = (m.flags & SEEN_THROUGH) == MATERIAL_ADD ? 1 : lets(s, m, path.along);
                path.flux = path.flux * by;
                if (path.flux.most() <= 0)
                    return forked;
            }
            path.from = outOf(at, -s.flat);
            continue;
        }
        if ((mirror && !thrown()) || !sees(path, at))
            return forked;
        path.moving = path.moving || movedAt(hit);
        // Its normal there, with its bumps or waves over as much of them as the path stands for, as Way.follow has
        // them; and its neighbours'
        // (its wavelengths part as much as the sun's disc is wide: within that the light of one blurs as much)
        bool parts = medium && (frame->flags & FRAME_PARTS) != 0;
        float cone = 2 * frame->sunRadius;
        float eta = medium ? (parts ? path.parting.index(m) : mediumEta(m)) : 1;
        float by = medium ? (leaves ? 1 / eta : eta) : 0;
        float3 was = path.along;
        float3 normal = s.flat, normalU = s.flat, normalV = s.flat;
        if (!mirror)
        {
            float3 smooth = s.normal;
            hit.bend(m, was, wide);
            normal = medium ? faceNormal(was, hit.surface.normal, smooth, s.flat, by) : hit.surface.normal;
            normalU = neighbourNormal(hit, m, at + path.du, normalize(was + path.tu), wide, by);
            normalV = neighbourNormal(hit, m, at + path.dv, normalize(was + path.tv), wide, by);
        }
        // A mirror gives back all but what silver takes
        if (mirror)
        {
            path.along = reflect(was, s.flat);
            path.tu = reflect(normalize(was + path.tu), s.flat) - path.along;
            path.tv = reflect(normalize(was + path.tv), s.flat) - path.along;
            path.from = outOf(at, s.flat);
            path.flux = path.flux * SILVER;
            path.turned = true;
            path.mirrored = true;
            continue;
        }
        float upright = max(dot(normal, -was), 0.002);
        if (polish)
        {
            // Some of it may be metal, and the rest not: by chance it is the one or the other
            Bands sheen = Bands(1);
            if (gloss.metal > 0 && random.next() < gloss.metal)
            {
                gloss.metal = 1;
                sheen = asMetal(gloss, lifted(m, shownAt(m, s, wide).color, gloss.lifts), upright);
            }
            else
                gloss.metal = 0;
            if (gloss.reflects <= 0)
                return forked;
            float share;
            path = glancedOff(path, at, s.flat, Skin.of(normal, -was, gloss, 0, 1), normalU, normalV, random, share);
            path.flux = path.flux * sheen * share;
            if (path.flux.most() <= 0)
                return forked;
            continue;
        }
        if (pane)
        {
            // Its far face gives back the same way as its near one
            Skin skin = Skin.of(normal, -was, gloss, 0, 1);
            float once = givenBack(gloss, skin.upright);
            float share;
            other = glancedOff(path, at, s.flat, skin, normalU, normalV, random, share);
            other.flux = other.flux * (share * givenBackByPane(gloss, skin.upright) / max(once, 1e-6));
            forked = other.flux.most() > 0;
            path.flux = path.flux * lets(s, m, was);
            if (path.flux.most() <= 0)
                return forked;
            path.from = outOf(at, -s.flat);
            continue;
        }
        // From air, what a medium's face gives back goes on as a path of its own, as from a mirror of the face's gloss
        if (!leaves && forks && !forked && thrown() && gloss.reflects > 0)
        {
            float share;
            other = glancedOff(path, at, s.flat, Skin.of(normal, -was, gloss, 0, 1), normalU, normalV, random, share);
            other.flux = other.flux * share;
            forked = other.flux.most() > 0;
        }
        // Into it, by what its face gives back as the eye's rays find; out of it, by what a smooth face does, and
        // beyond a cone round the normal nothing gets out
        float on;
        float crosses = leaves ? 1 - dielectric(upright, by, on) : 1 - givenBack(gloss, upright);
        bool goes = crosses > 0;
        // Its wavelengths part going in, where it lands in there, or going out (rays.slang's Parting); going out, the
        // group that goes on may not get out there
        if (goes && parts && !leaves)
        {
            path.parting.enter(m, was, normal, cone, random, path.flux);
            eta = path.parting.index(m);
            by = eta;
        }
        if (goes)
        {
            bent(was, normal, by, path.along);
            if (parts && leaves)
            {
                uint parted = path.parting.leave(m, was, normal, eta, cone, -1, random, path.along, path.flux);
                goes = parted != 2;
                by = 1 / path.parting.index(m);
            }
        }
        if (goes)
        {
            path.flux = path.flux * crosses;
            path.inside = leaves ? 0 : s.material + 1;
            path.from = outOf(at, -s.flat);
        }
        else
        {
            path.along = reflect(was, normal);
            path.from = outOf(at, s.flat);
            if (parts)
                path.parting.mirror(normal);
        }
        path.tu = neighbourOn(normalize(was + path.tu), normalU, by, goes) - path.along;
        path.tv = neighbourOn(normalize(was + path.tv), normalV, by, goes) - path.along;
        path.turned = true;
    }
    return forked;
}

// The place on the plane of the `k`th of a tile's `across` times `across` paths, by chance within its square, and how
// far apart they are: false where finer tiles are, which have it.
bool startOf(uint slot, uint k, uint across, float2 eye, inout Random random, out float2 on, out float step)
{
    uint level = slot / (TILES_ACROSS * TILES_ACROSS);
    float width = tileWidth(level);
    step = width / across;
    on = float2(frame->caustics.tiles[slot].at) * width + (float2(k % across, k / across) + random.both()) * step;
    return tileLevel(on, eye) == level;
}

// A path from there, coming from a place on the sun.
Path begin(uint slot, float2 on, float step, float3x3 axes, inout Random random)
{
    Path path;
    path.sun = normalize(frame->sunTowards
        + mul(float3(onDisc(random.both()) * frame->sunRadius, 0), around(frame->sunTowards)));
    path.along = -path.sun;
    path.from = axes[0] * on.x + axes[1] * on.y + axes[2] * dot(frame->eye.position, axes[2])
        + path.sun * (BEGIN * frame->unitsPerMeter);
    // The sun's light on the path's share of the plane
    path.flux = frame->sun * (step * step * dot(path.sun, axes[2]));
    path.du = axes[0] * step;
    path.dv = axes[1] * step;
    path.tu = 0;
    path.tv = 0;
    path.slot = slot;
    path.inside = 0;
    path.parting = Parting.all(path.along);
    path.turned = false;
    path.mirrored = false;
    path.checked = false;
    path.moving = false;
    return path;
}

// One path: the `k`th of a tile's `across` times `across`; and after it, what something on its way gave back of it.
void cast(uint slot, uint k, uint across, float2 eye, float3x3 axes)
{
    int2 tile = frame->caustics.tiles[slot].at;
    // (the slow way sends the same paths again after each new beginning)
    uint seed = frame->caustics.truth != 0 ? frame->summed : frame->number;
    Random random = Random(uint2(k, Random.mix(uint(tile.x) + Random.mix(uint(tile.y) + slot))), seed, 21);
    float2 on;
    float step;
    if (!startOf(slot, k, across, eye, random, on, step))
        return;
    Path path = begin(slot, on, step, axes, random);
    [loop]
    for (uint round = 0; round < 2; round++)
    {
        Path other;
        if (!follow(path, round == 0, random, other))
            return;
        path = other;
    }
}

// One of the few paths that only look whether there is something under a tile that mirrors the sun's light onto
// something else. They go on past what lets light by, and end at anything else.
void look(uint slot, uint k, float2 eye, float3x3 axes)
{
    Random random = Random(uint2(k, slot), frame->number, 22);
    float2 on;
    float step;
    if (!startOf(slot, k, CAUSTIC_LOOKS_ACROSS, eye, random, on, step))
        return;
    Path path = begin(slot, on, step, axes, random);
    for (uint event = 0; event < EVENTS; event++)
    {
        StopsByChance passing = { random };
        Hit hit = trace(path.from, path.along, 0, LAYER_WORLD | LAYER_OWN, 0, passing);
        random = passing.random;
        if (!hit.any)
            return;
        Surface s = hit.surface;
        Material m = frame->materials[s.material];
        float3 at = metAt(path, hit, event == 0);
        bool medium = (m.flags & MATERIAL_MEDIUM) != 0;
        bool mirror = (m.flags & MATERIAL_MIRROR) != 0;
        bool through = !medium && !mirror && passes(m, s);
        Gloss gloss = glossAt(m, s, step * s.texelSpread);
        bool mirrors = medium || mirror || ((!through || (m.flags & MATERIAL_ALPHA) != 0) && polished(gloss));
        if (mirrors)
        {
            float3 back = reflect(path.along, mirror ? s.flat : s.normal);
            if (dot(back, s.flat) <= 0 || !sees(path, at))
                return;
            StopsByChance onward = { random };
            if (trace(outOf(at, s.flat), back, 0, LAYER_WORLD | LAYER_OWN, 0, onward).any)
                causticsMirror(slot);
            return;
        }
        if (!through)
            return;
        path.from = outOf(at, -s.flat);
    }
}

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    CausticWork* work = frame->caustics.work;
    uint sent = work.sent;
    // The paths, as many from each tile, in a square; then those that only look, over an eighth of the tiles in turn
    uint across = max(uint(sqrt(float(max(frame->caustics.paths / max(sent, 1), 16)))), 1);
    uint each = across * across;
    uint paths = sent * each;
    uint looks = thrown() ? CAUSTIC_LOOKS : 0;
    uint threads = work.cast.x * 64;
    float3x3 axes = tileAxes();
    float2 eye = onTiles(axes, frame->eye.position);
    for (uint g = id.x; g < paths + looks; g += threads)
    {
        if (g < paths)
            cast(frame->caustics.list[g / each], g % each, across, eye, axes);
        else
        {
            uint k = g - paths;
            uint looked = CAUSTIC_LOOKS_ACROSS * CAUSTIC_LOOKS_ACROSS;
            uint slot = k / looked * CAUSTIC_LOOKS_EVERY + frame->caustics.round % CAUSTIC_LOOKS_EVERY;
            look(slot, k % looked, eye, axes);
        }
    }
}
