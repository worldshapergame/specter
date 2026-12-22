// Resolved before RR, after both the direct and indirect paths.
import scene;
import spectral;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->size))
        return;
    uint2 size = frame->size;
    uint pixels = size.x * size.y;
    uint n = pixel.y * size.x + pixel.x;
    float* incoming = frame->depths + 5 * pixels;
    float* samples = incoming + 5 * pixels;
    uint current = (frame->number & 1) * pixels;
    uint dst = 5 * (current + n);
    uint stamp = 0x80000000u | (frame->number << 5);
    uint source = 5 * n;
    if (((uint*)incoming)[source+4] != stamp)
        return;
    uint* normals = (uint*)frame->depths + 20 * pixels;
    float3 normal = unpackDirection(normals[current + n]);
    uint age = 1;
    float range = incoming[source+3];
    float3 sampleLight = float3(incoming[source], incoming[source+1], incoming[source+2]);
    // A lone very bright path on a window can seed a large reconstruction
    // blotch. Bound it by nearby reflections on the same surface. Work in
    // linear light, with one gain for all colours to preserve spectral tint.
    if (range < 0 && all(pixel > 0) && all(pixel + 1 < size))
    {
        float3 total = 0;
        float high = 0;
        uint support = 0;
        [unroll]
        for (int i = 0; i < 4; ++i)
        {
            uint step = i < 2 ? 5 : size.x * 5;
            uint at = (i & 1) == 0 ? source - step : source + step;
            if (((uint*)incoming)[at+4] == stamp && abs(incoming[at+3] - range) < -0.035 * range
                && dot(normal, unpackDirection(normals[current + at/5])) > 0.985)
            {
                float3 other = float3(incoming[at], incoming[at+1], incoming[at+2]);
                total += other;
                high = max(high, max(other.x, max(other.y, other.z)));
                ++support;
            }
        }
        if (support >= 3)
        {
            float peak = max(sampleLight.x, max(sampleLight.y, sampleLight.z));
            float limit = high * 3 + 0.025 * frame->held / max(frame->exposure, 1e-12);
            sampleLight *= min(1.0, limit / max(peak, 1e-12));
            // Limit the influence of a hot neighbour, too.
            float3 mean = total / support;
            float bound = max(sampleLight.x, max(sampleLight.y, sampleLight.z)) * 2 + limit * 0.02;
            mean *= min(1.0, bound / max(max(mean.x, max(mean.y, mean.z)), 1e-12));
            // Reject isolated fireflies without blurring a moving silhouette.
            float moving = smoothstep(0.25, 1.5, length(mirroredGuide[pixel] - motionGuide[pixel]));
            sampleLight = lerp(sampleLight, mean, 0.45 * (1 - moving));
        }
    }
    // Two images share this pixel. Only the transmitted one stays on the
    // boundary. A reflected object has its own velocity and disocclusions.
    bool glass = range < 0;
    float* transmission = frame->depths + 23 * pixels;
    uint here = 4 * (current + n);
    float hit = 0;
    if (glass)
    {
        hit = transmission[here+3];
        float3 thru = light[pixel].rgb / max(frame->held, 1e-12);
        float2 flow = motionGuide[pixel];
        float2 back = float2(pixel) + flow;
        if ((frame->flags & (FRAME_CUT | FRAME_AFRESH)) == 0 &&
            all(back >= 0) && all(back < float2(size) - 0.5))
        {
            uint2 q = uint2(back + 0.5);
            uint old = pixels - current + q.y * size.x + q.x;
            uint tag = ((uint*)samples)[5 * old + 4];
            if ((tag & ~31u) == (0x80000000u | ((frame->number - 1) << 5)) &&
                abs(samples[5 * old + 3] - range) < 0.018 * abs(range) + 0.002 * frame->unitsPerMeter &&
                dot(normal, unpackDirection(normals[old])) > 0.99)
            {
                float3 last = float3(transmission[4*old], transmission[4*old+1], transmission[4*old+2]);
                float change = dot(thru-last, thru-last) / (dot(thru, thru) + dot(last, last) + 1e-12);
                float trust = 1 - smoothstep(0.06, 0.62, change) * smoothstep(0.04, 0.8, length(flow));
                float frames = min(float(tag & 31), 23.0 / (1 + 3.0 * length(flow)));
                thru = lerp(thru, last, trust * frames / (1 + frames));
            }
        }
        transmission[here] = thru.x;
        transmission[here+1] = thru.y;
        transmission[here+2] = thru.z;
        light[pixel] = float4(heldOf(thru * frame->held), 1);
    }
    float2 motion = mirroredGuide[pixel];
    float2 prev = float2(pixel) + motion;
    float3 value = sampleLight / max(frame->held, 1e-12);
    if ((frame->flags & (FRAME_CUT | FRAME_AFRESH)) == 0 &&
        all(prev >= 0) && all(prev < float2(size) - 0.5))
    {
        uint2 tap = uint2(prev + 0.5);
        uint at = 5 * (pixels - current + tap.y * size.x + tap.x);
        uint tag = ((uint*)samples)[at + 4];
        float lastRange = samples[at + 3];
        if ((tag & ~31u) == (0x80000000u | ((frame->number - 1) << 5)) && (tag & 31) != 0 &&
            abs(lastRange - range) < 0.018 * abs(range) + 0.002 * frame->unitsPerMeter &&
            dot(normal, unpackDirection(normals[pixels - current + tap.y * size.x + tap.x])) > 0.99)
        {
            float3 last = float3(samples[at], samples[at+1], samples[at+2]);
            float energy = dot(value, value) + dot(last, last) + 1e-12;
            float change = dot(value-last, value-last) / energy;
            float speed = length(motion);
            // A rough wall must not retain an outdoor highlight after
            // the view turns. Allow more variance on a stationary dielectric.
            float unstable = smoothstep(0.06, 0.62, change);
            float stable = 1 - unstable * (glass ? smoothstep(0.04, 0.8, speed) : 1);
            if (glass)
            {
                float oldHit = transmission[4 * (at/5) + 3];
                float mismatch = abs(oldHit - hit) / (0.03 * frame->unitsPerMeter + 0.04 * hit);
                if (mismatch > 1)
                    stable = 0;
                // Keep the age of the boundary separate from reflected motion.
                age += min(23u, tag & 31);
                stable *= min(1.0, 1.05 / (1 + speed * 0.6));
            }
            else
                age += min(uint(5.0 / (1 + 3.0 * speed)), tag & 31);
            value = lerp(value, last, stable * (1 - 1.0 / age));
        }
    }
    samples[dst] = value.x;
    samples[dst+1] = value.y;
    samples[dst+2] = value.z;
    samples[dst+3] = range;
    ((uint*)samples)[dst+4] = stamp | age;
    float3 resolved = heldOf(value * frame->held);
    lighten(pixel, resolved);
}

