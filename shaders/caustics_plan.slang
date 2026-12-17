// Goes through the tiles that paths are sent from (shaders/caustic_cells.slang): makes each place hold the tile there
// is for it around the eye now, and says which tiles are sent paths in this frame, from what surfaces asked for and
// where something mirrors the sun; and keeps which of their squares the paths of the last frames found something under.
// One more group picks the lamps that send paths in this frame.
import scene;
import random;
import caustic_cells;

// A lamp turned, where its way turns further than this is the cosine of: half a degree.
static const float MOVED_TURN = 0.99996;

// Says that the tiles of the plane are to be sent paths that lie under a square of it: `at` of the tiles of `level`.
// Those of a coarser level where it lies beyond the tiles of its own; where it lies on finer ones, those under some
// places spread over it.
void send(uint level, int2 at, float2 eye)
{
    float width = tileWidth(level);
    uint under = tileLevel((float2(at) + 0.5) * width, eye);
    uint steps = under < level ? 4 : 1;
    for (uint k = 0; k < steps * steps; k++)
    {
        float2 on = (float2(at) + (float2(k % steps, k / steps) + 0.5) / steps) * width;
        uint there = steps == 1 ? under : tileLevel(on, eye);
        if (there >= TILE_LEVELS)
            continue;
        uint slot = tileSlot(there, int2(floor(on / tileWidth(there))));
        if (frame->caustics.send[slot] != frame->number)
            frame->caustics.send[slot] = frame->number;
    }
}

// Picks the lamps that send paths in this frame: those that bring the most light near the eye, the one the viewer holds
// before all. Each keeps its place in the list from frame to frame while it is picked, as one that moves does by the
// next place it is found in, so that what its tiles found is kept. The 64 threads of a group go through the lamps a
// share each, keeping the best of theirs; then the best of all of those are taken, one at a time.
groupshared float pickedWorth[64 * LAMP_SOURCES];
groupshared uint pickedLamp[64 * LAMP_SOURCES];
groupshared uint offered;
groupshared uint chosen[LAMP_SOURCES];

