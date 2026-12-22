// Match Crossing in renderer.rs. The reduced grid carries only the neural adjustment.
import scene;

// Bind valid same-format defaults until interop is live. Only the guide
// and composite shaders access these descriptors during their ownership.
[[vk::binding(19, 0)]] [[vk::image_format("rgba16f")]] RWTexture2D<float4> neuralInput;
[[vk::binding(20, 0)]] [[vk::image_format("rg16f")]] RWTexture2D<float2> neuralMotion;
[[vk::binding(21, 0)]] [[vk::image_format("rgba16f")]] RWTexture2D<float4> neuralOutput;

bool sharedNeural()
{
    return (frame->flags & 32768) != 0;
}

uint2 networkSize()
{
    return frame->network == 0 ? frame->shown : uint2(frame->network & 65535, frame->network >> 16);
}
