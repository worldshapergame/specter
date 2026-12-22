// Keep Anorix's added detail and spectral light stable across rendered frames.
// Both the reference and the result are in the same linear BT.2020 space.
// Each history entry pairs the previous reference with that frame's filtered
// answer. Never feed this history back into the network or into RR.
import scene;
import anorix_grid;

uint packPair(float2 v)
{
    return spirv_asm { result:$$uint = OpExtInst glsl450 PackHalf2x16 $v };
}

float2 unpackPair(uint v)
{
    return spirv_asm { result:$$float2 = OpExtInst glsl450 UnpackHalf2x16 $v };
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    int2 p = int2(id.xy);
    int2 size = int2(frame->shown);
    if (any(p >= size)) return;
    uint pixels = size.x * size.y;
    uint n = p.y * size.x + p.x;
    uint* scratch = (uint*)frame->blurred;
    uint2 grid = networkSize();
    bool small = any(grid < frame->shown);
    float3 base, answer;
    if (small)
    {
        base = heldOf(clean[p].rgb);
        // Reconstruct just the gain from the lower resolution pair. Identical
        // input and output give exactly the original native RR picture.
        float2 at = (float2(p) + 0.5) * float2(grid) / float2(size) - 0.5;
        float3 before = 0, after = 0;
        uint cells = grid.x * grid.y;
        [unroll] for (int j = 0; j < 2; ++j)
            [unroll] for (int i = 0; i < 2; ++i)
            {
                int2 tap = int2(floor(at)) + int2(i, j);
                float2 f = 1 - abs(float2(tap) - at);
                uint2 q = uint2(clamp(tap, 0, int2(grid) - 1));
                uint k = q.y * grid.x + q.x;
                float3 raw = float3(unpackPair(scratch[cells + k]), asfloat(scratch[2 * cells + k]));
                before += raw * (f.x * f.y);
                after += (sharedNeural() ? neuralOutput[q].rgb : light[q].rgb) * (f.x * f.y);
            }
        float3 floorLight = max(0.00001, dot(before, float3(0.2627, 0.678, 0.0593)) * 0.02);
        answer = base * clamp((after + floorLight) / (before + floorLight), 0.25, 4.0);
    }
    else if (sharedNeural() || any(grid != frame->shown))
    {
        // Keep RR's reference in place. The helper's guard band is outside
        // the display, so the two images are paired one-to-one without taps.
        base = heldOf(clean[p].rgb);
        answer = sharedNeural() ? neuralOutput[p].rgb : light[p].rgb;
    }
    else
    {
        base = heldOf(float3(unpackPair(scratch[pixels + n]), asfloat(scratch[2 * pixels + n])));
        answer = clean[p].rgb;
    }
    if (!all(isfinite(answer))) answer = base;
    answer = heldOf(answer);

    uint4* history = (uint4*)frame->sum;
    uint current = (frame->number & 1) * pixels;
    uint previous = pixels - current;
    // The reconstructed picture is already unjittered. Motion is current to previous.
    float2 traced = float2(frame->size) / float2(size);
    uint tracePixels = frame->size.x * frame->size.y;
    uint2 guide = min(uint2((float2(p) + 0.5) * traced), frame->size - 1);
    // A refracted path can switch between two valid exits. Do not
    // amplify that variance as detail from the neural renderer.
    uint traceIndex = guide.y * frame->size.x + guide.x;
    float* boundary = frame->depths + 5 * (tracePixels + traceIndex);
    bool glass = (frame->flags & 512) != 0 && ((uint*)boundary)[4] == (0x80000000u | (frame->number << 5))
        && boundary[3] < 0;
    float2 motion = motionGuide[guide] / traced;
    float2 was = float2(p) + motion;
    float count = 1;
    if ((frame->flags & FRAME_CUT) == 0 && all(was >= 0) && all(was < size))
    {
        float expected = frame->depths[2 * tracePixels + guide.y * frame->size.x + guide.x];
        float3 last = 0, prior = 0;
        float age = 0, total = 0;
        int2 origin = int2(floor(was));
        [unroll] for (int j = 0; j < 2; ++j)
            [unroll] for (int i = 0; i < 2; ++i)
            {
                int2 q = origin + int2(i, j);
                if (any(q >= size)) continue;
                float2 f = 1 - abs(float2(q) - was);
                float w = f.x * f.y;
                if (w < 0.001) continue;
                uint at = previous + q.y * size.x + q.x;
                uint2 tap = min(uint2((float2(q) + 0.5) * traced), frame->size - 1);
                uint z = (1 - (frame->number & 1)) * tracePixels + tap.y * frame->size.x + tap.x;
                if (abs(frame->depths[z] - expected) > 0.025 * expected) continue;
                uint4 pair = history[at];
                float2 join = unpackPair(pair.y);
                last += w * float3(unpackPair(pair.x), join.x);
                prior += w * float3(join.y, unpackPair(pair.z));
                age += w * asfloat(pair.w);
                total += w;
            }
        if (total > 0.5)
        {
            last /= total;
            prior /= total;
            float3 delta = base - last;
            // Relative change of the pre-Anorix colour detects new lighting,
            // animated surfaces and unreliable motion without following network flashes.
            float energy = dot(base, base) + dot(last, last) + 1e-8;
            float change = dot(delta, delta) / energy;
            float speed = length(motion);
            // At slow pans carry the correction, not old texture detail. Reject
            // genuinely different surfaces even when their depths coincide.
            float trust = 1 - smoothstep(0.001 + 0.008 * saturate(speed), 0.045, change);
            float reflection = glass ? length(mirroredGuide[guide] / traced - motion) : 0;
            float stillGlass = glass ? 1 - smoothstep(0.05, 0.8, max(speed, reflection)) : 0;
            trust *= 1 - smoothstep(0.3, 1.5, reflection);
            trust = lerp(trust, 1 - smoothstep(0.12, 0.45, change), stillGlass);
            count = 1 + trust * min(age / total, 31.0 / (1 + speed * 0.32));
            // Follow real changes immediately in motion. Bound stale history as
            // a colour vector so that limiting a highlight does not rotate its hue.
            float3 carried = prior + delta * saturate(0.2 + speed * 0.6 + 12 * change) * (1 - stillGlass);
            float3 ratio = clamp((prior + 1e-5) / (last + 1e-5), 0.25, 4.0);
            carried = lerp(carried, base * ratio, saturate(speed));
            float3 offset = carried - answer;
            float limit = min(1.0, sqrt(0.12 * energy / max(dot(offset, offset), 1e-12)));
            answer = heldOf(answer + offset * (limit * (1 - 1 / count)));
        }
    }
    // Anchor chromaticity to the reconstructed surface, including during
    // disocclusion. Keep neural luminance detail; a change in the network's
    // channel gains during a pan cannot turn the whole frame more saturated.
    if (glass)
        answer = lerp(answer, base, 0.12);
    float3 weights = float3(0.2627, 0.6780, 0.0593);
    float y = dot(base, weights);
    float outY = dot(answer, weights);
    float3 reference = base * ((outY + 1e-5) / (y + 1e-5));
    float3 chroma = answer - reference;
    float budget = 0.06 * outY;
    answer = heldOf(reference + chroma * min(1.0, budget / max(length(chroma), 1e-6)));
    history[current + n] = uint4(packPair(base.rg), packPair(float2(base.b, answer.r)),
        packPair(answer.gb), asuint(count));
    clean[p] = float4(answer, 1);
}
