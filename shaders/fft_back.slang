// And back from waves, each row the picture covers, which is what each texel gets of all the light spread.
import scene;
import sight;

[shader("compute")]
[numthreads(256, 1, 1)]
void main(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID)
{
    if (nothingSpread())
        return;
    rows(group.x, thread.x, false, 1);
}
