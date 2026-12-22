// The camera seeds and the world tiles use the same photon integrator.
// Compiling this entry separately strips world ray queries from the loop.
#define CAMERA_CAUSTICS 1
#include "caustics.slang"

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint index = id.x + id.y * (64 * 32768);
    if (index < frame->caustics.work->squares)
        castVisible(((uint*)frame->shines)[index]);
}
