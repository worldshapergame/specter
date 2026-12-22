// Sends paths of light from the sun through what bends it or mirrors it, and lays down the light of each where it comes
// to a surface that takes it (shaders/caustic_cells.slang). Paths begin on the plane that faces the sun, in the tiles
// that are sent paths in this frame (shaders/caustics_plan.slang): in a grid over each square of them under which
// something bent or mirrored the sun's light of late, one over each other square. Each carries the light that falls on
// its share of the square, and two neighbours as far from it as the next paths are, for where they go too: so where it
// comes to, it brings its light to as much of the surface as lies between those, however the faces on the way spread or
// gathered it (Igehy, "Tracing ray differentials", 1999: here by the neighbours themselves, on the plane of each face
// it meets; Schjoth and others, "Photon differentials", 2007). The sun's disc is not one place on it for each path: it
// widens that by as much as the disc is wide, seen from where the path was turned, so its soft edges come out without
// noise. A path that went straight to where it comes to lays nothing down: the sun's own rays have that light.
//
// Where what is in the sun mirrors it, nothing asks for paths: the light goes to some other place. So a few paths over
// all tiles around the eye only look whether there is something under them that mirrors the sun onto something else;
// those tiles are sent paths of their own for a while, and paths sent from them that mirror light keep that up.
//
// The lamps shaders/caustics_plan.slang picks send paths from their bulbs the same way, over tiles of the ways they
// shine to: each square of those as much of all ways as the others (an equal-area map of the cone they shine into, or
// of all round), so each path carries the light the lamp sends into its share of them. Their neighbours begin in the
// same place, on ways as far apart as the next paths'; the bulb widens what they bring as much as it is wide, seen from
// where they were first turned.
import scene;
import spectral;
import random;
import surface;
import optics;
import rays;
import caustic_cells;

// Specialize the transport loop at compile time. Only shadow visibility can need
// geometry in the screen kernel. Transport still follows the visible layers.
#ifdef CAMERA_CAUSTICS
static const bool CAMERA_PATH = true;
#else
static const bool CAMERA_PATH = false;
#endif

// Paths begin so many metres towards the sun from the plane through the eye: beyond all that a scene has. (So far off,
// where a path gets to by its distance is some hundredths of a unit out: where it first meets something is found from
// the corners of what it met, `metAt`.)
static const float BEGIN = 4000;
// A path goes on past so many faces; past that, by chance, as likely as what it brings is still near what it brought
// (and as much more when it does), up to EVENTS_MOST faces. Those that only look stop after EVENTS.
static const uint EVENTS = 12;
static const uint EVENTS_MOST = 32;
// What something gives back as a mirror goes on as a path of its own so many times over, one from another.
static const uint FORKS = 3;
// Its light is laid down over so many patches across at most; over more than that, in so many places by chance (a
// lamp's, on wider patches: LAMP_BROAD).
static const uint FOOTPRINT_MOST = 8;
// What is polished smoother than this throws the sun's light sharp enough that the squares it lies under are sent many
// paths; what is rougher, as far as POLISHED, throws it so wide that one path a square finds it well enough.
static const float SHARP_POLISH = 0.15;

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
    float2 off;    // and how far from it the middle of its share is, in those: where it began within that, less half
    float3 tu, tv; // and how their ways go apart from its own
    float wide;    // half the angle the light it stands for comes from, all over the sun's disc or a lamp's bulb, and
                   // more for what the rough gave back
    float rough;   // of that, what the rough gave back
    float spread;  // how far aside that spread it, since it was first turned
    float3 su, sv; // where light from the edge of the sun's disc (or the bulb) comes, from it, one way and the other,
                   // of what came through where it was first turned (Schjøth's photon differentials, of the light's
                   // source): so that what a lens gathers sharp, behind another one, stays sharp
    float3 bu, bv; // and how their ways go apart from its own
    uint seedPixel; // Screen-space source surface, plus one, until the first hit.
    uint slot;     // the tile it was sent from
    uint square;   // and the square of it
    bool marked;   // that square is said to have something under it that turns the sun's light
    uint inside;   // what it goes through, if not 0: the material, 1 more
    Parting parting; // which of its wavelengths it carries, as they part in what bends them unlike each other
    bool turned;   // something bent or mirrored it, so that the sun's own rays do not have its light where it comes to
    bool mirrored; // something mirrored it
    bool checked;  // how much of the sun gets to where it was first turned is counted, as a shadow ray from there finds
    bool moving;   // something it met moved
    uint origin;   // FROM_SUN or FROM_LAMPS
    bool lays;     // its light is laid down: not for a lamp that only began to send paths, before its light is trusted
    float3 bulb;   // for a lamp: the middle of its bulb
    float radius;  // and how wide that is, half of it
    float holder;  // nothing this near the bulb stops its light
    float went;    // how far it went before it was first turned
    bool explores; // one of the few sent over a square nothing turned the light under of late
    float began;   // the most it brought of any wavelength where it began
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

