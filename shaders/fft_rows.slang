// The light to spread, as waves, in each row of both grids that the picture covers.
import scene;
import sight;

[shader("compute")]
[numthreads(256, 1, 1)]
void main(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID)
{
    if (nothingSpread())
        return;
    rows(group.x, thread.x, false, -1);
}
