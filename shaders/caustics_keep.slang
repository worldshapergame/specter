// Goes through all patches of light that paths are laid down on (shaders/caustic_cells.slang): what came to each in
// this frame goes into what is known of it, and those no one looked at for a while are let go. Where what came is
// further from what is known than it changes by of late, the same way two frames in a row, the light there changed
// (under waves, from a lamp or a thing that moved, anything): what was known of it is let go, so that no light is
// smeared after what changes, by what it is.
import scene;
import spectral;
import caustic_cells;

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint slot = id.x;
    Caustics caustics = frame->caustics;
    if (slot >= CAUSTIC_SLOTS || caustics.keys[slot] == 0)
        return;
    uint* sums = caustics.sums + slot * CAUSTIC_SUMS;
    uint4 low = uint4(sums[0], sums[1], sums[2], sums[3]), high = uint4(sums[4], sums[5], sums[6], sums[7]);
    if (any(low != 0) || any(high != 0))
    {
        for (uint i = 0; i < CAUSTIC_SUMS; i++)
            sums[i] = 0;
    }
    if (frame->number - caustics.reached[slot] > (caustics.squared[slot] > 0 ? CAUSTIC_UNREAD : 2))
    {
        caustics.keys[slot] = 0;
        caustics.states[slot] = 0;
        caustics.held[slot].mean = Bands(0);
        caustics.held[slot].resolved = Bands(0);
        caustics.squared[slot] = 0;
        InterlockedAdd(caustics.work->cells, uint(-1));
        return;
    }
    uint state = caustics.states[slot];
    // Reset where moving energy arrives AND where it just departed.
    // The old spot receives no new paths to set the moving bit.
    uint moved = (state & CAUSTIC_MOVING) != 0 ? CAUSTIC_MOVED_LAST : 0;
    float count = float(state & 0xffff);
    float squared = caustics.squared[slot];
    // (where no light came, nor was known of late, nothing changes but that one more frame is known)
    if (all(low == 0) && all(high == 0) && squared == 0 && caustics.truth == 0)
    {
        float memory = (state & (CAUSTIC_MOVING | CAUSTIC_MOVED_LAST)) != 0 ? CAUSTIC_MEMORY_MOVING : CAUSTIC_MEMORY;
        caustics.states[slot] = moved | uint(min(count + 1, memory)) | ((state & CAUSTIC_DENSE) != 0 ? CAUSTIC_DENSE_LAST : 0)
            | ((state & CAUSTIC_DENSE_LAST) != 0 ? CAUSTIC_DENSE_BEFORE : 0);
        return;
    }
    Bands now = Bands(float4(low), float4(high)) * causticStep();
    Bands held = caustics.held[slot].mean;
    float bright = dot(now.low + now.high, 1);
    uint went = 0;
    if (caustics.truth != 0)
    {
        // For the slow way, all frames since it began count alike
        count = frame->summed <= 1 ? 1 : min(count + 1, 0xffff);
    }
    else
    {
        // Else what came lately counts most, over what moves what came in the last few frames; and where it changed,
        // what came since
        float known = dot(held.low + held.high, 1);
        float swing = sqrt(max(squared - known * known, 0));
        float further = CAUSTIC_SURE * swing + CAUSTIC_CHANGES * known + 8 * causticStep();
        went = bright > known + further ? CAUSTIC_ROSE : bright < known - further ? CAUSTIC_FELL : 0;
        bool dense = (state & (CAUSTIC_DENSE | CAUSTIC_DENSE_LAST | CAUSTIC_DENSE_BEFORE)) != 0;
        bool changed = dense && count > 0 && went != 0 && (state & went) != 0;
        float memory = (state & (CAUSTIC_MOVING | CAUSTIC_MOVED_LAST)) != 0 ? CAUSTIC_MEMORY_MOVING : CAUSTIC_MEMORY;
        count = changed ? 1 : min(count + 1, memory);
        if (changed)
            went = 0;
    }
    caustics.held[slot].mean = count == 1 ? now : held + (now + held * -1) * (1 / count);
    caustics.squared[slot] = count == 1 ? bright * bright : squared + (bright * bright - squared) * (1 / count);
    caustics.states[slot] = moved | uint(count) | went | ((state & CAUSTIC_DENSE) != 0 ? CAUSTIC_DENSE_LAST : 0)
        | ((state & CAUSTIC_DENSE_LAST) != 0 ? CAUSTIC_DENSE_BEFORE : 0);
}
