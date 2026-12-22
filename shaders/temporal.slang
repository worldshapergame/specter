// Native-size reconstruction for Anorix. Keep linear light before optics and sharpening.
// The two halves of sum are alternating history buffers, separate from the offline truth pass.
import scene;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    int2 p = int2(id.xy);
    int2 size = int2(frame->size);
    if (any(p >= size))
        return;
    uint pixels = size.x * size.y;
    uint n = p.y * size.x + p.x;
    uint current = (frame->number & 1) * pixels;
    uint previous = pixels - current;
    float depth = depthGuide[p];
    float3 normal = normalGuide[p].xyz;
    float3 albedo = diffuseGuide[p];
    float3 center = light[p].rgb;
    float3 sum = 0;
    float weight = 0;

    // Filter lighting over nearby samples on this surface. Keep painted edges and small highlights.
    for (int y = -2; y <= 2; ++y)
        for (int x = -2; x <= 2; ++x)
        {
            int2 q = clamp(p + int2(x, y), 0, size - 1);
            float dz = abs(depthGuide[q] - depth);
            if (dz > 0.045 * depth || dot(normalGuide[q].xyz, normal) < 0.85)
                continue;
            float3 delta = diffuseGuide[q] - albedo;
            float2 d = float2(x, y) + frame->jitter;
            float w = exp2(-0.5 * dot(d, d) - 48 * dot(delta, delta));
            sum += w * light[q].rgb;
            weight += w;
        }
    float3 value = weight > 0 ? sum / weight : center;
    // The neighbourhood is centred on the unjittered pixel. Motion is in pixels, current to previous.
    float2 motion = motionGuide[p];
    float2 was = float2(p) + motion;
    float count = 1;
    if ((frame->flags & FRAME_CUT) == 0 && all(was >= 0) && all(was < size))
    {
        float expected = frame->depths[2 * pixels + n];
        float4 old = 0;
        float total = 0;
        for (int j = 0; j < 2; ++j)
            for (int i = 0; i < 2; ++i)
            {
                int2 q = int2(floor(was)) + int2(i, j);
                if (any(q >= size))
                    continue;
                uint at = previous + q.y * size.x + q.x;
                if (abs(frame->depths[at] - expected) > 0.025 * expected)
                    continue;
                float2 f = 1 - abs(float2(q) - was);
                old += frame->sum[at] * (f.x * f.y);
                total += f.x * f.y;
            }
        if (total > 0.25)
        {
            old /= total;
            // Trust history less in motion. Limit stale light on moving shadows and reflections.
            count = min(old.w + 1, 4 + 28 / (1 + length(motion)));
            float3 prior = min(old.rgb, 4 * value + 0.02);
            value = lerp(prior, value, 1 / count);
        }
    }
    frame->sum[current + n] = float4(value, count);
    clean[p] = float4(value, 1);
}
