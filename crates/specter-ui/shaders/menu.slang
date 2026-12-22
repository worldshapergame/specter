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
//
// The panel is a slab of cut crystal, THICK thick, lying DEPTH above the game's picture. Its face is frosted, but its rim
// and the small things on it (knobs, switches, plaques) are cut in polished faces that lean. Seen through such a face,
// the picture is where a ray from the eye goes after it is bent going in (Snell's law, optics.slang's `bent`), crosses
// what is left of the slab, is bent again going out of its flat back, and crosses the gap: sharp, and moved aside. Each
// wavelength is bent by its own index (optics.slang's solidIndex): where their ways part by more than a pixel they part
// into groups as rays.slang's Parting has them, each group going the way of its middle one. What a face gives back more
// than the flat face does (Fresnel, per group) is the light around, the frosted picture. All of that is done on light,
// not on what the screen shows: the screen's curve (sRGB, and finish.slang's shoulder) is undone first and done again
// after, so that only light far brighter than the rest, a lamp or the sun, shows its colours parting or a sparkle.
import optics;
import spectral;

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
// The faces the menu cuts into the crystal: how each leans across the screen (the sine of its lean, towards the side
// it falls away to, 0.5 for none), and how much of the pixel is such a polished face; frosted where none.
[[vk::binding(5, 0)]] [[vk::image_format("rgba8")]] RWTexture2D<float4> relief;
// The game's picture under the panel as it came, where there are faces: step 3 draws over the shot while its faces look
// through it.
[[vk::binding(6, 0)]] [[vk::image_format("r32ui")]] RWTexture2D<uint> still;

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
    float cut;      // how far the panel's corners are cut off, in pixels
    uint kind;      // the look (0 plain, 1 liquid, 2 caustics), and over 8 bits which parts of the glass are drawn
    float frame;    // how wide the frame is, in pixels
    float time;     // seconds since the menu opened
    float3 eye;     // where the eye is, in the shot's pixels, z towards it
    float2 tilt;    // how the glass leans towards the pointer, each way -1 to 1
    float stir;     // how much the pointer stirs the glass, 0 to 1
    float3 splash;  // where the pointer was last pressed, in the shot's pixels, and how many seconds ago
};
[[vk::push_constant]] ConstantBuffer<Push> push;

uint lookAsked() { return push.kind & 0xffu; }

// Which parts of the glass are drawn: 1 the frame (or rim), 2 the body, 4 the small things.
uint partsDrawn() { return (push.kind >> 8) & 0xffu; }

static const int RADIUS = 24;
static const float SIGMA = 10.0;

// The crystal: full lead crystal, which slows light at least 1.545 times (the European crystal glass directive,
// 69/493/EEC), 1.56 as made; its colours part as optics.slang's solidIndex says. In pixels at the menu's usual size:
// how thick the slab is, and how far above the game's picture it lies.
static const float CRYSTAL_ETA = 1.56;
static const float THICK = 10.0;
static const float DEPTH = 80.0;
// The rim: an outer face leaning 50 degrees, and inside it one leaning 22, each so wide; sines and tangents.
static const float RIM_OUTER = 4.0;
static const float RIM_INNER = 6.0;
static const float OUTER_SIN = 0.76604444;
static const float OUTER_TAN = 1.19175359;
static const float INNER_SIN = 0.37460659;
static const float INNER_TAN = 0.40402623;
static const float SQRT_HALF = 0.70710678;

// The light of what red, green and blue each are on their own, at the eight wavelengths: the spectra specter-core's
// spectral.rs `surface` gives the three, mixed so that together they make each of the three again through Bands.color
// (tests::spectra_are_specters, in paint.rs, makes them anew). White is close to eight ones.
static const float4 SPECTRUM_RED_LOW = float4(0.20204, -0.00183, -0.00207, -0.00978);
static const float4 SPECTRUM_RED_HIGH = float4(-0.01071, 0.34041, 1.00392, 1.00407);
static const float4 SPECTRUM_GREEN_LOW = float4(0.00104, 0.00245, 0.01329, 0.84998);
static const float4 SPECTRUM_GREEN_HIGH = float4(0.97244, 0.63813, 0.01032, 0.00117);
static const float4 SPECTRUM_BLUE_LOW = float4(0.99319, 0.98622, 0.94426, 0.21088);
static const float4 SPECTRUM_BLUE_HIGH = float4(0.02502, 0.01085, 0.00813, 0.00731);

