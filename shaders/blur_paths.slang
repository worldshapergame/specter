// What the blur's kernels share: where what each shown pixel shows was while light was gathered into the picture.
import scene;

static const uint BLUR_TILE = 16;

// The traced pixel for a shown one.
uint2 tracedAt(uint2 pixel)
{
    return min(pixel * frame->size / frame->shown, frame->size - 1);
}

// Where what a shown pixel shows was half the time ago and all of it, in shown pixels from where it is.
float4 pathOf(uint2 pixel)
{
    uint2 at = tracedAt(pixel);
    float2 scale = float2(frame->shown) / float2(frame->size);
    float4 path = frame->paths[at.y * frame->size.x + at.x] * scale.xyxy;
    if (!all(isfinite(path))) return 0;
    // A projection through the eye plane can cover the whole screen. Keep
    // valid paths within the two adjacent 16-pixel tiles used by the search.
    float lengthPx = length(path.xy) + length(path.zw - path.xy);
    return path * min(1.0, 32.0 / max(lengthPx, 1e-5));
}

// Where it was at a share of that time ago: on the bend through now, half and all of it.
float2 backOn(float4 path, float share)
{
    return path.xy * (4 * share * (1 - share)) + path.zw * (share * (2 * share - 1));
}

// How far it went along that.
float wayOf(float4 path)
{
    return length(path.xy) + length(path.zw - path.xy);
}

// What the picture is at a pixel.
float3 pictureAt(uint2 pixel)
{
    return frame->cleaned != 0 ? clean[pixel].rgb : light[pixel].rgb;
}

// The longest of the tiles around a pixel's own and it.
float4 longestAround(uint2 pixel)
{
    int2 tiles = int2((frame->shown + BLUR_TILE - 1) / BLUR_TILE);
    int2 tile = int2(pixel / BLUR_TILE);
    float4 longest = 0;
    float most = 0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 at = clamp(tile + int2(x, y), 0, tiles - 1);
            float4 path = frame->blurTiles[at.y * tiles.x + at.x];
            float far = wayOf(path);
            if (far > most)
            {
                most = far;
                longest = path;
            }
        }
    return longest;
}

// Below so many pixels of way, nothing is blurred.
static const float BLUR_LEAST = 0.5;
