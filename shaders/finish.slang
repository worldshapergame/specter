// From light to what a screen shows.
import scene;
import appearance;
import sight;
import screen;
import moon;

// Work on log luminance so a bright neighbour cannot carve a dark
// outline through the shaded side of an edge. Leave colour ratios alone.
float localY(int2 p)
{
    float3 c = clean[clamp(p, int2(0), int2(frame->shown) - 1)].rgb;
    return log2(max(1e-8, dot(c, float3(0.2627, 0.6780, 0.0593))));
}

float3 sharpened(int2 p, float3 c, float strength)
{
    int2 h = int2(1, 0);
    int2 w = h * (frame->size.x * 2 < frame->shown.x ? 3 : 2);
    float4 fine = float4(localY(p-h), localY(p+h), localY(p-h.yx), localY(p+h.yx));
    float4 broad = float4(localY(p-w), localY(p+w), localY(p-w.yx), localY(p+w.yx));
    float y = log2(max(1e-8, dot(c, float3(0.2627, 0.6780, 0.0593))));
    float4 lo = min(fine, broad), hi = max(fine, broad);
    float low = min(min(lo.x,lo.y),min(lo.z,lo.w));
    float high = max(max(hi.x,hi.y),max(hi.z,hi.w));
    float span = high - low;
    float contrast = smoothstep(0.09, 0.36, span);
    uint2 at = uint2(p) * frame->size / frame->shown;
    float* boundary = frame->depths + 5 * (frame->size.x * frame->size.y + at.y * frame->size.x + at.x);
    if (((uint*)boundary)[4] == (0x80000000u | (frame->number << 5)) && boundary[3] < 0)
        contrast *= 0.32;
    float local = y - dot(fine, 0.25);
    float wideDetail = y - dot(broad, 0.25);
    float detail = 1.15 * local + 1.35 * wideDetail;
    float margin = min(0.12 * span, 0.12) * (1 - smoothstep(1.0, 3.0, span));
    float delta = clamp(detail, min(0, low-y-margin), max(0, high-y+margin));
    return c * exp2(strength * contrast * clamp(delta, -0.42, 0.52));
}

float3 ownLightAt(int2 p)
{
    if (any(p < 0) || any(p >= int2(frame->size)))
        return 0;
    uint code = ((uint*)frame->depths)[22 * frame->size.x * frame->size.y + p.y * frame->size.x + p.x];
    if ((code & 0xc0000000u) != 0) return 0;
    return float3(uint3(code, code >> 10, code >> 20) & 1023u) * (4.0 / 1023);
}

// A small bright source can still excite cones in an otherwise rod-lit
// scene. Preserve its hue locally, without lifting diffuse or specular light.
float3 smallLights(float3 c, uint2 pixel)
{
    int2 p = int2((pixel * 2 + 1) * frame->size / (2 * frame->shown));
    float3 source = ownLightAt(p);
    float peak = max(source.x, max(source.y, source.z));
    float3 core = source / max(1.0, peak);
    c = lerp(c, core, smoothstep(0.06, 0.65, peak));
    if (frame->optics != nullptr && (frame->optics->flags & OPTICS_GLARE) != 0)
    {
        float3 spread = 0;
        [unroll]
        for (int y = -2; y <= 2; ++y)
            [unroll]
            for (int x = -2; x <= 2; ++x)
                spread += ownLightAt(p + int2(x,y)) * exp2(-0.45 * (x*x + y*y));
        c += (1 - c) * min(0.35, 0.032 * spread);
    }
    return c;
}

// A camera can move even while its panel is stationary. Store it separately
// from light reconstructed with the geometry's motion vectors.
uint emitterAt(uint2 pixel)
{
    uint2 at = (pixel * 2 + 1) * frame->size / (2 * frame->shown);
    return ((uint*)frame->depths)[22 * frame->size.x * frame->size.y + at.y * frame->size.x + at.x];
}

float3 cameraSource(uint code)
{
    float3 c = float3(uint3(code, code >> 10, code >> 20) & 1023u);
    return wide(c) * ((frame->held / frame->exposure) * (4.0 / 1023));
}

// Read only this frame's immutable light. It contains the reflective cover.
// Include camera panels, but never sample live emission inside the live view.
float3 currentScene(uint2 p)
{
    float3 rgb = frame->cleaned != 0 ? clean[p].rgb : light[p * frame->size / frame->shown].rgb;
    uint code = emitterAt(p);
    if ((code & 0xc0000000u) == 0x40000000u)
        rgb += cameraSource(code);
    return rgb;
}

float3 liveSource(uint tag)
{
    float2 uv = float2(tag & 4095, (tag >> 12) & 4095) / 4095;
    float2 pos = max(uv * float2(frame->shown) - 0.5, 0);
    uint2 lo = uint2(pos), hi = min(lo + 1, frame->shown - 1);
    float2 f = frac(pos);
    float3 a = lerp(currentScene(lo), currentScene(uint2(hi.x, lo.y)), f.x);
    float3 b = lerp(currentScene(uint2(lo.x, hi.y)), currentScene(hi), f.x);
    float3 c = narrow(lerp(a, b, f.y));
    if ((frame->flags & FRAME_AS_IT_IS) == 0)
        c = appearance(c, lo);
    else
        c = saturate(c * frame->exposure / frame->held);
    if ((frame->flags & (FRAME_MOON_VISIBLE | FRAME_NIGHT_STARS)) != 0)
        c = lunarSky(lo, c);
    return saturate(c);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->shown))
        return;
    float3 rgb = frame->cleaned != 0 ? clean[pixel].rgb : light[pixel * frame->size / frame->shown].rgb;
    float amount = ((frame->flags >> 16) & 255) / 255.0;
    if (frame->cleaned != 0 && frame->view == VIEW_COLOR && amount > 0)
        rgb = sharpened(int2(pixel), rgb, amount);
    if ((frame->flags & 512) != 0 && frame->view == VIEW_COLOR)
    {
        uint code = emitterAt(pixel);
        float inv = frame->held / frame->exposure;
        if ((code & 0x80000000u) != 0)
            rgb += wide(liveSource(code)) * (((code >> 24) & 127) * (inv / 127));
        else if ((code & 0x40000000u) != 0)
            rgb += cameraSource(code);
    }
    float3 c = narrow(rgb);
    if (frame->view == VIEW_COLOR)
    {
        if ((frame->flags & FRAME_AS_IT_IS) == 0)
        {
            c = appearance(c, pixel);
            if ((frame->flags & 512) != 0)
                c = smallLights(c, pixel);
        }
        else
            c = saturate(c * frame->exposure / frame->held);
        if ((frame->flags & (FRAME_MOON_VISIBLE | FRAME_NIGHT_STARS)) != 0)
            c = lunarSky(pixel, c);
        if ((frame->flags & FRAME_NO_TABLES) == 0)
            c = screenCurve(shown(c), pixel);
        else
            c = plainCurve(c, pixel);
    }
    else if (frame->view == VIEW_PLAIN)
        c = screenCurve(onScreen(c / frame->held), pixel);
    picture[pixel] = float4(c, 1);
}