Bands spectrum(float3 c)
{
    return Bands(SPECTRUM_RED_LOW * c.r + SPECTRUM_GREEN_LOW * c.g + SPECTRUM_BLUE_LOW * c.b,
        SPECTRUM_RED_HIGH * c.r + SPECTRUM_GREEN_HIGH * c.g + SPECTRUM_BLUE_HIGH * c.b);
}

// The screen's curve, undone and done again. finish.slang's shoulder brings each of the three to white ever more slowly
// from 0.7 of it on; undone, what the screen shows as white is taken as LIGHT_MOST, as far as eight bits tell apart.
static const float SHOULDER = 0.7;
static const float REST = 0.3;
static const float LIGHT_MOST = 16.0;

float3 decoded(float3 e)
{
    e = saturate(e);
    return select(e <= 0.04045, e / 12.92, pow((e + 0.055) / 1.055, 2.4));
}

float3 encoded(float3 c)
{
    c = saturate(c);
    return select(c <= 0.0031308, c * 12.92, 1.055 * pow(c, 1 / 2.4) - 0.055);
}

float3 lightOf(float3 shown)
{
    float3 c = decoded(shown);
    float3 beyond = SHOULDER - REST + REST * REST / max(1 - c, REST * REST / (LIGHT_MOST - SHOULDER + REST));
    return select(c <= SHOULDER, c, beyond);
}

float3 shownOf(float3 light)
{
    float3 c = max(light, 0);
    return encoded(select(c <= SHOULDER, c, 1 - REST * REST / (c + REST - SHOULDER)));
}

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

float3 kept(int2 at) {
    return lightOf(unpack(still[clamp(at - push.corner, int2(0), push.panel - 1)]).rgb);
}

// The game's picture as light at a point of the shot (in its pixels), between its pixels.
float3 lightAt(float2 point)
{
    float2 place = point - 0.5;
    int2 low = int2(floor(place));
    float2 part = place - float2(low);
    float3 top = lerp(kept(low), kept(low + int2(1, 0)), part.x);
    float3 bottom = lerp(kept(low + int2(0, 1)), kept(low + int2(1, 1)), part.x);
    return lerp(top, bottom, part.y);
}

// The way from the eye through a polished face of the slab, where light is `eta` times slower in it: where it lands on
// the game's picture, from straight below the face, and how much of it gets through both faces, of what gets through
// the flat face. `lean`: the face's normal across the screen, towards the side the face falls away to (the sine of its
// lean); `thick`: how much of the slab lies under the face. (The eye is taken to be far away: straight down onto the
// screen is the way it looks)
struct Passage
{
    float2 aside;
    float kept;
};

Passage passage(float2 lean, float thick, float eta)
{
    Passage way = { float2(0, 0), 0 };
    float3 face = float3(lean, -sqrt(saturate(1 - dot(lean, lean))));
    float3 inside, out;
    bent(float3(0, 0, 1), face, eta, inside);
    float on;
    float top = dielectric(-face.z, eta, on);
    float back = dielectric(inside.z, 1 / eta, on);
    if (!bent(inside, float3(0, 0, -1), 1 / eta, out))
        return way;
    float s = push.scale;
    way.aside = inside.xy * (thick * s / inside.z) + out.xy * (DEPTH * s / out.z);
    float straight = (eta - 1) / (eta + 1);
    straight *= straight;
    way.kept = saturate((1 - top) * (1 - back) / ((1 - straight) * (1 - straight)));
    return way;
}

