// Goes through all patches of light that paths are laid down on (shaders/caustic_cells.slang): what came to each in
// this frame goes into what is known of it, and those no one looked at for a while are let go.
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
    uint* sums = caustics.sums + slot * 8;
    uint4 low = uint4(sums[0], sums[1], sums[2], sums[3]), high = uint4(sums[4], sums[5], sums[6], sums[7]);
    if (any(low != 0) || any(high != 0))
    {
        for (uint i = 0; i < 8; i++)
            sums[i] = 0;
    }
    if (frame->number - caustics.reached[slot] > CAUSTIC_UNREAD)
    {
        caustics.keys[slot] = 0;
        caustics.states[slot] = 0;
        caustics.held[slot] = Bands(0);
        InterlockedAdd(caustics.work->cells, uint(-1));
        return;
    }
    uint state = caustics.states[slot];
    // For the slow way, all frames since it began count alike; else what came lately counts most, and over what moves,
    // what came in the last few frames
    float count = float(state & 0xffff);
    if (caustics.truth != 0 && frame->summed <= 1)
        count = 0;
    float memory = caustics.truth != 0 ? 0xffff
        : (state & CAUSTIC_MOVING) != 0 ? CAUSTIC_MEMORY_MOVING : CAUSTIC_MEMORY;
    count = min(count + 1, memory);
    Bands now = Bands(float4(low), float4(high)) * causticStep();
    Bands held = caustics.held[slot];
    caustics.held[slot] = held + (now + held * -1) * (1 / count);
    caustics.states[slot] = uint(count);
}
