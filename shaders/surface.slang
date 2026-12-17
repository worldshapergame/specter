// What a surface does with the light that falls on it: some it gives back as from a mirror, or from many tiny ones that
// lean a little this way and that (GGX: Walter and others, 2007; Heitz, 2014 and 2018), the more the flatter it is looked
// at: clear things as Fresnel has it (to within 2 parts in 100, optics.slang's `fitted`), metals by Schlick's curve
// (1994) less Hoffman's term (2023); of the rest, what its colour says, evenly to all sides.
import scene;
import spectral;
import random;
import optics;

// Made by specter-core's gloss.rs: across the square root of the cosine looked from, down how rough it is
[[vk::binding(14, 0)]] Texture2D<float4> glossTable;
static const float GLOSS_STEPS = 32;

// What is smoother than this mirrors by itself, with a ray of its own.
static const float POLISHED = 0.3;

// How much it gives back the flattest light of all. Anything does all of that, even ice, which gives back 1.75% of what
// falls on it straight, the least of all solids and fluids. What is said to give back less is not one surface but many,
// standing up with gaps in between, as grass: what could mirror the sky at the eye is hidden among the others.
float flattest(float reflects)
{
    return saturate(reflects * (1 / 0.0175));
}

// What comes back of evenly bright surroundings, of each of the curves that what a surface gives back is made of (as
// optics.slang's `fitted` has them): x, for each part given back of light falling straight, by Schlick's curve; y, what
// besides; z, Hoffman's term; w, `besides`.
float4 glossOf(Gloss gloss, float upright)
{
    float2 at = float2(sqrt(saturate(upright)), gloss.rough) * ((GLOSS_STEPS - 1) / GLOSS_STEPS) + 0.5 / GLOSS_STEPS;
    return glossTable.SampleLevel(within, at, 0);
}

// What comes back of evenly bright surroundings from a clear thing that gives back `straight` of light falling straight on
// it, from those numbers: the same sum as `fitted`, over all its tiny mirrors.
float clearBack(float straight, float4 all)
{
    float2 parts = fittedParts(straight);
    return saturate(straight * all.x + flattest(straight) * (all.y + parts.x * all.z + parts.y * all.w));
}

// How much of evenly bright surroundings comes back as from a mirror.
float givenBack(Gloss gloss, float upright)
{
    return gloss.reflects > 0 ? clearBack(gloss.reflects, glossOf(gloss, upright)) : 0;
}

// Made by specter-core's metals.rs: across how much of its colour is red, down how much is blue; under that the same for
// Hoffman's term, for metals of each of so many brightnesses
[[vk::binding(15, 0)]] Texture2D<float4> metalsLow;
[[vk::binding(16, 0)]] Texture2D<float4> metalsHigh;
static const float METAL_STEPS = 64;
static const float METAL_MOST = 4;
static const float METAL_DROPS_FROM = 0.5;
static const float METAL_BRIGHTS = 4;
static const float METAL_BRIGHT_STEP = 0.75;

// What bare metal of this colour gives back of light that falls straight on it; and `drop`, how much less than Schlick's
// curve it gives back where Hoffman's term is most, for each part of that.
Bands metalBands(float3 color, out Bands drop)
{
    float all = color.r + color.g + color.b;
    float2 at = color.rb / max(all, 1e-6) * (METAL_STEPS - 1) + 0.5;
    float high = (1 + METAL_BRIGHTS) * METAL_STEPS;
    float place = clamp(all / METAL_BRIGHT_STEP - 1, 0, METAL_BRIGHTS - 1);
    float first = min(floor(place), METAL_BRIGHTS - 2);
    float2 one = float2(at.x / METAL_STEPS, (at.y + (1 + first) * METAL_STEPS) / high);
    float2 other = float2(one.x, one.y + METAL_STEPS / high);
    float part = place - first;
    drop = Bands(lerp(metalsLow.SampleLevel(within, one, 0), metalsLow.SampleLevel(within, other, 0), part),
        lerp(metalsHigh.SampleLevel(within, one, 0), metalsHigh.SampleLevel(within, other, 0), part));
    drop = Bands(drop.low * METAL_MOST - METAL_DROPS_FROM, drop.high * METAL_MOST - METAL_DROPS_FROM);
    float2 top = float2(one.x, at.y / high);
    float by = all * METAL_MOST;
    // (and under the darkest there still is something smooth)
    return Bands(clamp(metalsLow.SampleLevel(within, top, 0) * by, 0.04, 1),
        clamp(metalsHigh.SampleLevel(within, top, 0) * by, 0.04, 1));
}

