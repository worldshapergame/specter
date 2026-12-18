// The spread itself as waves, in every row of both grids.
import scene;
import sight;

[shader("compute")]
[numthreads(256, 1, 1)]
void main(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID)
{
    rows(group.x, thread.x, true, -1);
}