// The light seen at `point` of the shot through a polished face (as `passage`), where `around` is the light the face
// gives back. Each wavelength bent by its own index; they go as one, or as Parting's groups of neighbours where the
// first and the last land more than a pixel apart.
float3 throughFace(float2 point, float2 lean, float thick, float3 around)
{
    // The bevels move with the flat centre of the plain panel.
    float z = sqrt(saturate(1 - dot(lean, lean)));
    return throughBands(point, tilted(float3(lean, z)).xy, thick, around).color();
}

Bands throughBands(float2 point, float2 lean, float thick, float3 around)
{
    Passage first = passage(lean, thick, solidIndex(CRYSTAL_ETA, 0));
    Passage last = passage(lean, thick, solidIndex(CRYSTAL_ETA, 7));
    uint groups = partsOver(length(first.aside - last.aside), 1.0, 8);
    Bands seen = Bands(0);
    for (uint k = 0; k < groups; k++)
    {
        uint lo = k * 8 / groups, hi = (k + 1) * 8 / groups;
        Passage way = passage(lean, thick, solidIndex(CRYSTAL_ETA, middleBand(lo, hi)));
        float3 light = lerp(around, lightAt(point + way.aside), way.kept);
        seen = seen + spectrum(light) * bandsFrom(lo, hi);
    }
    return seen;
}

// How far `at` (in the panel's pixels) is inside the panel's outline, as canvas.rs's inside_cut, and which way the
// nearest of its eight edges faces.
float outline(float2 at, out float2 out)
{
    float2 far = float2(push.panel) - at;
    float inside = at.x;
    out = float2(-1, 0);
    if (at.y < inside) { inside = at.y; out = float2(0, -1); }
    if (far.x < inside) { inside = far.x; out = float2(1, 0); }
    if (far.y < inside) { inside = far.y; out = float2(0, 1); }
    float4 corners = (float4(at.x + at.y, far.x + at.y, at.x + far.y, far.x + far.y) - push.cut) * SQRT_HALF;
    if (corners.x < inside) { inside = corners.x; out = float2(-SQRT_HALF, -SQRT_HALF); }
    if (corners.y < inside) { inside = corners.y; out = float2(SQRT_HALF, -SQRT_HALF); }
    if (corners.z < inside) { inside = corners.z; out = float2(-SQRT_HALF, SQRT_HALF); }
    if (corners.w < inside) { inside = corners.w; out = float2(SQRT_HALF, SQRT_HALF); }
    return inside;
}

// The rim's face at `at` (in the panel's pixels): how it leans, and how much of the slab lies under it there. No lean
// on the flat face inside the rim.
void rimAt(float2 at, out float2 lean, out float thick)
{
    float s = push.scale;
    float2 out;
    float inside = outline(at, out);
    float outer = RIM_OUTER * s, inner = RIM_INNER * s;
    lean = float2(0, 0);
    thick = THICK;
    if (inside < outer)
    {
        lean = out * OUTER_SIN;
        thick -= ((outer - inside) * OUTER_TAN + inner * INNER_TAN) / s;
    }
    else if (inside < outer + inner)
    {
        lean = out * INNER_SIN;
        thick -= (outer + inner - inside) * INNER_TAN / s;
    }
}