// Makes a gloss that of something which is partly bare metal in this colour; and tells how much there is of each
// wavelength of what it gives back as from a mirror, for each that there would be if it was no metal and as bright.
// What goes to and fro between the tiny mirrors comes out in the end too, but for what the metal takes each time
// (Turquin, "Practical multiple scattering compensation for microfacet models", 2019).
Bands asMetal(inout Gloss gloss, float3 color, float upright)
{
    Bands drop;
    Bands bare = metalBands(color, drop);
    Bands straight = bare * gloss.metal + Bands(gloss.reflects * (1 - gloss.metal));
    Bands less = bare * drop * gloss.metal;
    gloss.reflects = straight.brightness();
    float4 both = glossOf(gloss, upright);
    float besides = both.y * flattest(gloss.reflects);
    float all = both.x + besides;
    Bands once = straight * both.x + Bands(besides) + less * (-both.z);
    Bands more = straight * (1 / max(all, 0.01) - 1) + Bands(1);
    return once * more * (1 / max(clearBack(gloss.reflects, both), 1e-4));
}

// The same for a pane, that has two such sides: what the far one gives back comes out again, but for what the near one
// keeps in, and what the glass takes on the way in between. `kept`: of what is not given back, what gets through.
// (What comes back is weighed by what the glass keeps of all wavelengths at once: for window glass that is off by under 5
// parts in 10000 of the light. What gets through goes to and fro inside at each wavelength by itself: aslant, the glass
// keeps much less of the wavelengths it takes most)
float givenBackByPane(Gloss gloss, float upright, out Bands kept)
{
    kept = Bands(1);
    if (gloss.reflects <= 0)
        return 0;
    float once = givenBack(gloss, upright);
    Bands inside = windowKept(upright, indexOf(gloss.reflects));
    float k = inside.brightness();
    float twice = once * once;
    float back = once + (1 - once) * (1 - once) * once * k * k / max(1 - twice * k * k, 1e-6);
    float4 low = inside.low / max(1 - twice * inside.low * inside.low, 1e-6);
    float4 high = inside.high / max(1 - twice * inside.high * inside.high, 1e-6);
    kept = Bands(low, high) * ((1 - once) * (1 - once) / max(1 - back, 1e-6));
    return back;
}

// And without what gets through, for which what the glass keeps of all wavelengths will do.
float givenBackByPane(Gloss gloss, float upright)
{
    if (gloss.reflects <= 0)
        return 0;
    float once = givenBack(gloss, upright);
    float k = windowKeptAbout(upright, indexOf(gloss.reflects));
    return once + (1 - once) * (1 - once) * once * k * k / max(1 - once * once * k * k, 1e-6);
}

// How much of light falling on a pane at `upright` gets through it, all wavelengths at once.
float throughPane(Gloss gloss, float upright)
{
    if (gloss.reflects <= 0)
        return 1;
    float once = givenBack(gloss, upright);
    float k = windowKeptAbout(upright, indexOf(gloss.reflects));
    return (1 - once) * (1 - once) * k / max(1 - once * once * k * k, 1e-6);
}

// How much of a surface's own light gets out. It comes from under what mirrors; but metal shines by itself.
float letsOut(Gloss gloss, bool pane, float upright)
{
    return 1 - (1 - gloss.metal) * (pane ? givenBackByPane(gloss, upright) : givenBack(gloss, upright));
}

