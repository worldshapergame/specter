// Puts the tiles that are sent paths in this frame (shaders/caustics_plan.slang) in a list, and their squares in
// another, and says how much work that is for shaders/caustics.slang and shaders/caustics_keep.slang. The tiles of the
// lamps that send paths are all sent some, after keeping which of their squares the paths of the last frames found
// something under (or nothing, for a lamp that only began to send them).
import scene;
import caustic_cells;

// Each of shaders/caustics.slang's threads sends about so many paths.
static const uint PATHS_EACH = 4;

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint slot = id.x;
    CausticWork* work = frame->caustics.work;
    if ((frame->flags & FRAME_SCREEN_PATHS) != 0)
    {
        if (slot == 0)
        {
            // The camera pass already selected optical surfaces. Keep each
            // dispatch dimension within Vulkan limits even at 4K.
            uint groups = (work.squares + 63) / 64;
            work.cast.x = min(groups, 32768u);
            work.cast.y = max(1u, (groups + 32767) / 32768);
            work.keep.x = CAUSTIC_SLOTS / 64;
        }
        return;
    }
    if (slot == 0)
    {
        // (what is kept is to fade where no paths come any more, until it is let go)
        if (work.cells > 0)
            work.keep.x = CAUSTIC_SLOTS / 64;
        // (and the paths that look for what mirrors go in every frame, but for the slow way)
        if (frame->caustics.truth == 0)
            InterlockedMax(work.cast.x, (CAUSTIC_LOOKS + 63) / 64);
    }
    if (slot >= ALL_TILE_SLOTS)
        return;
    CausticTile tile = frame->caustics.tiles[slot];
    // Its squares sent many paths, and those sent one: of a lamp that neither moved nor turned of late, of the others
    // only those whose turn it is
    uint64_t many = 0, lone = 0;
    if (slot >= TILE_SLOTS)
    {
        CausticLamp source = frame->caustics.sources[(slot - TILE_SLOTS) / LAMP_TILES];
        if (source.lamp == 0 || source.since <= 1)
        {
            CausticTile none = {};
            tile = none;
        }
        else if (lampExploresInTurn(source))
        {
            // (a square sent one path only in its turn marks itself only then: what it found is kept until its next
            // turn, when it is decided anew, or it would never be sent many)
            tile.found |= uint2(tile.marksLow, tile.marksHigh);
            tile.foundBefore = 0;
            tile.marksLow = 0;
            tile.marksHigh = 0;
        }
        else
        {
            tile.foundBefore = tile.found;
            tile.found = uint2(tile.marksLow, tile.marksHigh);
            tile.marksLow = 0;
            tile.marksHigh = 0;
        }
        // (of a lamp's ways, only those found: all others are sent one each, so where its light turns is found as soon
        // as there is something there to turn it)
        many = frame->caustics.truth != 0 ? ~0ull : causticSquares(tile, false);
        lone = ~many;
        if (lampExploresInTurn(source))
        {
            uint64_t turn = lampSquaresInTurn(slot);
            many = (uint64_t(tile.sending.x) | uint64_t(tile.sending.y) << 32) & ~turn | many & turn;
            lone = ~many & turn;
            // (those decided now begin to gather what they find anew)
            tile.found &= uint2(uint(~turn), uint(~turn >> 32));
        }
        tile.sending = uint2(uint(many), uint(many >> 32));
        frame->caustics.tiles[slot] = tile;
        if (source.lamp == 0)
            return;
    }
    else if (frame->caustics.send[slot] != frame->number)
        return;
    else
    {
        many = frame->caustics.truth != 0 ? ~0ull : causticSquares(tile, true);
        lone = ~many;
    }
    uint at;
    InterlockedAdd(work.sent, 1, at);
    frame->caustics.list[at] = slot;
    // Its squares: those sent many paths from the first place in the list on, the others from the last back. (The slow
    // way sends many to all)
    uint count = countbits(uint(many)) + countbits(uint(many >> 32));
    uint lones = countbits(uint(lone)) + countbits(uint(lone >> 32));
    uint first, back;
    InterlockedAdd(work.squares, count, first);
    InterlockedAdd(work.explored, lones, back);
    uint last = ALL_TILE_SLOTS * SQUARES - 1;
    for (uint square = 0; square < SQUARES; square++)
    {
        if (((many >> square) & 1) != 0)
            frame->caustics.squares[first++] = slot * SQUARES + square;
        else if (((lone >> square) & 1) != 0)
            frame->caustics.squares[last - back++] = slot * SQUARES + square;
    }
    if (at == 0)
    {
        InterlockedMax(work.cast.x, max(frame->caustics.paths / (64 * PATHS_EACH), 1));
        work.keep.x = CAUSTIC_SLOTS / 64;
    }
}
