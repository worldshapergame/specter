// Specter's menu over the game, in four steps over the part of the screen it lies on:
//   0  a quarter of the game's picture, each pixel the even mean of a 4x4 square of it;
//   1  that blurred along x, 2  along y (a dense Gaussian, sigma 10 quarter pixels, out to 24);
//   3  the glass: the blurred picture behind the panel, and the ink on it, with the cursor.
//
// The glass is what lies behind the panel, blurred, as in WorldShaper (shaders/ui/ui_ink.slang there), and the menu has
// no colour of its own. Its ink is grey. Where WorldShaper inverts each pixel, here the whole panel goes one way:
// smoky glass with light ink, or milky glass with dark ink, picked from the mean brightness behind the panel and eased.
// A rule pixel by pixel that stays smooth must meet a backdrop of its own ink's brightness somewhere, and the text
// there is lost; one way for the panel never does. All of it works on the screen's encoded values, as they are shown.
//
// Step 0 also adds up the brightness behind the panel, for the CPU to pick the way from four frames later.

// The game's picture where the menu lies, four bytes to a pixel as the screen keeps them; written back in place.
[[vk::binding(0, 0)]] [[vk::image_format("r32ui")]] RWTexture2D<uint> shot;
// A quarter of it, and blurred both ways in the end.
[[vk::binding(1, 0)]] [[vk::image_format("rgba16f")]] RWTexture2D<float4> small;
// Blurred along x only.
[[vk::binding(2, 0)]] [[vk::image_format("rgba16f")]] RWTexture2D<float4> along;
// What the menu draws, each channel a coverage: ink, a stated hue, the rim, and the glass itself.
[[vk::binding(3, 0)]] [[vk::image_format("rgba8")]] RWTexture2D<float4> intent;
// For each of the CPU's slots: the brightness behind the panel added up in 1024ths, and how many quarter pixels.
[[vk::binding(4, 0)]] RWStructuredBuffer<uint> seen;

struct Push {
    int2 size;      // of the shot
    int2 quarter;   // of the small pictures
    int2 corner;    // where the panel's top left lies in the shot
    int2 panel;     // its size: the intent's
    float2 cursor;  // its tip, in the shot's pixels; x below 0: none
    uint mode;
    uint packing;   // 0 B8G8R8A8, 1 R8G8B8A8, 2 A2R10G10B10, 3 A2B10G10R10
    float3 stated;  // the stated hue (the refusal's red), encoded
    float frost;    // how much of the glass there is, 0 to 1
    float scale;    // pixels to the cursor's unit
    uint slot;      // where in `seen` this frame adds up
    float light;    // the glass's way, 0 smoky to 1 milky
};
[[vk::push_constant]] ConstantBuffer<Push> push;

static const int RADIUS = 24;
static const float SIGMA = 10.0;

// Weighted quadratic mean of the encoded channels: a plain weighted mean is wrong for saturated colours.
float luma(float3 encoded) {
    return sqrt(dot(encoded * encoded, float3(0.2126, 0.7152, 0.0722)));
}

// Smoke: above 0.3 brightness is absorbed, towards 0.45 at most; the hue is kept. Never darker for a brighter backdrop.
float3 smoked(float3 backdrop, float here) {
    float want = here < 0.3 ? here : 0.45 - 0.15 * exp((0.3 - here) / 0.15);
    return backdrop * (want / max(here, 1e-4));
}

// Milk: below 0.7 white is scattered in, towards 0.55 at least; the hue pales as through milky glass.
float3 milky(float3 backdrop, float here) {
    float want = here > 0.7 ? here : 0.55 + 0.15 * exp((here - 0.7) / 0.15);
    return 1.0 - (1.0 - backdrop) * ((1.0 - want) / max(1.0 - here, 1e-4));
}

float3 glass(float3 backdrop) {
    float here = luma(backdrop);
    return lerp(smoked(backdrop, here), milky(backdrop, here), push.light);
}

// The ink: grey, near white on smoke and near black on milk, with a little of the backdrop's brightness taken off
// either way. On glass of either kind it stands at least 0.41 from what lies under it.
float3 ink(float3 backdrop) {
    return 1.0 - 0.7 * push.light - 0.3 * luma(backdrop);
}

// A stated hue keeps its colour at the brightness that stands out from the glass, with chroma left to spend.
float3 ink_tinted(float3 tint) {
    float want = lerp(0.78, 0.25, push.light);
    return saturate(tint * (want / max(luma(tint), 1e-4)));
}

float4 unpack(uint raw) {
    float4 bytes = float4(raw & 255, (raw >> 8) & 255, (raw >> 16) & 255, raw >> 24) / 255.0;
    float4 tens = float4(raw & 1023, (raw >> 10) & 1023, (raw >> 20) & 1023, 0) / 1023.0;
    tens.a = float(raw >> 30) / 3.0;
    switch (push.packing) {
    case 0: return bytes.zyxw;
    case 1: return bytes;
    case 2: return tens.zyxw;
    default: return tens;
    }
}

// Keeps the alpha that was there.
uint pack(float3 color, uint raw) {
    color = saturate(color);
    uint3 b = uint3(color * 255.0 + 0.5);
    uint3 t = uint3(color * 1023.0 + 0.5);
    switch (push.packing) {
    case 0: return (raw & 0xff000000u) | (b.r << 16) | (b.g << 8) | b.b;
    case 1: return (raw & 0xff000000u) | (b.b << 16) | (b.g << 8) | b.r;
    case 2: return (raw & 0xc0000000u) | (t.r << 20) | (t.g << 10) | t.b;
    default: return (raw & 0xc0000000u) | (t.b << 20) | (t.g << 10) | t.r;
    }
}