// A surface that is looked at from somewhere.
// One of the tiny mirrors of a surface that lean `lean` about its `normal` (alpha in those papers), picked as often as it
// is seen from `view` (Dupuy and Benyoub, 2023: those that can be seen from there are a part of a ball)
float3 seenFacet(float3 normal, float3 view, float lean, float2 random)
{
    float3x3 axes = around(normal);
    float3 from = mul(axes, view);
    float3 stretched = normalize(float3(from.xy * lean, max(from.z, 0.002)));
    float z = (1 - random.y) * (1 + stretched.z) - stretched.z;
    float angle = 2 * PI * random.x;
    float flat = sqrt(saturate(1 - z * z));
    float3 middle = float3(flat * cos(angle), flat * sin(angle), z) + stretched;
    return normalize(mul(normalize(float3(middle.xy * lean, max(middle.z, 1e-6))), axes));
}

struct Skin
{
    float3 normal;
    float3 view;   // the way to where it is looked at from
    float upright; // the cosine between the two
    float lean;    // how much the tiny mirrors lean: alpha in those papers
    float reflects;
    // How bright what it gives back is to whom it matters, if all light did come back: evenly, and as from a mirror
    float even;
    float clear;

    static Skin of(float3 normal, float3 view, Gloss gloss, float even, float clear)
    {
        Skin skin;
        skin.normal = normal;
        skin.view = view;
        skin.upright = max(dot(normal, view), 0.002);
        skin.lean = max(gloss.rough * gloss.rough, 2e-4);
        skin.reflects = gloss.reflects;
        skin.even = even;
        skin.clear = gloss.reflects > 0 ? clear : 0;
        return skin;
    }

    // One that gives back all light evenly
    static Skin matt(float3 normal)
    {
        Skin skin = {};
        skin.normal = normal;
        skin.view = normal;
        skin.upright = 1;
        skin.lean = 1;
        skin.even = 1;
        return skin;
    }

    // How many of the tiny mirrors lean this way
    static float many(float3 normal, float3 middle, float lean)
    {
        // (1 - cos^2, without the loss of what little there is of it)
        float3 aside = cross(normal, middle);
        float straight = dot(normal, middle);
        float a = lean * straight;
        float spread = a * a + dot(aside, aside);
        float part = lean / max(spread, 1e-20);
        return part * part / PI;
    }

    static float hidden(float upright, float lean)
    {
        return sqrt(lean * lean + (1 - lean * lean) * upright * upright);
    }

    float ofAll(float met)
    {
        return fitted(met, reflects, flattest(reflects));
    }

    // About as much, by Schlick's curve: enough to tell which light matters more, for much less work
    float ofAllAbout(float met)
    {
        float less = saturate(1 - met);
        float square = less * less;
        return reflects + (flattest(reflects) - reflects) * square * square * less;
    }

    float mirrors(float3 along, float wide, bool about)
    {
        float falls = dot(normal, along);
        if (falls <= 0 || clear <= 0)
            return 0;
        float3 middle = normalize(along + view);
        float wider = lean + 0.5 * wide;
        float seen = 0.5 / max(falls * hidden(upright, lean) + upright * hidden(falls, lean), 1e-6);
        float met = dot(middle, view);
        return many(normal, middle, wider) * seen * (about ? ofAllAbout(met) : ofAll(met));
    }

    // How bright it is for each brightness of light from there as from a mirror. `wide`: half the angle of what it comes
    // from, which is taken for leaning more
    float mirrors(float3 along, float wide)
    {
        return mirrors(along, wide, false);
    }

    // How much light from there matters, all in all, about: for picking one light of many by it, as each is then
    // weighed by what it really brings.
    float worth(float3 along, float wide)
    {
        return even / PI + clear * mirrors(along, wide, true);
    }

    // How likely `glance` goes there
    float chance(float3 along)
    {
        float3 middle = normalize(along + view);
        return many(normal, middle, lean) / (2 * (upright + hidden(upright, lean)));
    }

    // A way that light comes from to be given back as from a mirror, and how much of it is; 0: none.
    float3 glance(float2 random, out float share)
    {
        float3 middle = seenFacet(normal, view, lean, random);
        float met = dot(middle, view);
        float3 along = normalize(2 * met * middle - view);
        float falls = dot(normal, along);
        share = 0;
        if (falls > 0 && met > 0)
        {
            float back = falls * hidden(upright, lean);
            share = ofAll(met) * falls * (upright + hidden(upright, lean)) / (back + upright * hidden(falls, lean));
        }
        return along;
    }
};
