// Goes through the tiles that paths are sent from (shaders/caustic_cells.slang): makes each place hold the tile there
// is for it around the eye now, and says which tiles are sent paths in this frame, from what surfaces asked for and
// where something mirrors the sun.
import scene;
import random;
import caustic_cells;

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

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint slot = id.x;
    if (slot >= TILE_SLOTS)
        return;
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
