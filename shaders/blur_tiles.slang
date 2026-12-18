// Finds for each tile of the shown picture the longest way that what its pixels show went while light was gathered
// into it: the blur looks no further than that, and not at all where nothing moved (after McGuire, Hennessy, Bukowski and
// Osman 2012, "A reconstruction filter for plausible motion blur").
import scene;
import blur_paths;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 tile = id.xy;
    uint2 tiles = (frame->shown + BLUR_TILE - 1) / BLUR_TILE;
    if (any(tile >= tiles))
        return;
    float4 longest = 0;
    float most = 0;
    // (every other pixel each way: what moves is larger than that, or its blur is too short to see)
    for (uint y = 0; y < BLUR_TILE; y += 2)
        for (uint x = 0; x < BLUR_TILE; x += 2)
        {
            uint2 pixel = min(tile * BLUR_TILE + uint2(x, y), frame->shown - 1);
            float4 path = pathOf(pixel);
            float far = wayOf(path);
            if (far > most)
            {
                most = far;
                longest = path;
            }
        }
    frame->blurTiles[tile.y * tiles.x + tile.x] = longest;
}