// Lays a path's light down where it came `along` to a surface, on patches of one size: over as much of the surface as
// its share of it there is, between its neighbours `du` and `dv` from it, and as far aside as light from all over the
// sun came (`spread`). That is laid in parts over the share, about one a patch; one less than a patch wide on the four
// patches around it. Of a lamp's, whether some of it fell on a patch the eye looked at of late.
bool layAt(float3 at, float3 flat, float3 along, Bands flux, float3 du, float3 dv, float3 su, float3 sv, float spread,
    uint size, bool moving, bool dense, uint origin, inout Random random)
{
    uint level = size;
    float width = cellWidth(level);
    float3 steep = abs(flat);
    uint axis = steep.x > steep.y && steep.x > steep.z ? 0 : steep.y > steep.z ? 1 : 2;
    uint u = axis == 0 ? 1 : 0, v = axis == 2 ? 1 : 2;
    // (the disc across the way it came, where that meets the surface)
    float3x3 aside = around(along);
    float facing = min(dot(along, flat), -1e-3);
    float3 e = (aside[0] - along * (dot(aside[0], flat) / facing)) * spread;
    float3 f = (aside[1] - along * (dot(aside[1], flat) / facing)) * spread;
    float2 a = float2(du[u], du[v]), b = float2(dv[u], dv[v]), c = float2(e[u], e[v]), d = float2(f[u], f[v]);
    float2 g = float2(su[u], su[v]), h = float2(sv[u], sv[v]);
    // How it spreads, in patches: a twelfth of the square of each side of the share, a quarter of that of the disc's
    // radius each way, of the source's and of the rough's
    float3 spreads = (float3(a.x * a.x + b.x * b.x, a.x * a.y + b.x * b.y, a.y * a.y + b.y * b.y) / 12
        + float3(c.x * c.x + d.x * d.x, c.x * c.y + d.x * d.y, c.y * c.y + d.y * d.y) / 4
        + float3(g.x * g.x + h.x * h.x, g.x * g.y + h.x * h.y, g.y * g.y + h.y * h.y) / 4) / (width * width);
    float middle = (spreads.x + spreads.z) / 2;
    float apart = sqrt(max((spreads.x - spreads.z) * (spreads.x - spreads.z) / 4 + spreads.y * spreads.y, 0));
    float2 half = sqrt(3 * float2(middle + apart, max(middle - apart, 0)));
    uint widest = FOOTPRINT_MOST;
    // (a lamp's that falls wider than that, on the wider patches read too, where it lies smooth; not for the slow way,
    // where all frames count alike and light laid by chance comes out right)
    if (origin == FROM_LAMPS && frame->caustics.truth == 0 && any(2 * half > widest))
    {
        float by = exp2(float(LAMP_BROAD));
        level += LAMP_BROAD;
        width *= by;
        spreads *= 1 / (by * by);
    }
    // Over the share itself: the four-sided piece of the surface between its neighbours, `a` and `b` across, which the
    // shares of all paths fill without a gap or one laid over another, however slanted it lies to the patches; and from
    // each place in it as far aside as the sun's disc (`c`, `d`) and the source (`g`, `h`) spread it, each a disc. (Over a
    // box as wide as the share each way, along the ways it spreads most and least, shares slanted to each other would
    // leave gaps between them and lie over each other along their sides: a grid of dark specks and bright seams as wide
    // apart as the paths, where many are needed for a few.) In parts about a patch apart over all that: as many across
    // as it is wide, the discs' widths taken as their spreads add, as those of things that fall by chance.
    float2 sides = float2(dot(a, a), dot(b, b));
    float blurs = max(dot(c, c), dot(d, d)) + max(dot(g, g), dot(h, h));
    uint2 count = uint2(clamp(ceil(sqrt((sides + 3 * blurs) / (width * width))), 1, widest));
    // (one smaller than a patch, over the patches it falls on: no wider than it is, as far as patches go)
    if (all(count == 1))
    {
        float2 box = clamp(sqrt(3 * spreads.xz), 0.02, 0.5);
        return causticLay(at, flat, flux, level, false, box, moving, dense, origin, random);
    }
    bool seen = false;
    Bands each = flux * (1 / float(count.x * count.y));
    for (uint k = 0; k < count.x * count.y; k++)
    {
        // (each anywhere in its own part, anew each time: in the middles of them, the parts of all paths would lie in
        // grids that the grid of patches beats against, and show as a grid)
        float2 part = (float2(k % count.x, k / count.x) + random.both()) / float2(count) - 0.5;
        float2 sun = onDisc(random.both()), source = onDisc(random.both());
        float2 off = a * part.x + b * part.y + c * sun.x + d * sun.y + g * source.x + h * source.y;
        float3 place = at;
        place[u] += off.x;
        place[v] += off.y;
        place[axis] -= (flat[u] * off.x + flat[v] * off.y) / flat[axis];
        seen = causticLay(place, flat, each, level, true, moving, dense, origin, random) || seen;
    }
    return seen;
}