// How the frosted glass looks over the picture here, and through the polished faces where there are some.
float3 surface(int2 at, int2 place, float3 frost)
{
    float s = push.scale;
    float2 size = float2(push.panel);
    float2 middle = float2(at) + 0.5;
    float3 color = frost;
    bool around = false;
    float3 light = 0;
    // The rim, in four samples to a pixel: its faces meet in sharp edges
    float2 far = size - middle;
    float near = min(min(middle.x, middle.y), min(far.x, far.y));
    float corner = (min(min(middle.x + middle.y, far.x + middle.y), min(middle.x + far.y, far.x + far.y)) - push.cut);
    if ((partsDrawn() & 1) != 0 && min(near, corner * SQRT_HALF) < (RIM_OUTER + RIM_INNER) * s + 1)
    {
        light = lightOf(frosted(place));
        around = true;
        float2 leans[4];
        float thicks[4];
        bool one = true;
        for (uint i = 0; i < 4; i++)
        {
            rimAt(middle + float2(i & 1, i >> 1) * 0.5 - 0.25, leans[i], thicks[i]);
            one = one && all(leans[i] == leans[0]);
        }
        if (one)
        {
            // (one face, all of the pixel: its way through the middle)
            if (any(leans[0] != 0))
            {
                float thick = 0.25 * (thicks[0] + thicks[1] + thicks[2] + thicks[3]);
                color = shownOf(throughFace(float2(place) + 0.5, leans[0], thick, light));
            }
        }
        else
        {
            float3 sum = 0;
            for (uint i = 0; i < 4; i++)
            {
                float2 sub = float2(i & 1, i >> 1) * 0.5 - 0.25;
                if (all(leans[i] == 0))
                    sum += frost;
                else
                    sum += shownOf(throughFace(float2(place) + 0.5 + sub, leans[i], thicks[i], light));
            }
            color = sum * 0.25;
        }
    }
    // The small things' faces, as the menu cut them
    float4 cut = 0;
    if ((partsDrawn() & 4) != 0)
        cut = relief[at];
    if (cut.a > 0)
    {
        if (!around)
            light = lightOf(frosted(place));
        float2 lean = (cut.rg * 255 - 128) / 127;
        color = lerp(color, shownOf(throughFace(float2(place) + 0.5, lean, THICK, light)), cut.a);
    }
    return color;
}

// ---- The liquid and caustic looks ----
// All of the panel is coated metal or glass, whose colours are those of what its coat gives back at each wavelength
// (optics.slang's coated: interference in layers thinner than light's waves): of the light of a room around it, soft
// and drifting, of a small bright light, and of the game's picture around, blurred. What a clear face does not give back
// goes on through it, bent as `throughBands` has it. The glass leans a little towards the pointer.
//
// Liquid: rippling glass with a thin layer of titania that flows, rounding off at its edge as a drop of it does; the
// small things beads of titanium, coloured as it is by a layer of its oxide. Caustics: the game's own light, gathered
// by a rippling slab of titania onto a frosted sheet before it (see `caustics`).

// What a coat is: one layer of titania on titanium, or on window glass.
static const uint ON_METAL = 0;
static const uint ON_GLASS = 1;

// How far the glass leans towards the pointer at most: 8 degrees (its tangent).
static const float TILT_TAN = 0.14054083;
// How much of the colour under a plate shows through it, before the plate's frost.
static const float PLATE_MIX = 0.3;
// How much of the light going through the glass of the looks gets through: it is tinted, as smoky glass.
static const float GLASS_KEPT = 0.55;

// The room in front of the screen, which the glass gives back (what lies behind the glass is the game's picture, which
// comes through it): a soft round light 18 degrees across its middle, fading out to 36, its way going round KEY_WAY,
// DRIFT off it, once each DRIFT_TURN seconds; a small bright light 2.5 degrees across, fading out to 5; the room's
// walls, ROOM_ABOVE bright above and ROOM_BELOW below; and the screen's own light on them, GAME_SPILL of the game's
// picture round the glass. Ways as `push.eye`'s: x right, y down the screen, z towards the eye.
static const float2 KEY_WAY = float2(-0.27, -0.04);
static const float DRIFT = 0.26;
static const float DRIFT_TURN = 12.0;
static const float KEY = 1.4;
static const float KEY_COS = 0.95105652;
static const float KEY_SOFT_COS = 0.80901699;
static const float3 GLINT_WAY = float3(0.39950079, -0.44943839, 0.79900158);
static const float GLINT = 12.0;
static const float GLINT_COS = 0.99904822;
static const float GLINT_SOFT_COS = 0.99619470;
static const float ROOM_ABOVE = 0.3;
static const float ROOM_BELOW = 0.05;
static const float GAME_SPILL = 0.2;

