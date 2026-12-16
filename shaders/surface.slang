// What a surface does with the light that falls on it: some it gives back as from a mirror, or from many tiny ones that
// lean a little this way and that (GGX: Walter and others, 2007; Heitz, 2014 and 2018), the more the flatter it is looked
// at (Schlick, 1994); of the rest, what its colour says, evenly to all sides.
import scene;
import spectral;
import random;

// Made by specter-core's gloss.rs: across the square root of the cosine looked from, down how rough it is
[[vk::binding(14, 0)]] Texture2D<float2> glossTable;
static const float GLOSS_STEPS = 32;

// What is smoother than this mirrors by itself, with a ray of its own.
static const float POLISHED = 0.3;

// How much it gives back the flattest light of all. Anything does all of that, even water, which gives back 2% of what
// falls on it straight. What is said to give back less than any solid or fluid is not one surface but many, standing up
// with gaps in between, as grass: what could mirror the sky at the eye is hidden among the others.
float flattest(float reflects)
{
    return saturate(reflects * 50);
}

float2 glossOf(Gloss gloss, float upright)
{
    float2 at = float2(sqrt(saturate(upright)), gloss.rough) * ((GLOSS_STEPS - 1) / GLOSS_STEPS) + 0.5 / GLOSS_STEPS;
    return glossTable.SampleLevel(within, at, 0);
}

// How much of evenly bright surroundings comes back as from a mirror.
float givenBack(Gloss gloss, float upright)
{
    float2 both = glossOf(gloss, upright);
    return gloss.reflects > 0 ? saturate(gloss.reflects * both.x + flattest(gloss.reflects) * both.y) : 0;
}

// Made by specter-core's metals.rs: across how much of its colour is red, down how much is blue
[[vk::binding(15, 0)]] Texture2D<float4> metalsLow;
[[vk::binding(16, 0)]] Texture2D<float4> metalsHigh;
static const float METAL_STEPS = 64;
static const float METAL_MOST = 4;

// What bare metal of this colour gives back of light that falls straight on it.
Bands metalBands(float3 color)
{
    float all = color.r + color.g + color.b;
    float2 at = color.rb / max(all, 1e-6) * ((METAL_STEPS - 1) / METAL_STEPS) + 0.5 / METAL_STEPS;
    float by = all * METAL_MOST;
    // (and under the darkest there still is something smooth)
    return Bands(clamp(metalsLow.SampleLevel(within, at, 0) * by, 0.04, 1),
        clamp(metalsHigh.SampleLevel(within, at, 0) * by, 0.04, 1));
}

// Makes a gloss that of something which is partly bare metal in this colour; and tells how much there is of each
// wavelength of what it gives back as from a mirror, for each that there would be if it was no metal and as bright.
// What goes to and fro between the tiny mirrors comes out in the end too, but for what the metal takes each time
// (Turquin, "Practical multiple scattering compensation for microfacet models", 2019).
Bands asMetal(inout Gloss gloss, float3 color, float upright)
{
    Bands straight = metalBands(color) * gloss.metal + Bands(gloss.reflects * (1 - gloss.metal));
    gloss.reflects = straight.brightness();
    float2 both = glossOf(gloss, upright);
    both.y *= flattest(gloss.reflects);
    float all = both.x + both.y;
    Bands once = straight * both.x + Bands(both.y);
    Bands more = straight * (1 / max(all, 0.01) - 1) + Bands(1);
    return once * more * (1 / max(gloss.reflects * both.x + both.y, 1e-4));
}

// The same for a pane, that has two such sides: what the far one gives back comes out again, but for what the near one
// keeps in.
float givenBackByPane(Gloss gloss, float upright)
{
    float once = givenBack(gloss, upright);
    return 2 * once / (1 + once);
}

// How much of a surface's own light gets out. It comes from under what mirrors; but metal shines by itself.
float letsOut(Gloss gloss, bool pane, float upright)
{
    return 1 - (1 - gloss.metal) * (pane ? givenBackByPane(gloss, upright) : givenBack(gloss, upright));
}

// A surface that is looked at from somewhere.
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
        float less = saturate(1 - met);
        float square = less * less;
        return reflects + (flattest(reflects) - reflects) * square * square * less;
    }

    // How bright it is for each brightness of light from there as from a mirror. `wide`: half the angle of what it comes
    // from, which is taken for leaning more
    float mirrors(float3 along, float wide)
    {
        float falls = dot(normal, along);
        if (falls <= 0 || clear <= 0)
            return 0;
        float3 middle = normalize(along + view);
        float wider = lean + 0.5 * wide;
        float seen = 0.5 / max(falls * hidden(upright, lean) + upright * hidden(falls, lean), 1e-6);
        return many(normal, middle, wider) * seen * ofAll(dot(middle, view));
    }

    // How much light from there matters, all in all.
    float worth(float3 along, float wide)
    {
        return even / PI + clear * mirrors(along, wide);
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
        float3x3 axes = around(normal);
        // (Dupuy and Benyoub, 2023: those that can be seen from there are a part of a ball)
        float3 from = mul(axes, view);
        float3 stretched = normalize(float3(from.xy * lean, max(from.z, 0.002)));
        float z = (1 - random.y) * (1 + stretched.z) - stretched.z;
        float angle = 2 * PI * random.x;
        float flat = sqrt(saturate(1 - z * z));
        float3 middle = float3(flat * cos(angle), flat * sin(angle), z) + stretched;
        middle = normalize(mul(normalize(float3(middle.xy * lean, max(middle.z, 1e-6))), axes));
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