void pickLamps(uint lane)
{
    float meter = frame->unitsPerMeter;
    float3 eye = frame->eye.position;
    uint own = lane * LAMP_SOURCES;
    for (uint i = 0; i < LAMP_SOURCES; i++)
    {
        pickedLamp[own + i] = NONE;
        pickedWorth[own + i] = 0;
    }
    for (uint i = lane; i < frame->lampCount; i += 64)
    {
        Lamp lamp = frame->lamps[i];
        if (lamp.far != 0 || lamp.bright <= 0)
            continue;
        float3 way = lamp.place - eye;
        float w = lamp.carried != 0 ? 1e30 : lamp.bright / max(dot(way, way), meter * meter);
        if (w <= pickedWorth[own + LAMP_SOURCES - 1])
            continue;
        uint at = LAMP_SOURCES - 1;
        for (; at > 0 && pickedWorth[own + at - 1] < w; at--)
        {
            pickedWorth[own + at] = pickedWorth[own + at - 1];
            pickedLamp[own + at] = pickedLamp[own + at - 1];
        }
        pickedWorth[own + at] = w;
        pickedLamp[own + at] = i;
    }
    // The best of all, one at a time: each thread offers the best of its own not taken yet, and the best offer is taken
    // (by its worth, of which the last bits give way to which thread offers it: the first, where two are alike)
    uint head = 0;
    for (uint round = 0; round < LAMP_SOURCES; round++)
    {
        if (lane == 0)
            offered = 0;
        GroupMemoryBarrierWithGroupSync();
        bool has = head < LAMP_SOURCES && pickedLamp[own + head] != NONE;
        uint key = has ? max(asuint(pickedWorth[own + head]) & ~63u, 64u) | (63 - lane) : 0;
        if (has)
            InterlockedMax(offered, key);
        GroupMemoryBarrierWithGroupSync();
        uint won = offered;
        if (won == 0 && lane == 0)
            chosen[round] = NONE;
        if (won != 0 && 63 - (won & 63) == lane)
        {
            chosen[round] = pickedLamp[own + head];
            head++;
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (lane != 0)
        return;
    uint best[LAMP_SOURCES];
    for (uint i = 0; i < LAMP_SOURCES; i++)
        best[i] = chosen[i];
    // Those picked before keep their places, as long as they are picked again: by what the viewer holds, or else the
    // nearest within a metre of where they were
    CausticLamp* sources = frame->caustics.sources;
    uint taken = 0;
    for (uint s = 0; s < LAMP_SOURCES; s++)
    {
        CausticLamp source = sources[s];
        uint kept = NONE;
        float nearest = meter;
        for (uint j = 0; source.lamp != 0 && j < LAMP_SOURCES; j++)
        {
            if (best[j] == NONE || ((taken >> j) & 1) != 0)
                continue;
            Lamp lamp = frame->lamps[best[j]];
            float apart = distance(lamp.place, source.place);
            if (source.carried != 0 ? lamp.carried == source.carried : lamp.carried == 0 && apart < nearest)
            {
                kept = j;
                nearest = source.carried != 0 ? 0 : apart;
                if (source.carried != 0)
                    break;
            }
        }
        if (kept == NONE)
        {
            CausticLamp none = {};
            sources[s] = none;
            continue;
        }
        taken |= 1u << kept;
        Lamp lamp = frame->lamps[best[kept]];
        // (it moved or turned: as far as a centimetre, or so much of a degree that its light lands elsewhere on the map
        // of its ways)
        bool turned = dot(lamp.along, lamp.along) > 0.25
            && dot(normalize(unpackWay(source.way) + 1e-9), normalize(lamp.along)) < MOVED_TURN;
        if (distance(lamp.place, source.place) > 0.01 * meter || turned)
            source.moved = frame->number;
        source.lamp = best[kept] + 1;
        source.place = lamp.place;
        source.way = packWay(lamp.along);
        source.since = min(source.since + 1, 0xffff);
        sources[s] = source;
    }
    for (uint j = 0; j < LAMP_SOURCES; j++)
    {
        if (best[j] == NONE || ((taken >> j) & 1) != 0)
            continue;
        for (uint s = 0; s < LAMP_SOURCES; s++)
        {
            if (sources[s].lamp != 0)
                continue;
            CausticLamp source = {};
            source.lamp = best[j] + 1;
            source.place = frame->lamps[best[j]].place;
            source.carried = frame->lamps[best[j]].carried;
            source.since = 1;
            source.moved = frame->number;
            source.way = packWay(frame->lamps[best[j]].along);
            sources[s] = source;
            break;
        }
    }
    // (what a step of light is, from now on in this frame)
    float light = 0;
    for (uint s = 0; s < LAMP_SOURCES; s++)
        if (sources[s].lamp != 0)
            light = max(light, frame->lamps[sources[s].lamp - 1].strength.most() / (meter * meter));
    frame->caustics.work->lampLight = light;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint slot = id.x;
    if (slot >= TILE_SLOTS)
    {
        // (TILE_SLOTS is a whole number of groups: the group after the tiles' does it all)
        if (slot < TILE_SLOTS + 64)
            pickLamps(slot - TILE_SLOTS);
        return;
    }
    uint level = slot / (TILES_ACROSS * TILES_ACROSS);
    int2 place = int2(slot % TILES_ACROSS, slot / TILES_ACROSS % TILES_ACROSS);
    float2 eye = onTiles(tileAxes(), frame->eye.position);
    // Which of the tiles around the eye's is kept here: the one whose number is as much more than the first one's
    int2 first = tileOfEye(eye, level) - int(TILES_ACROSS / 2);
    int2 at = first + ((place - first) & int(TILES_ACROSS - 1));
    CausticTile tile = frame->caustics.tiles[slot];
    if (any(tile.at != at))
    {
        tile = {};
        tile.at = at;
    }
    // (what the paths of the last frame found under its squares, and of the one before)
    tile.foundBefore = tile.found;
    tile.found = uint2(tile.marksLow, tile.marksHigh);
    tile.marksLow = 0;
    tile.marksHigh = 0;
    // (and where paths laid light down under it)
    tile.landed |= tile.landing;
    tile.landing = 0;
    if (frame->number % LANDED_EVERY == 0)
    {
        tile.landedBefore = tile.landed;
        tile.landed = 0;
    }
    bool wanted = tile.wanted != 0 && frame->number - tile.wanted <= LINGERS;
    // (what mirrors the sun's light under it is sent paths of its own, wherever that falls)
    bool mirrors = tile.mirrors != 0 && frame->number - tile.mirrors <= LINGERS;
    if (!mirrors)
        tile.mirrors = 0;
    else if (!wanted)
        send(level, at, eye);
    if (!wanted)
    {
        tile.wanted = 0;
        tile.asked = 0;
        tile.reach = 0;
        tile.run = 0;
    }
    else
    {
        // (farther than before: those further out were not sent paths yet)
        if (tile.asked > tile.reach)
        {
            tile.reach = tile.asked;
            tile.run = 0;
        }
        tile.asked = 0;
        tile.run = min(tile.run + 1, 0xffff);
        int reach = int(tile.reach);
        for (int y = -reach; y <= reach; y++)
            for (int x = -reach; x <= reach; x++)
                send(level, at + int2(x, y), eye);
    }
    frame->caustics.tiles[slot] = tile;
}