// The liquid look, in pixels at the menu's usual size: how thick its oxide is, from FILM_THIN to FILM_THICK nanometres,
// how fast it flows, and how steep the glass's ripples are (sines) and how long.
static const float FILM_THIN = 90.0;
static const float FILM_THICK = 480.0;
static const float2 FLOW = float2(14.0, -9.0);
static const float SWELL = 0.06;
// Its edge: across the frame's width the glass rounds off, a quarter round, leaning out to RIM_LEAN (a sine) at the
// outline.
static const float RIM_LEAN = 0.9;

// What a coat gives back at each of the eight wavelengths of light coming at `upright` (the cosine of its angle to the
// normal): `size` is the layer's thickness in nanometres.
Bands coat(float upright, uint kind, float size, uint pairs)
{
    float4 low = 0, high = 0;
    for (uint band = 0; band < 8; band++)
    {
        float wave = atBand(WAVELENGTHS_LOW, WAVELENGTHS_HIGH, band);
        float titania = atBand(TITANIA_N_LOW, TITANIA_N_HIGH, band);
        float2 under = kind == ON_METAL
            ? float2(atBand(TITANIUM_N_LOW, TITANIUM_N_HIGH, band), atBand(TITANIUM_K_LOW, TITANIUM_K_HIGH, band))
            : float2(atBand(WINDOW_N_LOW, WINDOW_N_HIGH, band), 0);
        float given = coated(upright, float2(titania, size), float2(1, 0), pairs, under, wave);
        if (band < 4)
            low[band] = given;
        else
            high[band - 4] = given;
    }
    return Bands(low, high);
}

// The light coming from the way `dir`, where the game's picture around gives `around`.
Bands lightFrom(float3 dir, Bands around)
{
    float turn = push.time * (6.2831853 / DRIFT_TURN);
    float3 key = normalize(float3(KEY_WAY + DRIFT * float2(cos(turn), sin(turn)), 1));
    float shine = KEY * smoothstep(KEY_SOFT_COS, KEY_COS, dot(dir, key));
    shine += GLINT * smoothstep(GLINT_SOFT_COS, GLINT_COS, dot(dir, GLINT_WAY));
    float walls = lerp(ROOM_ABOVE, ROOM_BELOW, smoothstep(-0.5, 0.5, dir.y));
    return around * GAME_SPILL + Bands(shine + walls);
}

// A face's normal leant towards the pointer.
float3 tilted(float3 normal)
{
    return normalize(normal - float3(push.tilt * TILT_TAN, 0) * normal.z);
}

// The light a coated face shows at `point` of the shot, seen from `view` (towards the eye): what it gives back of the
// light its mirror way meets, and, if it is clear, what comes through it of the game's picture, as much as the coat and
// the glass let through.
Bands shade(float3 normal, float3 view, float2 point, Bands around, float3 aroundLight, uint kind, float size, uint pairs,
    bool clear)
{
    Bands given = coat(dot(normal, view), kind, size, pairs);
    Bands light = given * lightFrom(reflect(-view, normal), around);
    if (clear)
    {
        Bands through = throughBands(point, normal.xy, THICK, aroundLight);
        light = light + Bands(1 - given.low, 1 - given.high) * through * GLASS_KEPT;
    }
    return light;
}

// How thick the liquid look's oxide is at `at` (in menu units), in nanometres: it flows.
float filmAt(float2 at)
{
    float t = push.time;
    float2 q = at - FLOW * t;
    float wave = sin(0.013 * q.x + 1.7 * sin(0.011 * q.y + 0.31 * t) + 0.21 * t)
        + sin(0.010 * q.y - 1.3 * sin(0.015 * q.x - 0.27 * t) - 0.17 * t);
    return lerp(FILM_THIN, FILM_THICK, 0.5 + 0.25 * wave);
}

// How the liquid look's glass slopes at `at` (in menu units): three ripples going their own ways.
float2 swellAt(float2 at)
{
    float t = push.time;
    float2 slope = float2(0.83, 0.55) * cos(dot(at, float2(0.034, 0.022)) + 0.9 * t);
    slope += float2(-0.45, 0.89) * cos(dot(at, float2(-0.019, 0.038)) - 0.7 * t);
    slope += float2(0.98, -0.20) * cos(dot(at, float2(0.051, -0.010)) + 1.3 * t);
    return SWELL * slope;
}

