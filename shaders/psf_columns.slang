// The spread as waves: each column of both grids, and then what of it is red, green and blue, made ready to multiply the
// light's waves by (fft_columns) and divided by how many texels there are, which going back would otherwise multiply by.
// A spread is the same both ways round, so its waves have no imaginary part.
import scene;
import sight;

[shader("compute")]
[numthreads(256, 1, 1)]
void main(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID)
{
    Optics* o = optics();
    bool near = group.x < NEAR_WIDE;
    uint wide = near ? NEAR_WIDE : FAR_WIDE, high = near ? NEAR_HIGH : FAR_HIGH;
    uint x = near ? group.x : group.x - NEAR_WIDE;
    float2* grid = near ? o->near : o->far;
    float4* kernel = near ? o->nearKernel : o->farKernel;
    uint plane = wide * high, bits = bitsOf(high), t = thread.x;
    for (uint y = t; y < high; y += FFT_THREADS)
    {
        uint r = reversed(y, bits);
        fftRows[r] = grid[y * wide + x];
        fftRows[FFT_MOST + r] = grid[plane + y * wide + x];
    }
    transform(t, high, 2, -1);
    float scale = 1.0 / float(plane);
    for (uint y = t; y < high; y += FFT_THREADS)
    {
        float2 rg = fftRows[y];
        kernel[y * wide + x] = float4((rg.x + rg.y) / 2, (rg.x - rg.y) / 2, fftRows[FFT_MOST + y].x, 0) * scale;
    }
}