float3 read(int2 at) {
    return unpack(shot[clamp(at, int2(0), push.size - 1)]).rgb;
}

float3 soft(int2 at) {
    return small[clamp(at, int2(0), push.quarter - 1)].rgb;
}

// The blurred picture where a pixel of the shot lies: the centre of a quarter pixel is the centre of its 4x4 square.
float3 frosted(int2 at) {
    float2 place = (float2(at) + 0.5) * 0.25 - 0.5;
    int2 low = int2(floor(place));
    float2 part = place - float2(low);
    float3 top = lerp(soft(low), soft(low + int2(1, 0)), part.x);
    float3 bottom = lerp(soft(low + int2(0, 1)), soft(low + int2(1, 1)), part.x);
    return lerp(top, bottom, part.y);
}

// How far a point is from the arrow of the cursor, in its units; less than 0 inside.
static const int CORNERS = 7;
static const float2 ARROW[CORNERS] = {
    float2(0.0, 0.0), float2(0.0, 16.5), float2(4.0, 12.8), float2(6.9, 19.0),
    float2(9.4, 17.9), float2(6.6, 11.9), float2(11.6, 11.6),
};

float arrow(float2 point) {
    float nearest = dot(point - ARROW[0], point - ARROW[0]);
    float side = 1.0;
    for (int i = 0, j = CORNERS - 1; i < CORNERS; j = i, i++) {
        float2 edge = ARROW[j] - ARROW[i];
        float2 to = point - ARROW[i];
        float2 off = to - edge * clamp(dot(to, edge) / dot(edge, edge), 0.0, 1.0);
        nearest = min(nearest, dot(off, off));
        bool3 crossing = bool3(point.y >= ARROW[i].y, point.y < ARROW[j].y, edge.x * to.y > edge.y * to.x);
        if (all(crossing) || all(!crossing)) {
            side = -side;
        }
    }
    return side * sqrt(nearest);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 thread: SV_DispatchThreadID) {
    int2 at = int2(thread.xy);
    if (push.mode == 0) {
        if (any(at >= push.quarter)) {
            return;
        }
        float3 sum = 0.0;
        for (int y = 0; y < 4; y++) {
            for (int x = 0; x < 4; x++) {
                sum += read(at * 4 + int2(x, y));
            }
        }
        small[at] = float4(sum / 16.0, 1.0);
        int2 centre = at * 4 + 2;
        bool behind = all(centre >= push.corner) && all(centre < push.corner + push.panel);
        uint added = WaveActiveSum(behind ? uint(luma(sum / 16.0) * 1024.0 + 0.5) : 0u);
        uint counted = WaveActiveCountBits(behind);
        if (WaveIsFirstLane() && counted > 0) {
            InterlockedAdd(seen[push.slot * 2], added);
            InterlockedAdd(seen[push.slot * 2 + 1], counted);
        }
        return;
    }
    if (push.mode <= 2) {
        if (any(at >= push.quarter)) {
            return;
        }
        int2 step = push.mode == 1 ? int2(1, 0) : int2(0, 1);
        float3 sum = 0.0;
        float total = 0.0;
        for (int i = -RADIUS; i <= RADIUS; i++) {
            float weight = exp(-0.5 * float(i * i) / (SIGMA * SIGMA));
            int2 from = clamp(at + step * i, int2(0), push.quarter - 1);
            sum += weight * (push.mode == 1 ? small[from].rgb : along[from].rgb);
            total += weight;
        }
        if (push.mode == 1) {
            along[at] = float4(sum / total, 1.0);
        } else {
            small[at] = float4(sum / total, 1.0);
        }
        return;
    }
    if (any(at >= push.panel)) {
        return;
    }
    int2 place = push.corner + at;
    uint raw = shot[place];
    float3 sharp = unpack(raw).rgb;
    float4 mark = intent[at];
    float cover = mark.a * push.frost;
    float3 backdrop = lerp(sharp, glass(frosted(place)), cover);
    // The rim lies on the glass and takes no part in what the ink is
    float3 base = lerp(backdrop, ink(backdrop), mark.b);
    float inked = saturate(mark.r + mark.g);
    float stated = mark.g / max(inked, 1e-4);
    float3 color = lerp(base, lerp(ink(backdrop), ink_tinted(push.stated), stated), inked);
    if (push.cursor.x >= 0.0) {
        float away = arrow((float2(place) + 0.5 - push.cursor) / push.scale) * push.scale;
        float inside = saturate(0.5 - away);
        float edge = saturate(1.7 - away) - inside;
        float3 drawn = ink(backdrop);
        color = lerp(color, 1.0 - drawn, edge);
        color = lerp(color, drawn, inside);
    }
    // Less than a step of the screen's, so that the smooth glass shows no bands; none where there is no glass
    float noise = frac(52.9829189 * frac(dot(float2(place), float2(0.06711056, 0.00583715))));
    float step = push.packing >= 2 ? 1.0 / 1023.0 : 1.0 / 255.0;
    color += (noise - 0.5) * step * cover;
    shot[place] = pack(color, raw);
}
