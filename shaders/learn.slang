// Looks at the light on one patch of the scene, and remembers.
import scene;
import spectral;
import random;
import surface;
import rays;
import cells;
import relief;
import caustic_cells;

// And for what comes from lamps that move, so many
static const float SHORT = 8;
// The most looks what comes over other surfaces is remembered for, as long as no light changes and nothing it comes from
// moves: so many that what is found there seldom, as sunlit spots or the sky through small windows, does not seem to come
// and go
static const float STEADY = 512;

// How bright a lamp could be anywhere on the patch, about.
float reachAround(Lit lit, uint which)
{
    Lamp* lamp = frame->lamps + which;
    Lit other = lit;
    // (towards it a little, so that one that only just does not shine on this spot counts too)
    float3 way = lamp.place - lit.place;
    if (dot(way, lit.flat) <= 0)
        return 0;
    other.normal = normalize(lit.normal + 0.3 * normalize(way));
    return lamp.usual * reach(other, Skin.matt(other.normal), lamp);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= frame->counts[0].items)
        return;
    uint cell = frame->cells.list[id.x];
    Spot spot = frame->cells.spots[cell];
    Known known = frame->cells.known[cell];
    bool isNew = known.count == 0;
    if (isNew)
    {
        known = {};
        known.anchor = spot.place;
    }
    Random random = Random(uint2(cell, 0), frame->number, 6);
    Lit lit;
    lit.place = spot.place;
    lit.flat = unpackDirection(spot.flat);
    lit.normal = unpackDirection(spot.normal);
    // (and the water it lies in: cells.slang's putSpot)
    lit.far = (spot.far & 1) != 0;
    lit.medium = spot.far >> 1;
    // (one that stands for water's depths learns what falls on its surface, as anything that lay there would)
    lit.depths = false;
    lit.dent = Dent.none();

    // Is there a wall between this spot and the ones before? Then the patch speaks for the side it knew first.
    float size = cellSize(lit.place);
    float3 apart = known.anchor - lit.place;
    float wide = length(apart);
    if (wide > 0.5)
    {
        float3 from = lit.start() + lit.flat * min(size * 0.1, 4);
        if (passage(from, apart / wide, wide, lit.far ? LAYER_FAR : LAYER_WORLD) < 0.5)
        {
            known.split = 256;
            lit.place = known.anchor;
        }
        else
            known.split = max(known.split - 1, 0);
    }

    // Which lamps are the brightest here
    uint* lamps = frame->cells.lamps + cell * LAMPS;
    uint* tests = frame->cells.tests + cell * LAMPS;
    float2* tallies = frame->cells.tallies + cell * LAMPS;
    float much[LAMPS];
    uint which[LAMPS];
    float2 tally[LAMPS];
    uint i;
    for (i = 0; i < LAMPS; i++)
    {
        uint word = isNew ? 0 : lamps[i];
        uint test = isNew ? 0 : tests[i];
        tests[i] = 0;
        which[i] = word & 0xffff;
        tally[i] = word == 0 ? 0 : tallies[i] + float2(test & 0xffff, test >> 16);
        if (tally[i].y > MEMORY)
            tally[i] *= MEMORY / tally[i].y;
        much[i] = word == 0 ? 0 : reachAround(lit, which[i] - 1);
    }
    uint gone = uint(known.count) * LOOKS; // through so many it went already
    bool goes = known.count < MEMORY && gone < frame->lampsFixed;
    uint looks = goes ? min(LOOKS, frame->lampsFixed - gone) : min(4, frame->lampsFixed);
    uint told = isNew ? 0 : frame->cells.gists[cell].told;
    // (which of them brings least is found again only when one changed, and whether one is known already only where it
    // would take a place: a new patch looks at hundreds of lamps)
    uint least = 0;
    for (i = 0; i < LAMPS; i++)
        if (much[i] < much[least])
            least = i;
    for (uint look = 0; look < looks + (told != 0 ? 1 : 0); look++)
    {
        uint other = look == looks ? told - 1
            : goes ? gone + look : min(uint(random.next() * frame->lampsFixed), frame->lampsFixed - 1);
        float here = reachAround(lit, other);
        // (a little better is not worth forgetting what is known of the other)
        if (!(here > much[least] * 1.2))
            continue;
        bool knows = false;
        for (i = 0; i < LAMPS; i++)
            knows = knows || which[i] == other + 1;
        if (knows)
            continue;
        much[least] = here;
        which[least] = other + 1;
        tally[least] = 0;
        least = 0;
        for (i = 0; i < LAMPS; i++)
            if (much[i] < much[least])
                least = i;
    }

    // Looks for some of them: those that matter most and are known least
    uint rays = isNew ? 4 : 1;
    for (uint ray = 0; ray < rays; ray++)
    {
        float sum = 0;
        uint picked = NONE;
        for (i = 0; i < LAMPS; i++)
        {
            float w = much[i] / (1 + tally[i].y);
            sum += w;
            if (w > 0 && random.next() * sum < w)
                picked = i;
        }
        if (picked == NONE)
            break;
        float through = 0;
        lampOn(lit, which[picked] - 1, random, through);
        tally[picked] += float2(through, 1);
    }
    float2 allTests = 0;
    for (i = 0; i < LAMPS; i++)
        allTests += tally[i];
    float usual = allTests.x / max(allTests.y, 1);

    // Direct mode needs the lamp sampling table but no indirect light
    // estimate. Leave the gist unready so reflections shade the actual hit.
    if ((frame->flags & FRAME_DIRECT_ONLY) != 0)
    {
        uint stored = 0;
        for (i = 0; i < LAMPS; i++)
        {
            if (which[i] == 0)
                continue;
            float fraction = tally[i].y > 0 ? tally[i].x / tally[i].y : 1;
            lamps[stored] = which[i] | uint(round(fraction * 65535)) << 16;
            tallies[stored++] = tally[i];
        }
        for (; stored < LAMPS; stored++)
            lamps[stored] = 0;
        known.count = min(known.count + 1, MEMORY);
        known.outdoor = frame->outdoor;
        frame->cells.known[cell] = known;
        frame->cells.gists[cell].told = 0;
        return;
    }

    // What they bring
    Skin skin = Skin.matt(lit.normal);
    Bands direct = Bands(0);
    float mixed = 0, change = 0;
    float3 aims = 0; // which way that comes from, the brighter the more
    float straight = 0;
    uint at = 0;
    for (i = 0; i < LAMPS; i++)
    {
        if (which[i] == 0)
            continue;
        float often = tally[i].y > 0 ? tally[i].x / tally[i].y : usual;
        Lamp lamp = frame->lamps[which[i] - 1];
        change += lamp.fading * reach(lit, skin, frame->lamps + (which[i] - 1)) * PI * often;
        Arriving a = arriving(lit, lamp, lamp.place);
        Bands light = a.light;
        // (and what the water it lies in takes of that on the way to it. Not yet: from a lamp in water to a patch that
        // is not in it, nor through water in between, as through a tank's glass. Must be made universal: what water
        // stands between the patch and each lamp, known as `often` is)
        if (lit.medium != 0 && light.most() > 0)
        {
            float until = max(a.distance - lamp.holder, 0);
            light = light * waterOn(lit.start(), a.along, until, lit.layers()).kept(until);
        }
        direct = direct + light * often;
        float bright = light.brightness() * often;
        mixed += bright * (1 - often);
        aims += bright * normalize(lamp.place - lit.place);
        straight += bright;
        lamps[at] = which[i] | uint(round((tally[i].y > 0 ? often : 1) * 65535)) << 16;
        tallies[at] = tally[i];
        at++;
    }
    for (; at < LAMPS; at++)
        lamps[at] = 0;

    // What water and clear solids bent to it, or mirrors turned, all over the patch, where that is known
    bool caustic = (frame->flags & FRAME_CAUSTICS) != 0 && !lit.far;
    bool kept = false;
    Bands bent = caustic ? causticOver(lit.place, lit.flat, size, FROM_SUN, kept) : Bands(0);
    float upright = dot(frame->sunTowards, lit.normal);
    bool straightOnly = false;
    if (upright > 0 && dot(frame->sunTowards, lit.flat) > 0 && frame->sun.most() > 0)
    {
        float3 from = lit.start();
        Wet wet;
        float through = lit.far ? passage(from, frame->sunTowards, 1e7, LAYER_FAR, wet)
            : sunlightPassage(from, frame->sunTowards, lit.layers(), wet);
        // How often the sun gets there is remembered; what water on the way takes of it, by this ray, as one that gets
        // there has it: so where this one stopped in the water, that way is looked for apart. (Not yet: for a patch out
        // of water that the sun gets to through some, where this one stopped before that water. Must be made universal)
        if (lit.medium != 0 && through <= 0)
            wet = waterOn(from, frame->sunTowards, 1e7, lit.layers());
        known.suns = min(known.suns + 1, MEMORY);
        known.sun += (through - known.sun) / known.suns;
        Bands light = frame->sun * wet.kept(1e7) * upright;
        // (where water or a clear solid on the way bends it, it is one or the other, as rays.slang's sunOn has it: what
        // shaders/caustics.slang's paths brought, below, once they cover the place and that is known, else this alone
        // where it still comes from the sun. Paths are sent where the eye looks, not for patches)
        if (caustic && wet.medium != 0)
        {
            Material m = frame->materials[wet.medium - 1];
            float far = max(wet.leaves < 1e30 ? wet.leaves : 0, wet.enters);
            bool solid = (m.flags & MATERIAL_SOLID) != 0;
            if (causticsCover(lit.place, far, causticAside(mediumEta(m), solid), false) && kept)
                light = Bands(0);
            else if (wet.straight(from, frame->sunTowards, lit.layers(), frame->sunTowards, frame->sunRadius,
                mediumEta(m)))
                straightOnly = true;
            else
                light = Bands(0);
        }
        direct = direct + light * known.sun;
        float bright = light.brightness() * known.sun;
        change += bright * frame->sunFading;
        mixed += bright * (1 - known.sun);
        aims += bright * frame->sunTowards;
        straight += bright;
    }
    if (kept && !straightOnly)
    {
        float bright = bent.brightness();
        direct = direct + bent;
        aims += bright * lit.normal;
        straight += bright;
    }
    // And what water and clear solids bent of lamps' light to it, or mirrors turned, where that is known: what comes
    // straight of that is not counted above, as lampOn has it
    bool lampsKept = false;
    Bands fromLamps = caustic ? causticOver(lit.place, lit.flat, size, FROM_LAMPS, lampsKept) : Bands(0);
    if (lampsKept)
    {
        float bright = fromLamps.brightness();
        direct = direct + fromLamps;
        aims += bright * lit.normal;
        straight += bright;
    }

    // And all the rest: one lamp of those it does not know, for all of them, and what comes over other surfaces
    Bands rest = Bands(0);
    Given given = {};
    if (frame->lampsFixed > LAMPS)
    {
        uint other = min(uint(random.next() * frame->lampsFixed), frame->lampsFixed - 1);
        for (i = 0; i < LAMPS; i++)
            if (which[i] == other + 1)
                other = NONE;
        float through;
        if (other != NONE && reach(lit, skin, frame->lamps + other) > 0)
            rest = lampOn(lit, other, random, through) * frame->lampsFixed;
    }
    Way way = Way.on(lit, above(leaving(lit.normal, random.both()), lit.flat));
    way.within = lit.medium;
    way.follows = true;
    Lit there;
    Bands even, clear;
    Gloss gloss;
    if (way.next(NoGlints(), random, there, even, clear, gloss))
    {
        // (light that comes over something that moves, or was not there a frame ago, is soon another: what was found
        // before is to count for little soon)
        if (frame->instances[there.which.x].parts[there.which.y].shift == NOT_SEEN
            || (way.met && any(abs(way.places.now - way.places.before) > 0.01)))
            known.count = min(known.count, 2 * MEMORY);
        there.dent = Dent.none();
        given = giving(there, -way.along, gloss, even, clear * PI, distance(there.place, lit.place), false, false, 0,
            random);
        rest = rest + given.all + given.moving * -1;
    }
    rest = rest + way.found * PI;

    // Each look counts for as much as how many came before it, and one more: what came over other surfaces was found by
    // what they knew then, and where light goes round many times they knew too little at first. (Weighed alike, the
    // first looks hold the patch back for long: what it lacks falls only as the count to the power of what light loses
    // going round once. So weighed, to twice that power, while what the looks' chance adds to it is a third more in its
    // square. Once the count is twice STEADY, the newest counts for 1/STEADY of it, as when all counted alike; after a
    // move, for 1/MEMORY)
    known.count = min(known.count + 1, 2 * STEADY - 1);
    // Where the light outside is another than when this patch last learnt, as much of what it found is gone as that
    // light is less than the other, the brighter, of the two: so a sunset or a jump to night is not lit by the day for
    // long after. It goes on from there as if it had been looked at so few times that each look counts for that much
    float outdoorLost = outdoorGone(known.outdoor);
    if (outdoorLost > 0)
    {
        known.outdoor = frame->outdoor;
        known.count = min(known.count, max(2 / outdoorLost - 1, 1));
    }
    // Where a light just changed, what was found before soon counts for nothing. That news goes from patch to patch, and
    // gets old on the way
    float trend = 0.98 * given.change / max(rest.brightness() + given.moving.brightness(), 1e-9);
    known.trend += (saturate(trend) - known.trend) * 0.5;
    if (known.trend < 0.001)
        known.trend = 0;
    float share = max(2 / (known.count + 1), known.trend);
    known.rest = known.rest + (rest + known.rest * -1) * share;
    known.moving = known.moving + (given.moving + known.moving * -1) * max(1 / known.count, 1 / SHORT);
    // (what nobody could see any more)
    if (known.moving.most() < 1e-5 / frame->exposure)
        known.moving = Bands(0);
    Gist gist;
    // (one is taken off the other above, and light is never less than none)
    known.rest = (known.rest + known.moving).there() + known.moving * -1;
    Bands over = known.rest + known.moving;
    frame->cells.known[cell] = known;
    gist.all = direct + over;
    gist.rest = pack(over, random.next());
    gist.moving = pack(known.moving, random.next());
    gist.trend = saturate((change + over.brightness() * known.trend)
        / max(max(gist.all.brightness(), change + over.brightness()), 1e-9));
    gist.flags = GIST_READY | (known.split > 0 ? GIST_SPLIT : 0)
        | (mixed > 0.05 * gist.all.brightness() ? GIST_MIXED : 0)
        | uint(round(saturate(length(aims) / max(straight, 1e-20)) * 65535)) << 16;
    gist.towards = packDirection(straight > 0 ? aims : lit.normal);
    gist.told = 0;
    frame->cells.gists[cell] = gist;
}
