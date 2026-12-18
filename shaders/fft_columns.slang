// Each column of both grids, and the one that mirrors it: there as waves, times the spread's waves, and back. Red and
// green go as one complex number; what is red and what green of it is told by it and its mirror image, as the spread
// differs for each.
import scene;
import sight;

[shader("compute")]
[numthreads(256, 1, 1)]
void main(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID)
{
    if (nothingSpread())
        return;
    Optics* o = optics();
    bool near = group.x <= NEAR_WIDE / 2;
    uint wide = near ? NEAR_WIDE : FAR_WIDE, high = near ? NEAR_HIGH : FAR_HIGH;
    uint used = near ? o->nearUsed.y : o->farUsed.y;
    uint kx = near ? group.x : group.x - (NEAR_WIDE / 2 + 1);
    uint other = (wide - kx) % wide;
    float2* grid = near ? o->near : o->far;
    float4* kernel = near ? o->nearKernel : o->farKernel;
    uint plane = wide * high, bits = bitsOf(high), t = thread.x;
    for (uint y = t; y < high; y += FFT_THREADS)
    {
        uint r = reversed(y, bits);
        bool in = y < used;
        fftRows[r] = in ? grid[y * wide + kx] : 0;
        fftRows[FFT_MOST + r] = in ? grid[y * wide + other] : 0;
        fftRows[2 * FFT_MOST + r] = in ? grid[plane + y * wide + kx] : 0;
        fftRows[3 * FFT_MOST + r] = in ? grid[plane + y * wide + other] : 0;
    }
    transform(t, high, 4, -1);
    // (both grids are 512 high: two rows for each thread)
    float2 out[8];
    for (uint j = 0; j < 2; j++)
    {
        uint y = t + j * FFT_THREADS, mirror = (high - y) % high;
        float4 here = kernel[y * wide + kx], there = kernel[y * wide + other];
        float2 a = fftRows[y], aMirror = fftRows[FFT_MOST + mirror];
        float2 b = fftRows[FFT_MOST + y], bMirror = fftRows[mirror];
        out[j * 4] = a * here.x + float2(aMirror.x, -aMirror.y) * here.y;
        out[j * 4 + 1] = b * there.x + float2(bMirror.x, -bMirror.y) * there.y;
        out[j * 4 + 2] = fftRows[2 * FFT_MOST + y] * here.z;
        out[j * 4 + 3] = fftRows[3 * FFT_MOST + y] * there.z;
    }
    GroupMemoryBarrierWithGroupSync();
    for (uint j = 0; j < 2; j++)
    {
        uint r = reversed(t + j * FFT_THREADS, bits);
        for (uint c = 0; c < 4; c++)
            fftRows[c * FFT_MOST + r] = out[j * 4 + c];
    }
    transform(t, high, 4, 1);
    for (uint y = t; y < used; y += FFT_THREADS)
    {
        grid[y * wide + kx] = fftRows[y];
        grid[plane + y * wide + kx] = fftRows[2 * FFT_MOST + y];
        if (other != kx)
        {
            grid[y * wide + other] = fftRows[FFT_MOST + y];
            grid[plane + y * wide + other] = fftRows[3 * FFT_MOST + y];
        }
    }
}
