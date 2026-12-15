// Looks at the light on one patch of the scene, and remembers.
import scene;
import spectral;
import random;
import rays;
import cells;

// No more than so many looks count: what they found before that is forgotten bit by bit
static const float MEMORY = 64;
// And for what comes from lamps that move, so many
static const float SHORT = 8;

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
    return lamp.usual * reach(other, lamp);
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
    lit.far = spot.far != 0;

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
    uint looks = min(isNew ? 512 : 4, frame->lampsFixed);
    uint first = isNew && looks == frame->lampsFixed ? 0 : uint(random.next() * frame->lampsFixed);
    for (uint look = 0; look < looks; look++)
    {
        uint other = (isNew ? first + look : uint(random.next() * frame->lampsFixed)) % frame->lampsFixed;
        float here = reachAround(lit, other);
        uint least = 0;
        for (i = 0; i < LAMPS; i++)
        {
            if (which[i] == other + 1)
                here = 0;
            if (much[i] < much[least])
                least = i;
        }
        // (a little better is not worth forgetting what is known of the other)
        if (here > much[least] * 1.2)
        {
            much[least] = here;
            which[least] = other + 1;
            tally[least] = 0;
        }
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

    // What they bring
    Bands direct = Bands(0);
    float mixed = 0, change = 0;
    uint at = 0;
    for (i = 0; i < LAMPS; i++)
    {
        if (which[i] == 0)
            continue;
        float often = tally[i].y > 0 ? tally[i].x / tally[i].y : usual;
        Lamp lamp = frame->lamps[which[i] - 1];
        change += lamp.fading * reach(lit, frame->lamps + (which[i] - 1)) * often;
        Bands light = arriving(lit, lamp, lamp.place).light;
        direct = direct + light * often;
        mixed += light.brightness() * often * (1 - often);
        lamps[at] = which[i] | uint(round((tally[i].y > 0 ? often : 1) * 65535)) << 16;
        tallies[at] = tally[i];
        at++;
    }
    for (; at < LAMPS; at++)
        lamps[at] = 0;

    float upright = dot(frame->sunTowards, lit.normal);
    if (upright > 0 && dot(frame->sunTowards, lit.flat) > 0 && frame->sun.most() > 0)
    {
        float3 from = lit.start();
        float through = lit.far ? passage(from, frame->sunTowards, 1e7, LAYER_FAR)
            : passageOfSky(from, frame->sunTowards, lit.layers());
        known.suns = min(known.suns + 1, MEMORY);
        known.sun += (through - known.sun) / known.suns;
        Bands light = frame->sun * upright;
        direct = direct + light * known.sun;
        change += light.brightness() * known.sun * frame->sunFading;
        mixed += light.brightness() * known.sun * (1 - known.sun);
    }

    // And all the rest: one lamp of those it does not know, for all of them, and what comes over other surfaces
    Bands rest = Bands(0);
    Fall fall = {};
    if (frame->lampsFixed > LAMPS)
    {
        uint other = min(uint(random.next() * frame->lampsFixed), frame->lampsFixed - 1);
        for (i = 0; i < LAMPS; i++)
            if (which[i] == other + 1)
                other = NONE;
        float through;
        if (other != NONE && reach(lit, frame->lamps + other) > 0)
            rest = lampOn(lit, other, random, through) * frame->lampsFixed;
    }
    Way way;
    way.from = lit.start();
    way.along = leaving(lit.normal, random.both());
    way.spread = 0.2;
    way.layers = lit.far ? LAYER_FAR : LAYER_WORLD | LAYER_OPENING;
    way.own = LAYER_OWN;
    way.carried = Bands(1);
    way.found = Bands(0);
    if (dot(way.along, lit.flat) > 0)
    {
        Lit there;
        Bands color;
        if (way.next(random, there, color))
        {
            Bands carried = way.carried * color;
            fall = falling(there, distance(there.place, lit.place), random);
            fall.moving = carried * fall.moving;
            fall.change *= carried.brightness();
            rest = rest + carried * fall.all + fall.moving * -1;
        }
        rest = rest + way.found * PI;
    }

    // Where a light just changed, what was found before soon counts for nothing. That news goes from patch to patch, and
    // gets old on the way
    known.count = min(known.count + 1, MEMORY);
    float trend = 0.98 * fall.change / max(rest.brightness() + fall.moving.brightness(), 1e-9);
    known.trend += (saturate(trend) - known.trend) * 0.5;
    if (known.trend < 0.001)
        known.trend = 0;
    float share = max(1 / known.count, known.trend);
    known.rest = known.rest + (rest + known.rest * -1) * share;
    known.moving = known.moving + (fall.moving + known.moving * -1) * max(1 / known.count, 1 / SHORT);
    if (known.moving.most() < 1e-5)
        known.moving = Bands(0);
    frame->cells.known[cell] = known;

    Gist gist;
    Bands over = known.rest + known.moving;
    gist.all = direct + over;
    gist.rest = pack(over, random.next());
    gist.moving = pack(known.moving, random.next());
    gist.trend = saturate((change + over.brightness() * known.trend)
        / max(max(gist.all.brightness(), change + over.brightness()), 1e-9));
    gist.flags = GIST_READY | (known.split > 0 ? GIST_SPLIT : 0)
        | (mixed > 0.05 * gist.all.brightness() ? GIST_MIXED : 0);
    frame->cells.gists[cell] = gist;
}