// The same, in the size of patches there is for where it came to, and near where they get twice as wide, in both. Where
// it was mirrored, or bent onto what the eye looked at of late, the tile it came from goes on being sent paths.
void lay(float3 at, float3 flat, Path path, inout Random random)
{
    // (where a lamp's paths come, patches of its light are made, even while what they bring is not laid down yet)
    if (path.origin == FROM_LAMPS)
    {
        uint near = lampsLitSlot(at);
        if (frame->caustics.lampsLit[near] != frame->number)
            frame->caustics.lampsLit[near] = frame->number;
    }
    if (!path.lays)
        return;
    float level = cellLevel(at);
    uint size = uint(level);
    float rest = level - size;
    uint origin = path.origin;
    bool dense = !path.explores;
    // (its light is laid over its share as that came here, round the middle of that, not round where it began within
    // it: or a path that stands for a wide share, begun aside, would lay some of it beyond, on its neighbours' share)
    at += path.du * path.off.x + path.dv * path.off.y;
    bool seen = layAt(at, flat, path.along, path.flux, path.du, path.dv, path.su, path.sv, path.spread, size, path.moving,
        dense, origin, random);
    if (rest > 1 - CELL_BOTH)
        seen = layAt(at, flat, path.along, path.flux, path.du, path.dv, path.su, path.sv, path.spread, size + 1,
            path.moving, dense, origin, random) || seen;
    else if (rest < CELL_BOTH && size > 0)
        seen = layAt(at, flat, path.along, path.flux, path.du, path.dv, path.su, path.sv, path.spread, size - 1,
            path.moving, dense, origin, random) || seen;
    // A stationary optical path is worth retaining even before its receiver
    // enters the view. Moving paths keep the footprint test for fast expiry.
    if (!CAMERA_PATH && origin == FROM_LAMPS && (seen || (path.turned && !path.moving)))
        causticsMark(path.slot, path.square);
    // (counted for tests, a wave at a time)
    uint laid = WaveActiveCountBits(true);
    if (WaveIsFirstLane())
        InterlockedAdd(frame->caustics.work->laid, laid);
    uint slot, square;
    // Both kernels must mark receivers. causticAt checks lit and
    // landedOfLate even when the camera supplied the launch points.
    if (origin == FROM_SUN && squareOf(at, slot, square))
    {
        if (frame->caustics.tiles[slot].lit != frame->number)
            frame->caustics.tiles[slot].lit = frame->number;
        causticsLanded(slot, square);
    }
    // (nothing asks for the light a face bent where it falls, unless its way to the sun goes through that face: what a
    // prism or a lens throws aside, as what a mirror does)
    // Keep a sun tile active on an actual landing, even when nobody has
    // requested the receiver yet. Lamp tiles have a different address space.
    if (!CAMERA_PATH && origin == FROM_SUN && path.turned)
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
    float sky;
    if (path.origin == FROM_LAMPS)
    {
        float3 way = path.bulb - before;
        float away = max(length(way), 1e-6);
        sky = passage(before, way / away, max(away - path.holder, 0), LAYER_WORLD | LAYER_OWN);
    }
    else
        sky = passageOfSky(before, path.sun, LAYER_WORLD | LAYER_OWN);
    path.flux = path.flux * sky;
    path.checked = true;
    return sky > 0;
}

// The normal of a surface `off` from where a path met it, on it, as it changes between there and where its neighbours
// `du` and `dv` met it (`normalU`, `normalV`): no further out than twice as far as they are.
float3 normalNear(float3 normal, float3 normalU, float3 normalV, float3 du, float3 dv, float3 off)
{
    float uu = dot(du, du), uv = dot(du, dv), vv = dot(dv, dv);
    float det = uu * vv - uv * uv;
    if (!(det > 1e-6 * uu * vv) || all(off == 0))
        return normal;
    float ou = dot(off, du), ov = dot(off, dv);
    float a = clamp((ou * vv - ov * uv) / det, -2, 2), b = clamp((ov * uu - ou * uv) / det, -2, 2);
    return normalize(normal + (normalU - normal) * a + (normalV - normal) * b);
}

