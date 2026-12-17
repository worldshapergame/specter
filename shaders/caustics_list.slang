// Puts the tiles that are sent paths in this frame (shaders/caustics_plan.slang) in a list, and says how much work that
// is for shaders/caustics.slang and shaders/caustics_keep.slang.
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
    if (slot == 0)
    {
        // (what is kept is to fade where no paths come any more, until it is let go)
        if (work.cells > 0)
            work.keep.x = CAUSTIC_SLOTS / 64;
        // (and the paths that look for what mirrors go in every frame, but for the slow way)
        if (frame->caustics.truth == 0)
            InterlockedMax(work.cast.x, (CAUSTIC_LOOKS + 63) / 64);
    }
    if (slot >= TILE_SLOTS || frame->caustics.send[slot] != frame->number)
        return;
    uint at;
    InterlockedAdd(work.sent, 1, at);
    frame->caustics.list[at] = slot;
    if (at == 0)
    {
        InterlockedMax(work.cast.x, max(frame->caustics.paths / (64 * PATHS_EACH), 1));
        work.keep.x = CAUSTIC_SLOTS / 64;
    }
}