float3 liquid(int2 at, int2 place, float3 frost, float4 cut)
{
    float s = push.scale;
    float2 p = float2(at) + 0.5;
    float2 point = float2(place) + 0.5;
    float3 view = normalize(push.eye - float3(point, 0));
    float3 aroundLight = lightOf(frost);
    Bands around = spectrum(aroundLight);
    float film = filmAt(p / s);
    Bands light = spectrum(aroundLight);
    // (the ripples, and round the edge the glass rounding off: one face, leaning both ways)
    float2 lean = float2(0, 0);
    bool lit = false;
    if ((partsDrawn() & 2) != 0)
    {
        lean = -swellAt(p / s);
        lit = true;
    }
    float2 out;
    float near = outline(p, out);
    if ((partsDrawn() & 1) != 0 && near < push.frame)
    {
        float edge = 1 - max(near, 0) / push.frame;
        lean = lerp(lean, out * RIM_LEAN, edge);
        lit = true;
    }
    if (lit)
    {
        float3 normal = tilted(float3(lean, sqrt(saturate(1 - dot(lean, lean)))));
        light = shade(normal, view, point, around, aroundLight, ON_GLASS, film, 1, true);
    }
    if ((partsDrawn() & 4) != 0 && cut.a > 0)
    {
        float2 lean = (cut.rg * 255 - 128) / 127;
        float3 normal = tilted(float3(lean, sqrt(saturate(1 - dot(lean, lean)))));
        Bands bead = shade(normal, view, point, around, aroundLight, ON_METAL, film * 0.8 + 40, 1, false);
        light = light * (1 - cut.a) + bead * cut.a;
    }
    return light.color();
}

// The caustic look. The game's light comes out of the screen through a slab of titania whose face ripples, onto a thin
// frosted sheet before it, which the eye sees. Where the ripples gather the light the sheet glows, where they spread it
// the sheet is dim; each wavelength is bent by its own index, so the lines where light gathers part into colours. Seen
// through the sheet the game wavers, smoky. The face also gives back the room. As the pointer moves it stirs the face,
// a press sends a ring of ripples out from where it was, and round the edge the slab takes in the game's light around
// the panel and glows with it.
//
// A ripple is given by how hard it gathers light: what its face does to the sheet at its steepest bend, against the
// sheet's distance (1 brings parallel light to a line on the sheet). In pixels at the menu's usual size, each of
// WAVES: its way (x, y), its length and how fast it goes; then how hard each of them gathers.
static const float4 WAVES[4] = {
    float4(0.8, 0.6, 150.0, 22.0),
    float4(-0.5, 0.8660254, 110.0, 17.0),
    float4(0.9659258, -0.2588190, 84.0, 27.0),
    float4(-0.9063078, -0.4226183, 63.0, 14.0),
};
static const float4 WAVE_GATHER = float4(0.45, 0.4, 0.35, 0.3);
// The pointer's ripples: their length, speed, how far out they reach (to 1/e), and how hard they gather still and stirred.
static const float RIPPLE_LONG = 30.0;
static const float RIPPLE_SPEED = 70.0;
static const float RIPPLE_REACH = 90.0;
static const float RIPPLE_STILL = 0.3;
static const float RIPPLE_STIRRED = 1.2;
// A press's ring: its ripples' length, how fast it goes out, how wide it is, how long it takes to calm (to 1/e), and
// how hard it gathers.
static const float SPLASH_RIPPLE = 22.0;
static const float SPLASH_SPEED = 260.0;
static const float SPLASH_WIDE = 18.0;
static const float SPLASH_CALM = 0.9;
static const float SPLASH_GATHER = 1.6;
// The sheet: how much light it gathers at most, from where its lines would be sharp (1/SHEET_SOFT), and how much of the
// game's light reaches it as caustics, and as the game seen through it.
static const float SHEET_SOFT = 0.12;
static const float GATHERED = 0.75;
static const float SEEN = 0.3;
// How steep the face is against how far its light lands aside (a sine for each pixel); the slab's edge: how far it
// takes in light from (beyond the frame), how much of it glows out, and how far the view through it bends outwards.
static const float FACE_STEEP = 0.012;
static const float EDGE_REACH = 8.0;
static const float EDGE_GLOW = 1.1;
static const float EDGE_BEND = 14.0;

