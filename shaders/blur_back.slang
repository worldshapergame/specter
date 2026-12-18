// Puts what the blur made back into the picture, where anything moved: only once all of it is made, as each pixel of it
// is made of others.
import scene;
import blur_paths;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->shown) || wayOf(longestAround(pixel)) < BLUR_LEAST)
        return;
    float3 blurred = frame->blurred[pixel.y * frame->shown.x + pixel.x].rgb;
    if (frame->cleaned != 0)
        clean[pixel] = float4(blurred, clean[pixel].a);
    else
        light[pixel] = float4(blurred, light[pixel].a);
}
