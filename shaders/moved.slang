// How far what each shown pixel shows moved since the frame before, in shown pixels, for what cleans the shown picture
// away from the card (specter_vendor::anorix): two half floats a pixel, where the blur's picture is (which comes later).
import scene;
import blur_paths;
import anorix_grid;

uint halves(float2 both)
{
    return spirv_asm { result:$$uint = OpExtInst glsl450 PackHalf2x16 $both };
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    uint2 size = networkSize();
    if (any(pixel >= size))
        return;
    // As what is nearest around it moved: at an edge a pixel is made of both sides, and the near one is what is seen move.
    // A native partial tile repeats only the outermost texels. The
    // existing 3x3 closest-depth search still dilates foreground motion.
    bool small = any(size < frame->shown);
    uint2 active = min(size, frame->shown);
    float2 step = float2(frame->shown) / float2(active);
    uint2 edge = min(pixel, active - 1);
    float2 middle = (float2(edge) + 0.5) * step;
    int2 at = int2(middle * float2(frame->size) / float2(frame->shown));
    int2 from = at;
    float nearest = -1; // (1 over how far, the nearer the more)
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 there = clamp(at + int2(x, y), 0, int2(frame->size) - 1);
            float depth = depthGuide[there];
            if (depth > nearest)
            {
                nearest = depth;
                from = there;
            }
        }
    float2 moved = motionGuide[from] * float2(active) / float2(frame->size);
    // (nothing of what was made before a cut is to be found in the picture: it all was outside of it)
    if ((frame->flags & FRAME_CUT) != 0)
        moved = 2 * float2(size);
    uint* scratch = (uint*)frame->blurred;
    uint n = pixel.y * size.x + pixel.x;
    uint pixels = size.x * size.y;
    if (sharedNeural())
        neuralMotion[pixel] = moved;
    else
        scratch[n] = halves(moved);
    // Keep the native reconstructed reference through the entire neural stack.
    // Motion uses only the first quarter of the float4 blur scratch.
    if (frame->cleaned != 0)
    {
        float3 reference = 0;
        if (small)
        {
            // Integrate each reduced pixel in linear light. The original clean image
            // remains available at every native pixel for the final composite.
            uint by = uint(clamp(round(max(step.x, step.y)), 1, 4));
            for (uint j = 0; j < by; ++j)
                for (uint i = 0; i < by; ++i)
                {
                    uint2 q = uint2((float2(pixel) + (float2(i, j) + 0.5) / by) * step);
                    reference += clean[min(q, frame->shown - 1)].rgb;
                }
            reference = heldOf(reference / (by * by));
            if (sharedNeural())
                neuralInput[pixel] = float4(reference, 1);
            else
                light[pixel] = float4(reference, 1);
        }
        else if (sharedNeural())
        {
            neuralInput[pixel] = clean[edge];
            return;
        }
        else if (any(size != frame->shown))
        {
            light[pixel] = clean[edge];
            return;
        }
        else reference = clean[pixel].rgb;
        scratch[pixels + n] = halves(reference.rg);
        scratch[2 * pixels + n] = asuint(reference.b);
    }
}