// What a ripple of the face does at a point, as `gather` adds them up: how far (in pixels at the usual size) light lands
// aside on the sheet, and how the landing places spread (the bend: xx, yy and xy, the sheet's distance taken as 1).
struct Gather
{
    float2 aside;
    float3 bend;
};

// A straight ripple: its way, its wavenumber (radians a pixel), its phase here, and how hard it gathers.
void straight(inout Gather g, float2 way, float wavenumber, float phase, float hard)
{
    g.aside += way * (hard / wavenumber * cos(phase));
    g.bend -= float3(way * way, way.x * way.y) * (hard * sin(phase));
}

// A round ripple about a middle `off` away: its wavenumber, phase here, and how hard it gathers here.
void ringed(inout Gather g, float2 off, float wavenumber, float phase, float hard)
{
    float far = max(length(off), 1e-3);
    float2 way = off / far;
    float slope = hard / wavenumber * cos(phase);
    float curve = -hard * sin(phase);
    g.aside += way * slope;
    float3 along = float3(way * way, way.x * way.y);
    g.bend += along * curve + (float3(1, 1, 0) - along) * (slope / far);
}

// The face's ripples at `at` (in pixels at the usual size, `pointer` and the press's place likewise).
Gather gather(float2 at, float2 pointer, float3 splash)
{
    Gather g = { float2(0, 0), float3(0, 0, 0) };
    float t = push.time;
    if ((partsDrawn() & 2) != 0)
    {
        for (uint k = 0; k < 4; k++)
        {
            float wavenumber = 6.2831853 / WAVES[k].z;
            float phase = wavenumber * (dot(at, WAVES[k].xy) - WAVES[k].w * t) + 1.7 * k;
            straight(g, WAVES[k].xy, wavenumber, phase, WAVE_GATHER[k]);
        }
    }
    float2 off = at - pointer;
    float far = length(off);
    if (pointer.x > -1e3 && far < RIPPLE_REACH * 4)
    {
        float wavenumber = 6.2831853 / RIPPLE_LONG;
        float fade = smoothstep(0.0, 12.0, far) * exp(-far / RIPPLE_REACH);
        ringed(g, off, wavenumber, wavenumber * (far - RIPPLE_SPEED * t),
            fade * lerp(RIPPLE_STILL, RIPPLE_STIRRED, push.stir));
    }
    float2 from = at - splash.xy;
    float reached = splash.z * SPLASH_SPEED;
    float past = (length(from) - reached) / SPLASH_WIDE;
    if (splash.z < 4 * SPLASH_CALM && abs(past) < 3)
    {
        float wavenumber = 6.2831853 / SPLASH_RIPPLE;
        float hard = SPLASH_GATHER * exp(-past * past - splash.z / SPLASH_CALM) * smoothstep(0.0, 12.0, length(from));
        ringed(g, from, wavenumber, wavenumber * (length(from) - reached), hard);
    }
    return g;
}