// A path that came to `at` mirrored there by tiny mirrors about `normal` that lean as much as `lean` says, and its
// neighbours by the normals where they meet it. It goes on the way they give it back on the whole; that they lean this
// way and that spreads it about twice as far aside as they lean. (How much of its light goes on is the caller's)
Path glancedOff(Path path, float3 at, float3 flat, float3 normal, float lean, float3 normalU, float3 normalV)
{
    Path on = path;
    float3 was = path.along;
    on.along = above(reflect(was, normal), flat);
    on.tu = reflect(normalize(was + path.tu), normalU) - on.along;
    on.tv = reflect(normalize(was + path.tv), normalV) - on.along;
    float3 normalS = normalNear(normal, normalU, normalV, path.du, path.dv, path.su);
    float3 normalT = normalNear(normal, normalU, normalV, path.du, path.dv, path.sv);
    on.bu = reflect(normalize(was + path.bu), normalS) - on.along;
    on.bv = reflect(normalize(was + path.bv), normalT) - on.along;
    on.wide += 2 * lean;
    on.rough += 2 * lean;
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
    for (uint event = 0; event < EVENTS_MOST; event++)
    {
        if (event >= EVENTS)
        {
            float keeps = saturate(path.flux.most() / max(path.began, 1e-30));
            if (random.next() >= keeps)
                return forked;
            path.flux = path.flux * (1 / keeps);
        }
        StopsByChance passing = { random };
        Hit hit;
        if (CAMERA_PATH && path.seedPixel != 0)
        {
            uint index = path.seedPixel - 1;
            uint* record = visibleAt(index >> 1, index & 1);
            hit = visibleSurface(record, path.from, 0, (index & 1) != 0);
            path.seedPixel = 0;
        }
        else if (CAMERA_PATH)
            hit = screenHit(path.from, path.along, 0, 1e7, 10);
        else
            hit = trace(path.from, path.along, 0, LAYER_WORLD | LAYER_OWN, 0, passing);
        random = passing.random;
        if (!hit.any)
            return forked;
        Surface s = hit.surface;
        Material m = frame->materials[s.material];
        // Camera seeds already start at the measured intersection. Only
        // distant world launches need to recover it from the vertices.
        float3 at = metAt(path, hit, !CAMERA_PATH && event == 0 && !path.turned);
        if (!path.turned)
            path.went += hit.distance;
        float facing = min(dot(path.along, s.flat), -1e-3);
        path.du += path.tu * hit.distance;
        path.dv += path.tv * hit.distance;
        if (path.turned)
        {
            path.spread += path.rough * hit.distance;
            path.su += path.bu * hit.distance;
            path.sv += path.bv * hit.distance;
            path.su -= path.along * (dot(path.su, s.flat) / facing);
            path.sv -= path.along * (dot(path.sv, s.flat) / facing);
        }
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
        // What does what to it: a medium's face bends it, a mirror gives it back, a pane gives back some the first time
        // a path meets one, and so does what is polished, all of it for bare metal (the rest the sun's own rays have)
        Gloss gloss = {};
        if (medium)
            gloss = faceOfMedium(m, s);
        else if (!mirror && thrown() && (!through || (forks && !forked)))
            gloss = glossAt(m, s, wide);
        bool pane = through && (m.flags & MATERIAL_ALPHA) != 0 && gloss.reflects > 0 && gloss.rough < POLISHED
            && forks && !forked && thrown();
        // (what polish rougher than a lamp's bulb is wide, seen from there, gives back of its light is a soft sheen that
        // the light cache brings to all it falls on, as shaders/learn.slang has each surface give back what it mirrors of
        // the lamps: paths would bring it twice, and lay it in specks. Smoother polish shows the bulb itself, which the
        // cache finds too seldom: paths bring that)
        float bulb = path.turned ? path.wide : path.radius / max(path.went, path.radius);
        bool polish = !medium && !mirror && !through && polished(gloss) && thrown()
            && (path.origin != FROM_LAMPS || gloss.rough < bulb);
        // Light that was turned falls on all that it meets; and what is polished gives back as much of it on, however
        // often that happens on its way (as from walls of a pipe that shine)
        if (!medium && !mirror && !through && path.turned)
        {
            lay(at, s.flat, path, random);
            if (!polish)
                return forked;
        }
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
        // (from here on, light from all over the sun's disc, or a lamp's bulb, comes as far aside as it is wide, seen
        // from here: all of it through here at first)
        if (!path.turned)
        {
            float edge = path.origin == FROM_LAMPS ? path.radius / max(path.went, path.radius) : frame->sunRadius;
            if (path.origin == FROM_LAMPS)
                path.wide = edge;
            float3x3 aside = around(path.along);
            path.su = 0;
            path.sv = 0;
            path.bu = aside[0] * edge;
            path.bv = aside[1] * edge;
        }
        // (a lamp's ways are all round it, most of them to where no one looks: those of its squares are marked where
        // their light lands where the eye looks, in `lay`)
        if (!CAMERA_PATH && !path.marked && path.origin != FROM_LAMPS && (!polish || gloss.rough < SHARP_POLISH))
        {
            path.marked = true;
            causticsMark(path.slot, path.square);
        }
        path.moving = path.moving || movedAt(hit);
        // Its normal there, with its bumps or waves over as much of them as the path stands for, as Way.follow has
        // them; and its neighbours'
        // (its wavelengths part as much as the light it stands for comes from all over: the sun's disc, a lamp's bulb,
        // and what something rough gave back; within that the light of one blurs as much)
        bool parts = medium && (frame->flags & FRAME_PARTS) != 0;
        float cone = 2 * path.wide;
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
            path.bu = reflect(normalize(was + path.bu), s.flat) - path.along;
            path.bv = reflect(normalize(was + path.bv), s.flat) - path.along;
            path.from = outOf(at, s.flat);
            path.flux = path.flux * SILVER;
            path.turned = true;
            path.mirrored = true;
            continue;
        }
        float upright = max(dot(normal, -was), 0.002);
        if (polish)
        {
            // Some of it may be metal, and the rest not: of each, as much as it gives back
            if (gloss.reflects <= 0)
                return forked;
            Bands sheen = Bands(1);
            if (gloss.metal > 0)
            {
                float metal = gloss.metal;
                gloss.metal = 1;
                Bands bare = asMetal(gloss, lifted(m, shownAt(m, s, wide).color, gloss.lifts), upright);
                sheen = Bands(1 - metal) + bare * metal;
                gloss.metal = 0;
            }
            Skin skin = Skin.of(normal, -was, gloss, 0, 1);
            path = glancedOff(path, at, s.flat, normal, skin.lean, normalU, normalV);
            path.flux = path.flux * sheen * givenBack(gloss, skin.upright);
            if (path.flux.most() <= 0)
                return forked;
            continue;
        }
        if (pane)
        {
            // Its far face gives back the same way as its near one
            Skin skin = Skin.of(normal, -was, gloss, 0, 1);
            other = glancedOff(path, at, s.flat, normal, skin.lean, normalU, normalV);
            other.flux = other.flux * givenBackByPane(gloss, skin.upright);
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
            Skin skin = Skin.of(normal, -was, gloss, 0, 1);
            other = glancedOff(path, at, s.flat, normal, skin.lean, normalU, normalV);
            other.flux = other.flux * givenBack(gloss, skin.upright);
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
            // (into what is slower, light from all over the disc comes nearer together, as much as its way bends)
            path.wide /= by;
            path.rough /= by;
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
        float3 normalS = normalNear(normal, normalU, normalV, path.du, path.dv, path.su);
        float3 normalT = normalNear(normal, normalU, normalV, path.du, path.dv, path.sv);
        path.bu = neighbourOn(normalize(was + path.bu), normalS, by, goes) - path.along;
        path.bv = neighbourOn(normalize(was + path.bv), normalT, by, goes) - path.along;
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

// A path from there, coming from the middle of the sun, standing for so much of the plane around it, in a square so
// `step` wide.
Path begin(uint slot, uint square, float2 on, float step, float3x3 axes)
{
    Path path;
    path.sun = frame->sunTowards;
    path.along = -path.sun;
    path.from = axes[0] * on.x + axes[1] * on.y + axes[2] * dot(frame->eye.position, axes[2])
        + path.sun * (BEGIN * frame->unitsPerMeter);
    // The sun's light on the path's share of the plane
    path.flux = frame->sun * (step * step * dot(path.sun, axes[2]));
    path.began = path.flux.most();
    path.du = axes[0] * step;
    path.dv = axes[1] * step;
    path.off = 0;
    path.tu = 0;
    path.tv = 0;
    path.spread = 0;
    path.wide = frame->sunRadius;
    path.rough = 0;
    path.su = 0;
    path.sv = 0;
    path.bu = 0;
    path.bv = 0;
    path.seedPixel = 0;
    path.slot = slot;
    path.square = square;
    path.marked = false;
    path.inside = 0;
    path.parting = Parting.all(path.along);
    path.turned = false;
    path.mirrored = false;
    path.checked = false;
    path.moving = false;
    path.origin = FROM_SUN;
    path.lays = true;
    path.bulb = 0;
    path.radius = 0;
    path.holder = 0;
    path.went = 0;
    path.explores = false;
    return path;
}

// Shirley and Chiu's map of the square from -1 to 1 each way onto the disc of radius 1, which keeps how large things are.
float2 concentric(float2 p)
{
    if (all(p == 0))
        return 0;
    bool wide = abs(p.x) > abs(p.y);
    float r = wide ? p.x : p.y;
    float angle = wide ? (PI / 4) * (p.y / p.x) : PI / 2 - (PI / 4) * (p.x / p.y);
    return r * float2(cos(angle), sin(angle));
}

// Clarberg's map of the same square onto all ways round, which keeps how much of them each part of it is.
float3 allRound(float2 p)
{
    float2 a = abs(p);
    float apart = 1 - (a.x + a.y);
    float r = 1 - abs(apart);
    float angle = (r == 0 ? 1 : (a.y - a.x) / r + 1) * (PI / 4);
    float z = (1 - r * r) * (apart < 0 ? -1 : 1);
    float across = r * sqrt(max(2 - r * r, 0));
    return float3((p.x < 0 ? -1 : 1) * cos(angle) * across, (p.y < 0 ? -1 : 1) * sin(angle) * across, z);
}

// The cosine of how far from the middle of where a lamp shines its light goes at most; -1: it shines all round.
float lampCone(Lamp lamp)
{
    if (lamp.throws != 0)
        return rsqrt(1 + 1 / max(dot(lamp.right, lamp.right), 1e-12) + 1 / max(dot(lamp.up, lamp.up), 1e-12));
    return lamp.power > 0 && lamp.outer > -0.999 ? lamp.outer : -1;
}

// The way a lamp shines to, at a place `uv` (each from 0 to 1) on the map of its ways: in its cone, if `cone` is more
// than -1, all round else.
float3 lampWay(Lamp lamp, float2 uv, float cone)
{
    float2 p = uv * 2 - 1;
    if (cone <= -1)
        return allRound(p);
    float2 q = concentric(p);
    float square = dot(q, q);
    float c = 1 - square * (1 - cone);
    float s = sqrt(max(1 - c * c, 0));
    float2 round = square > 0 ? q * rsqrt(square) : 0;
    float3x3 axes = around(lamp.along);
    return normalize(axes[0] * (round.x * s) + axes[1] * (round.y * s) + lamp.along * c);
}

// How much of a lamp's strength it sends that way, of each wavelength: as rays.slang's `arriving` has it.
Bands lampSends(Lamp lamp, float3 along)
{
    if (lamp.throws != 0)
    {
        float ahead = dot(along, lamp.along);
        float2 at = float2(dot(along, lamp.right), -dot(along, lamp.up)) / max(ahead, 1e-4);
        if (ahead <= 0 || any(abs(at) >= 1))
            return Bands(0);
        return surfaceBands(textures[NonUniformResourceIndex(lamp.picture)].SampleLevel(smooth, at * 0.5 + 0.5, 0).rgb);
    }
    if (lamp.power > 0)
    {
        float within = dot(along, lamp.along);
        return Bands(within > lamp.outer
            ? within * pow(saturate((within - lamp.outer) / max(lamp.inner - lamp.outer, 1e-4)), lamp.power) : 0);
    }
    return Bands(1);
}

// A path from the bulb of the lamp a tile of lamps' tiles is of, the `k`th of `across` times `across` in a grid over a
// square of the tile, shifted within its share as `shift` says: false where the lamp sends no light that way.
bool beginLamp(uint slot, uint square, uint k, uint across, float2 shift, out Path path)
{
    Path none = {};
    path = none;
    uint tile = slot - TILE_SLOTS;
    CausticLamp source = frame->caustics.sources[tile / LAMP_TILES];
    if (source.lamp == 0)
        return false;
    Lamp lamp = frame->lamps[source.lamp - 1];
    uint t = tile % LAMP_TILES;
    float places = float(LAMP_TILES_ACROSS * SQUARES_ACROSS * across);
    uint2 corner = uint2(t % LAMP_TILES_ACROSS, t / LAMP_TILES_ACROSS) * SQUARES_ACROSS
        + uint2(square % SQUARES_ACROSS, square / SQUARES_ACROSS);
    float2 uv = (float2(corner * across) + float2(k % across, k / across) + shift) / places;
    path.off = 0.5 - shift;
    float cone = lampCone(lamp);
    float3 along = lampWay(lamp, uv, cone);
    // The light it sends into the share of all ways a path stands for
    float share = (cone <= -1 ? 4 * PI : 2 * PI * (1 - cone)) / (places * places);
    path.flux = lamp.strength * lampSends(lamp, along) * share;
    path.parting = Parting.all(along);
    path.began = path.flux.most();
    if (path.began <= 0)
        return false;
    // (its neighbours: the next places on the map, or the ones before it at its edge)
    float step = 1 / places;
    float2 by = float2(uv.x + step > 1 ? -step : step, uv.y + step > 1 ? -step : step);
    path.tu = (lampWay(lamp, uv + float2(by.x, 0), cone) - along) * (by.x > 0 ? 1 : -1);
    path.tv = (lampWay(lamp, uv + float2(0, by.y), cone) - along) * (by.y > 0 ? 1 : -1);
    path.along = along;
    path.from = lamp.place + along * lamp.holder;
    path.sun = -along;
    path.slot = slot;
    path.square = square;
    path.origin = FROM_LAMPS;
    path.lays = source.since >= TRUSTED_AFTER;
    path.bulb = lamp.place;
    path.radius = lamp.radius;
    path.holder = lamp.holder;
    path.went = lamp.holder;
    return true;
}

// Where in its share of the plane the paths of a frame begin, the same for all of them, so that over frames they
// begin all over it evenly (Roberts' R2 sequence): of the frame `number`.
float2 shifted(uint number)
{
    return float2(uint2(number * 3242174889u, number * 2447445413u) >> 8) * exp2(-24);
}

// One path: the `k`th of the `across` times `across` in a grid over a square of a tile, kept in the list as `entry`
// (the tile's slot, times SQUARES, and the square); each shifted as much within its share of it as `shift` says; one of
// the few over a square nothing turned the light under of late if `explores`. And after it, what something on its way
// gave back of it, and what something gave back of that, FORKS times over.
void cast(uint entry, uint k, uint across, float2 shift, float2 eye, float3x3 axes, bool explores)
{
    uint slot = entry / SQUARES, square = entry % SQUARES;
    uint seed = frame->caustics.truth != 0 ? frame->summed : frame->number;
    // Keep a single transport loop for lamp and solar paths. Duplicating
    // follow() after inlining puts the same large ray query in four branches.
    Path path;
    Random random;
    if (slot >= TILE_SLOTS)
    {
        random = Random(uint2(k, Random.mix(entry)), seed, 23);
        if (!beginLamp(slot, square, k, across, shift, path))
            return;
        // (one of those sent in turn stands for the frames its square is not sent one in)
        if (explores && lampExploresInTurn(frame->caustics.sources[(slot - TILE_SLOTS) / LAMP_TILES]))
        {
            path.flux = path.flux * float(LAMP_EXPLORE_EVERY);
            path.began *= LAMP_EXPLORE_EVERY;
        }
    }
    else
    {
        int2 tile = frame->caustics.tiles[slot].at;
        uint level = slot / (TILES_ACROSS * TILES_ACROSS);
        // (the slow way sends the same paths again after each new beginning)
        random = Random(uint2(k, Random.mix(uint(tile.x) + Random.mix(uint(tile.y) + entry))), seed, 21);
        float width;
        float2 corner = squareAt(tile, level, square, width);
        float step = width / across;
        float2 on = corner + (float2(k % across, k / across) + shift) * step;
        if (tileLevel(on, eye) != level)
            return;
        path = begin(slot, square, on, step, axes);
        path.off = 0.5 - shift;
    }
    path.explores = explores;
    [loop]
    for (uint round = 0; round <= FORKS; round++)
    {
        Path other;
        if (!follow(path, round < FORKS, random, other))
            return;
        path = other;
    }
}

// One of the few paths that only look whether there is something under a tile that mirrors the sun's light onto
// something else, or bends it where nothing asks for it: onto a place whose own way to the sun goes through nothing that
// bends (shaders/rays.slang's sunOn asks only through such a face), as a prism throws its colours aside. They go on past
// what lets light by, and through what bends it, and end at anything else.
void look(uint slot, uint k, float2 eye, float3x3 axes)
{
    Random random = Random(uint2(k, slot), frame->number, 22);
    float2 on;
    float step;
    if (!startOf(slot, k, CAUSTIC_LOOKS_ACROSS, eye, random, on, step))
        return;
    uint level = slot / (TILES_ACROSS * TILES_ACROSS);
    float2 within = on / tileWidth(level) - float2(frame->caustics.tiles[slot].at);
    uint2 place = min(uint2(max(within, 0) * SQUARES_ACROSS), SQUARES_ACROSS - 1);
    uint square = place.y * SQUARES_ACROSS + place.x;
    Path path = begin(slot, square, on, step, axes);
    bool bentOn = false;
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
        // Where the sun first comes to what mirrors, whether what it gives back meets something; where what a clear
        // thing bent comes to something that takes it, whether the way to the sun from there goes through nothing that
        // bends
        bool mirroring = mirrors && !bentOn;
        bool landing = bentOn && !medium && !through;
        if (!mirroring && !landing && !medium)
        {
            if (!through)
                return;
            path.from = outOf(at, -s.flat);
            continue;
        }
        if (mirroring || landing)
        {
            float3 onward = landing ? frame->sunTowards : reflect(path.along, mirror ? s.flat : s.normal);
            if (mirroring && (dot(onward, s.flat) <= 0 || !sees(path, at)))
                return;
            StopsByChance next = { random };
            Hit met = trace(outOf(at, s.flat), onward, 0, LAYER_WORLD | LAYER_OWN, 0, next);
            random = next.random;
            bool found = landing ? !met.any || (frame->materials[met.surface.material].flags & MATERIAL_MEDIUM) == 0
                : met.any;
            if (found)
            {
                causticsMirror(slot);
                if (landing || medium || mirror || gloss.rough < SHARP_POLISH)
                    causticsMark(slot, square);
                return;
            }
            if (!medium)
                return;
        }
        // Through a clear thing's face, bent; or given back within it, where none gets out
        bool leaves = leavesMedium(m.flags, m.tintByAlpha, hit.triangle, s.flat, path.along);
        float by = leaves ? 1 / mediumEta(m) : mediumEta(m);
        float3 was = path.along;
        bool goes = bent(was, faceNormal(was, s.normal, s.flat, s.flat, by), by, path.along);
        path.from = outOf(at, goes ? -s.flat : s.flat);
        bentOn = true;
    }
}

// Sample the image of the optical surfaces, instead of the full emission
// spheres of the lamps and an unbounded solar plane. Convert the camera
// footprint to area on the surface and project it onto the incident beam.
// The same follow(), dispersion, differentials, forks and landing cache
// then trace the selected wavelength through the visible depth layers.
void castVisible(uint number)
{
    uint* record = visibleAt(number, 0);
    float depth = asfloat(record[0]);
    Material m = frame->materials[materialOf(record[3], record[4])];
    uint2 pixel = uint2(number % frame->size.x, number / frame->size.x);
    Random random = Random(pixel, frame->number, 23);
    // Spend a small user budget on the optical candidates, not on all
    // output pixels. The projected area below corrects for selection.
    float chance = min(1.0, float(frame->caustics.paths) / frame->caustics.work->squares);
    if (random.next() >= chance)
        return;
    // Either face can receive light. A light behind the glass illuminates
    // the back boundary first, including when we see the bottom of a lens.
    uint entry = 0;
    if ((m.flags & MATERIAL_MEDIUM) != 0 && depth < 0)
    {
        uint* rear = visibleAt(number, 1);
        if (asfloat(rear[0]) < 0 && rear[3] == record[3] && rear[4] == record[4]
            && turnedCopy(rear[5]) != turnedCopy(record[5]))
        {
            chance *= 0.5;
            if (random.next() < 0.5)
            {
                entry = 1;
                record = rear;
                depth = asfloat(record[0]);
            }
        }
    }
    float2 step = 2.0 / float2(frame->size);
    float2 uv = (pixel + 0.5 + frame->jitter) * step - 1;
    float3 ray = normalize(cameraRay(frame->eye, uv));
    float3 point = frame->state->eyeFrom + abs(depth) * ray;
    float3 normal = unpackDirection(record[1]) * (entry == 0 ? 1 : -1);
    float3 dx = normalize(cameraRay(frame->eye, uv + float2(step.x, 0))) - ray;
    float3 dy = normalize(cameraRay(frame->eye, uv + float2(0, step.y))) - ray;
    float area = length(cross(dx, dy)) * depth * depth / (max(0.035, abs(dot(ray, normal))) * chance);
    Path path = {};
    path.sun = frame->sunTowards;
    path.flux = frame->sun * max(0.0, dot(path.sun, normal));
    path.wide = frame->sunRadius;
    path.origin = FROM_SUN;
    float total = path.flux.brightness();
    // One light per footprint, chosen in proportion to incident light.
    [loop]
    for (uint i = 0; i < LAMP_SOURCES; ++i)
    {
        CausticLamp source = frame->caustics.sources[i];
        if (source.lamp == 0 || source.since < TRUSTED_AFTER)
            continue;
        Lamp lamp = frame->lamps[source.lamp - 1];
        float3 towards = lamp.place - point;
        // Reject light behind a face before evaluating any spectral bands.
        if (dot(towards, normal) <= 0)
            continue;
        float d = max(length(towards), 1e-4);
        towards /= d;
        float facing = dot(towards, normal);
        if (d <= lamp.holder || (lamp.power > 0 && lamp.throws == 0 && -dot(towards, lamp.along) <= lamp.outer))
            continue;
        Bands flux = lamp.strength * lampSends(lamp, -towards) * (facing / (d * d));
        float w = flux.brightness();
        total += w;
        if (w > 0 && random.next() * total < w)
        {
            path.origin = FROM_LAMPS;
            path.sun = towards;
            path.flux = flux;
            path.radius = lamp.radius;
            path.bulb = lamp.place;
            path.holder = lamp.holder;
            path.went = d;
            path.wide = lamp.radius / d;
        }
    }
    if (total <= 0)
        return;
    path.flux = path.flux * (area * total / max(path.flux.brightness(), 1e-25));
    path.began = path.flux.most();
    path.along = -path.sun;
    path.from = point;
    float3x3 axes = around(path.along);
    float projected = sqrt(area * max(dot(normal, path.sun), 0));
    path.du = axes[0] * projected;
    path.dv = axes[1] * projected;
    path.marked = true;
    path.lays = true;
    path.parting = Parting.all(path.along);
    path.seedPixel = 2 * number + entry + 1;
    [loop]
    for (uint round = 0; round <= FORKS; ++round)
    {
        Path other;
        if (!follow(path, round < FORKS, random, other))
            break;
        path = other;
    }
}

#ifndef CAMERA_CAUSTICS
[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    CausticWork* work = frame->caustics.work;
    // The squares sent many paths, each as many in a square grid, as many as there are to send but for one over each
    // other square; then those other squares; then those that only look, over an eighth of the tiles in turn
    uint many = work.squares, explored = work.explored;
    uint budget = frame->caustics.paths;
    uint left = max(budget > explored ? budget - explored : 0, budget / 2);
    uint most = frame->caustics.truth != 0 ? SQUARE_PATHS_MOST_SLOW : SQUARE_PATHS_MOST;
    uint across = many > 0 ? clamp(uint(sqrt(float(left) / float(many))), 1, most) : 1;
    uint each = across * across;
    uint paths = many * each;
    uint looks = thrown() ? CAUSTIC_LOOKS : 0;
    uint threads = work.cast.x * 64;
    float3x3 axes = tileAxes();
    float2 eye = onTiles(axes, frame->eye.position);
    uint seed = frame->caustics.truth != 0 ? frame->summed : frame->number;
    float2 shift = shifted(seed), other = shifted(seed + 0x9e37);
    uint last = ALL_TILE_SLOTS * SQUARES - 1;
    for (uint g = id.x; g < paths + explored + looks; g += threads)
    {
        if (g < paths + explored)
        {
            bool explore = g >= paths;
            uint index = explore ? last - (g - paths) : g / each;
            cast(frame->caustics.squares[index], explore ? 0 : g % each, explore ? 1 : across,
                explore ? other : shift, eye, axes, explore);
        }
        else
        {
            uint k = g - paths - explored;
            uint looked = CAUSTIC_LOOKS_ACROSS * CAUSTIC_LOOKS_ACROSS;
            uint slot = k / looked * CAUSTIC_LOOKS_EVERY + frame->caustics.round % CAUSTIC_LOOKS_EVERY;
            look(slot, k % looked, eye, axes);
        }
    }
}
#endif
