// Reconstruct irradiance before a receiver's BRDF, material detail, RR and
// camera effects. Neighbours come only from the same world layer and source.
// Do not filter the estimate that the next frame will accumulate.
import scene;
import spectral;
import caustic_cells;

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint slot = id.x;
    Caustics c = frame->caustics;
    if (slot >= CAUSTIC_SLOTS || c.keys[slot] == 0)
        return;
    Bands sum = c.held[slot].mean;
    if (c.truth == 0 && frame->number - c.reached[slot] <= CAUSTIC_SEEN_LATELY)
    {
        int4 grid = c.held[slot].grid;
        uint kind = uint(grid.w);
        float weight = 1;
        // A separable binomial window in the receiver plane. The same
        // coefficients for all eight wavelengths preserve the colour gradient.
        [loop]
        for (int k = 0; k < 9; ++k)
        {
            int2 d = int2(k % 3, k / 3) - 1;
            if (k == 4)
                continue;
            uint n = causticFind(grid.xyz + int3(d, 0), kind & 7, (kind >> 3) & 63, kind >> 9);
            if (n == NONE || (c.states[n] & 0xffff) == 0)
                continue;
            float2 w = select(abs(d) == 1, 1.0, 2.0);
            float a = w.x * w.y / 4;
            weight += a;
            sum = sum + c.held[n].mean * a;
        }
        sum = sum * (1 / weight);
    }
    c.held[slot].resolved = sum;
}