float3 caustics(int2 at, int2 place, float3 frost, float4 cut)
{
    float s = push.scale;
    float2 p = float2(at) + 0.5;
    float2 point = float2(place) + 0.5;
    float3 view = normalize(push.eye - float3(point, 0));
    float3 aroundLight = lightOf(frost);
    Bands around = spectrum(aroundLight);
    float2 corner = float2(push.corner);
    float2 pointer = float2(-1e4, -1e4);
    if (push.cursor.x >= 0)
        pointer = (push.cursor - corner) / s;
    Gather g = gather(p / s, pointer, float3((push.splash.xy - corner) / s, push.splash.z));
    float2 lean = g.aside * FACE_STEEP;
    float2 aside = g.aside * s;
    // (round the edge: the face leans out, the view bends out, and the game's light around comes in)
    float2 out;
    float near = outline(p, out);
    float edge = 0;
    if ((partsDrawn() & 1) != 0 && near < push.frame)
    {
        edge = 1 - max(near, 0) / push.frame;
        lean = lerp(lean, out * RIM_LEAN, edge);
        aside += out * (EDGE_BEND * s * edge);
    }
    // (how much each wavelength gathers: its own index, against the middle one's)
    float3 b = g.bend;
    Bands gathered = Bands(0);
    for (uint band = 0; band < 8; band++)
    {
        float r = (atBand(TITANIA_N_LOW, TITANIA_N_HIGH, band) - 1) / (TITANIA_N_HIGH.x - 1);
        float spread = (1 + r * b.x) * (1 + r * b.y) - r * r * b.z * b.z;
        float most = rsqrt(spread * spread + SHEET_SOFT * SHEET_SOFT);
        if (band < 4)
            gathered.low[band] = most;
        else
            gathered.high[band - 4] = most;
    }
    float3 behind = lightOf(frosted(int2(floor(point + aside))));
    Bands light = spectrum(behind) * gathered * GATHERED + spectrum(lightAt(point + aside * 0.5)) * SEEN;
    if (edge > 0)
    {
        float3 beyond = lightOf(frosted(int2(floor(point + out * (push.frame + EDGE_REACH * s)))));
        light = light + spectrum(beyond) * (EDGE_GLOW * edge * edge);
    }
    float3 normal = tilted(float3(lean, sqrt(saturate(1 - dot(lean, lean)))));
    float on;
    float given = dielectric(dot(normal, view), atBand(TITANIA_N_LOW, TITANIA_N_HIGH, 4), on);
    light = light + lightFrom(reflect(-view, normal), around) * given;
    if ((partsDrawn() & 4) != 0 && cut.a > 0)
    {
        float2 part = (cut.rg * 255 - 128) / 127 + lean * 0.5;
        float3 face = tilted(float3(part, sqrt(saturate(1 - dot(part, part)))));
        Bands gem = shade(face, view, point, around, aroundLight, ON_GLASS, 0, 1, true);
        light = light * (1 - cut.a) + gem * cut.a;
    }
    return light.color();
}

// The liquid or caustic look's glass here, with plates under the words.
float3 looked(int2 at, int2 place, float3 frost)
{
    float4 cut = relief[at];
    float3 light;
    if (lookAsked() == 1)
        light = liquid(at, place, frost, cut);
    else
        light = caustics(at, place, frost, cut);
    float3 shown = shownOf(light);
    // (frosted one way, as the plain look's glass, with a little of the colour under it)
    if (cut.b > 0)
        shown = lerp(shown, glass(lerp(frost, shown, PLATE_MIX)), cut.b);
    return shown;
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
    float3 frost = frosted(place);
    float3 glassy;
    if (lookAsked() == 0)
    {
        float3 body = frost;
        if ((partsDrawn() & 2) != 0)
        {
            float2 point = float2(place) + 0.5;
            float3 view = normalize(push.eye - float3(point, 0));
            float3 normal = tilted(float3(0, 0, 1));
            // An uncoated dielectric. Keep the centre frosted, the bevel
            // polished and the text on top of both. No liquid film.
            float ignored;
            float r = dielectric(saturate(dot(view, normal)), CRYSTAL_ETA, ignored);
            Passage way = passage(normal.xy, THICK, CRYSTAL_ETA);
            float3 diffuse = lightOf(frosted(int2(floor(point + way.aside))));
            Bands reflected = lightFrom(reflect(-view, normal), spectrum(diffuse));
            Bands clear = throughBands(point, normal.xy, THICK, diffuse);
            Bands transmitted = spectrum(diffuse) * 0.79 + clear * 0.21;
            body = shownOf((transmitted * (1 - r) + reflected * r).color());
        }
        glassy = surface(at, place, glass(body));
    }
    else
        glassy = looked(at, place, frost);
    float3 backdrop = lerp(sharp, glassy, cover);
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
