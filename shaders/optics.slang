// How light goes through clear things and comes back from them, by what was measured of real ones: the same as
// specter-core's optics.rs, where it is tested against measurements.
import spectral;

// How many times slower light is in a clear thing that gives back `straight` of light falling straight on it from air.
float indexOf(float straight)
{
    float root = min(sqrt(saturate(straight)), 0.9999);
    return (1 + root) / (1 - root);
}

// What a smooth face between two clear things gives back of light that swings every way, coming at `upright` (the cosine
// of its angle to the face's normal); `eta`: how many times slower light is beyond the face than before it. `on`: the
// cosine of the way on beyond it, 0 when none gets out and all of it comes back.
float dielectric(float upright, float eta, out float on)
{
    float c = saturate(upright);
    float sideways = (1 - c * c) / (eta * eta);
    on = 0;
    if (sideways >= 1)
        return 1;
    on = sqrt(1 - sideways);
    float along = (c - eta * on) / (c + eta * on);
    float across = (eta * c - on) / (eta * c + on);
    return 0.5 * (along * along + across * across);
}

// Complex numbers, for waves: how far along and how far behind.
float2 waveTimes(float2 a, float2 b)
{
    return float2(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

float2 waveOver(float2 a, float2 b)
{
    return float2(a.x * b.x + a.y * b.y, a.y * b.x - a.x * b.y) / dot(b, b);
}

// The root whose real part is not below 0 (in a metal, the wave dies on the way in).
float2 waveRoot(float2 z)
{
    float size = length(z);
    float imaginary = sqrt(max(0.5 * (size - z.x), 0));
    return float2(sqrt(max(0.5 * (size + z.x), 0)), z.y < 0 ? -imaginary : imaginary);
}

// What a smooth face under a coat thinner than light's waves gives back of light that swings every way, coming from air
// at `upright`, at `wavelength` nanometres: optics.rs's coated, where it is tested. The coat is `pairs` pairs of layers,
// `first` (nearer the air) and `second`, each its index and its thickness in nanometres, taking nothing; `under`: the n
// and k of what the coat lies on, k 0 for a clear thing. (Each layer's matrix, and so all of them together, is real on
// its diagonal and imaginary off it: four real numbers hold it, as `pairTimes` multiplies them. The pairs being alike,
// one pair's is worked out and multiplied by itself.)
float4 pairTimes(float4 a, float4 b)
{
    return float4(a.x * b.x - a.y * b.z, a.x * b.y + a.y * b.w, a.z * b.x + a.w * b.z, a.w * b.w - a.z * b.y);
}

float coated(float upright, float2 first, float2 second, uint pairs, float2 under, float wavelength)
{
    float c = clamp(upright, 1e-6, 1);
    float sine2 = 1 - c * c;
    float4 pairAlong = float4(1, 0, 0, 1);
    float4 pairAcross = pairAlong;
    for (uint k = 0; k < 2; k++)
    {
        float2 layer = first;
        if (k == 1)
            layer = second;
        float inside = sqrt(max(1 - sine2 / (layer.x * layer.x), 1e-6));
        float phase = 6.28318531 * layer.x * inside * layer.y / wavelength;
        float on = cos(phase), side = sin(phase);
        float2 admit = float2(layer.x * inside, layer.x / inside);
        pairAlong = pairTimes(pairAlong, float4(on, side / admit.x, admit.x * side, on));
        pairAcross = pairTimes(pairAcross, float4(on, side / admit.y, admit.y * side, on));
    }
    float4 along = pairAlong;
    float4 across = pairAcross;
    for (uint k = 1; k < pairs; k++)
    {
        along = pairTimes(along, pairAlong);
        across = pairTimes(across, pairAcross);
    }
    float2 n = float2(under.x, -under.y);
    float2 lean = waveRoot(float2(1, 0) - waveOver(float2(sine2, 0), waveTimes(n, n)));
    float given = 0;
    for (uint way = 0; way < 2; way++)
    {
        float4 m = way == 0 ? along : across;
        float2 last = way == 0 ? waveTimes(n, lean) : waveOver(n, lean);
        float first = way == 0 ? c : 1 / c;
        float2 b = float2(m.x - m.y * last.y, m.y * last.x);
        float2 d = float2(m.w * last.x, m.z + m.w * last.y);
        float2 back = waveOver(first * b - d, first * b + d);
        given += 0.5 * dot(back, back);
    }
    return given;
}

// Hoffman's term ("Generalization of Adobe's Fresnel model", 2023) at `upright`, 1 where it is most, at about 82 degrees
// from straight: metals give back so much less than Schlick's curve says there, for what specter-core's metals.rs calls
// their drop.
float hoffmanTerm(float upright)
{
    float c = saturate(upright);
    float less = 1 - c;
    float cube = less * less * less;
    return c * cube * cube / 0.05665273;
}

// The other curve that `fitted` adds to Schlick's.
float besides(float upright)
{
    float c = saturate(upright);
    float less = 1 - c;
    return c * less * less * less;
}

// Made by tools/spectral/fresnel.py, as in optics.rs: how much of Hoffman's term and of `besides` a clear thing adds to
// Schlick's curve, each as a cubic of the square root of what it gives back straight, fitted between these two roots.
static const float4 FIT_HOFFMAN = float4(1.2604402, -2.4040767, 0.90295152, -0.16723004);
static const float4 FIT_BESIDES = float4(13.162666, -18.852907, 7.9199964, -0.45414694);
static const float FIT_FROM = 0.13228757;
static const float FIT_TO = 0.5;

// How much of the two `fitted` adds for a clear thing that gives back `straight` of light falling straight on it.
float2 fittedParts(float straight)
{
    float root = sqrt(saturate(straight));
    float at = clamp(root, FIT_FROM, FIT_TO);
    float fade = min((1 - root) / (1 - FIT_TO), 1);
    float2 by = float2(FIT_HOFFMAN.x, FIT_BESIDES.x);
    by = by * at + float2(FIT_HOFFMAN.y, FIT_BESIDES.y);
    by = by * at + float2(FIT_HOFFMAN.z, FIT_BESIDES.z);
    by = by * at + float2(FIT_HOFFMAN.w, FIT_BESIDES.w);
    return by * fade;
}

// What a clear thing that gives back `straight` of light falling straight on it gives back at `upright`, as the card
// has it (optics.rs's `fitted`): Schlick's curve, Hoffman's term and `besides`, each so much, which the card sums over
// the tiny mirrors of rough surfaces once for all clear things. Within 2 parts in 100 of `dielectric` for those measured
// (2.1 for ice).
// `flattest`: how much it gives back of the flattest light (surface.slang).
float fitted(float upright, float straight, float flattest)
{
    float c = saturate(upright);
    float2 parts = fittedParts(straight);
    float less = 1 - c;
    float square = less * less;
    float more = square * square * less;
    float cube = square * less;
    float bent = c * cube * cube / 0.05665273;
    return straight * (1 - more) + flattest * (more + parts.x * bent + parts.y * c * cube);
}

// Window glass, which is what a pane is taken to be when nothing says more: what it takes over a metre at each
// wavelength (soda-lime glass, Rubin 1985: optics.rs's WINDOW), and how thick it is.
static const float4 WINDOW_TAKES_LOW = float4(6.7854, 6.7817, 4.5542, 3.7469);
static const float4 WINDOW_TAKES_HIGH = float4(4.7231, 8.2343, 12.1043, 17.3416);
static const float WINDOW_THICK = 0.004;

// Of light that has got into such a pane at `upright`, what reaches its other face: the more aslant it goes through, the
// more the glass takes. `eta`: how many times slower light is in the glass.
Bands windowKept(float upright, float eta)
{
    float c = saturate(upright);
    float on = sqrt(saturate(1 - (1 - c * c) / (eta * eta)));
    float way = WINDOW_THICK / max(on, 0.05);
    return Bands(exp(-WINDOW_TAKES_LOW * way), exp(-WINDOW_TAKES_HIGH * way));
}

// The same for all wavelengths at once, about: by what the glass takes of them on the whole. (It takes so little of
// any that this is off by under 2 parts in 10000)
float windowKeptAbout(float upright, float eta)
{
    float c = saturate(upright);
    float on = sqrt(saturate(1 - (1 - c * c) / (eta * eta)));
    return exp(-Bands(WINDOW_TAKES_LOW, WINDOW_TAKES_HIGH).brightness() * WINDOW_THICK / max(on, 0.05));
}

// The way light goes on through a smooth face, coming `along` to it where its `normal` faces where it comes from; `eta`:
// how many times slower light is beyond the face than before it. False where none gets out: then `on` is the way all of
// it comes back.
bool bent(float3 along, float3 normal, float eta, out float3 on)
{
    float c = -dot(along, normal);
    float sideways = (1 - c * c) / (eta * eta);
    if (sideways >= 1)
    {
        on = reflect(along, normal);
        return false;
    }
    on = normalize(along / eta + normal * (c / eta - sqrt(1 - sideways)));
    return true;
}

// The way light goes on through a thin sheet of clear matter whose near face leans as `wavy` says and whose far face as
// `smooth` does, both on the side the sheet is drawn to: in through the one and out through the other, as through a thin
// wedge, where light is `eta` times slower inside. (How far aside it goes inside a sheet so thin is left out.) False
// where the way stays as it was: where the two faces lie the same way, where the near one is seen from behind, or where
// none gets out at the far one; then `on` is `along`.
bool wedged(float3 along, float3 wavy, float3 smooth, float eta, out float3 on)
{
    on = along;
    float side = dot(smooth, along) < 0 ? 1 : -1;
    float3 near = wavy * side, far = smooth * side;
    if (dot(near, far) > 1 - 1e-6 || dot(near, along) >= 0)
        return false;
    float3 inside;
    if (bent(along, near, eta, inside) && bent(inside, far, 1 / eta, on))
        return true;
    on = along;
    return false;
}

// Pure water at 20 C (optics.rs's WATER): how many times slower light is in it (Daimon and Masumura 2007), and what it
// takes over a metre (Hale and Querry 1973), as e to the power of minus this, at each wavelength.
static const float4 WATER_N_LOW = float4(1.34201, 1.34050, 1.33876, 1.33677);
static const float4 WATER_N_HIGH = float4(1.33497, 1.33344, 1.33245, 1.33142);
static const float4 WATER_TAKES_LOW = float4(0.0390, 0.0281, 0.0204, 0.0236);
static const float4 WATER_TAKES_HIGH = float4(0.0509, 0.1191, 0.2849, 0.3657);

// Until the wavelengths go their own ways through it, all of them take the way of the one the eye finds most: 542.5 nm.
static const float WATER_ETA = WATER_N_HIGH.x;

// Window glass (soda-lime, Rubin 1985: optics.rs's WINDOW): how many times slower light is in it at each wavelength.
static const float4 WINDOW_N_LOW = float4(1.53518, 1.53314, 1.53076, 1.52802);
static const float4 WINDOW_N_HIGH = float4(1.52553, 1.52343, 1.52209, 1.52072);

// Titania laid down as a thin film, as in coatings (optics.rs's TITANIA), and fused silica (SILICA): their indices.
static const float4 TITANIA_N_LOW = float4(2.62453, 2.57695, 2.52855, 2.48016);
static const float4 TITANIA_N_HIGH = float4(2.44150, 2.41226, 2.39507, 2.37857);
static const float4 SILICA_N_LOW = float4(1.46833, 1.46660, 1.46459, 1.46230);
static const float4 SILICA_N_HIGH = float4(1.46023, 1.45850, 1.45740, 1.45627);
// Titanium (optics.rs's TITANIUM): its n and k.
static const float4 TITANIUM_N_LOW = float4(2.1575, 2.2280, 2.3013, 2.3744);
static const float4 TITANIUM_N_HIGH = float4(2.5168, 2.6090, 2.6764, 2.7622);
static const float4 TITANIUM_K_LOW = float4(2.9875, 3.0190, 3.0774, 3.2095);
static const float4 TITANIUM_K_HIGH = float4(3.3994, 3.5977, 3.7284, 3.8426);
// The eight wavelengths, in nanometres (spectral.rs's WAVELENGTHS).
static const float4 WAVELENGTHS_LOW = float4(417.5, 437.0, 463.5, 500.5);
static const float4 WAVELENGTHS_HIGH = float4(542.5, 586.5, 620.0, 660.0);

// The wavelengths a way carries, as Parting has them: all eight, from the first up to but not the ninth.
static const uint ALL_BANDS = 8 << 4;

// Of the two halves of something said for each wavelength, what it is at `band`.
float atBand(float4 low, float4 high, uint band)
{
    float4 four = band < 4 ? low : high;
    uint at = band & 3;
    return at == 0 ? four.x : at == 1 ? four.y : at == 2 ? four.z : four.w;
}

// All of light at the wavelengths from `lo` up to but not `hi`, and none at the others.
Bands bandsFrom(uint lo, uint hi)
{
    float4 first = float4(0, 1, 2, 3), second = float4(4, 5, 6, 7);
    float4 below = float4(float(lo)), above = float4(float(hi));
    return Bands(select(first >= below, 1.0, 0.0) * select(first < above, 1.0, 0.0),
        select(second >= below, 1.0, 0.0) * select(second < above, 1.0, 0.0));
}

// Which wavelength stands for those from `lo` up to but not `hi`, where they go one way: the one at their middle, which
// for all eight is the one the eye finds most (as WATER_ETA).
uint middleBand(uint lo, uint hi)
{
    return (lo + hi) >> 1;
}

// How many times slower light at `band` is in water.
float waterIndex(uint band)
{
    return atBand(WATER_N_LOW, WATER_N_HIGH, band);
}

// How many times slower light at `band` is in a clear solid that slows light at 542.5 nm `eta` times: its colours part
// as window glass's do, as much more or less as it slows light more or less (what a clear solid is taken to be when
// nothing says more: optics.rs's dispersed). Plastics part theirs more: must be made universal, by the recogniser's kind.
float solidIndex(float eta, uint band)
{
    return 1 + (eta - 1) * ((atBand(WINDOW_N_LOW, WINDOW_N_HIGH, band) - 1) / (WINDOW_N_HIGH.x - 1));
}

// The way light goes on through a clear thing that it went into `along` by a face whose normal was `into`, and goes out
// of by one whose normal is `out` (each facing where it comes from), where light is `eta` times slower inside: false
// where it cannot get out there (then `on` is the way all of it comes back in).
bool through(float3 along, float3 into, float3 out, float eta, out float3 on)
{
    float3 inside;
    bent(along, into, eta, inside);
    return bent(inside, out, 1 / eta, on);
}

// How far apart in angle (radians, about, for small ones) the ways of the first and the last of the wavelengths a way
// carries are, and so into how many groups of neighbours they part where the way is `spread` wide (radians): at most one
// for each of them, and 1 where they cannot be told apart.
uint partsOver(float apart, float spread, uint bands)
{
    return min(uint(ceil(apart / max(spread, 1e-7))), bands);
}

// What water takes of light over each unit of length, at each wavelength: what pure water takes, and `more` of all of
// them alike for what is in it (a medium's Material.more).
Bands waterTakes(float more, float unitsPerMeter)
{
    float per = 1 / max(unitsPerMeter, 1e-6);
    return Bands(WATER_TAKES_LOW * per + more, WATER_TAKES_HIGH * per + more);
}

// Of what natural water's particles scatter, how much goes back the way it came (optics.rs's WATER_BACKSCATTERS).
static const float WATER_BACKSCATTERS = 0.0183;

// How much of light falling evenly on deep water comes back up out of its depths, at four of the wavelengths: as
// optics.rs's gives_back. `pure`: what pure water takes of them over each unit of length; `more`: what is dissolved in it
// takes of all; `scatters`: how much of that it scatters of each.
float4 givenBackFrom(float4 pure, float more, float4 scatters)
{
    float4 back = WATER_BACKSCATTERS * more * scatters;
    float4 takes = pure + more * max(1 - scatters, 0);
    return back / max(back + takes + sqrt(takes * (takes + 2 * back)), 1e-30);
}

// The same at all eight, where what is dissolved scatters as much of each as `deep`, the colour the water fogs to, says.
Bands waterGivesBack(float more, float3 deep, float unitsPerMeter)
{
    float per = 1 / max(unitsPerMeter, 1e-6);
    Bands scatters = surfaceBands(deep);
    return Bands(givenBackFrom(WATER_TAKES_LOW * per, more, scatters.low),
        givenBackFrom(WATER_TAKES_HIGH * per, more, scatters.high));
}

// How much of light falling straight on water from air it gives back.
static const float WATER_BACK = ((WATER_ETA - 1) / (WATER_ETA + 1)) * ((WATER_ETA - 1) / (WATER_ETA + 1));

// What gets so far through something that takes so much over each unit of length.
Bands keptOver(Bands takes, float length)
{
    return Bands(exp(-takes.low * length), exp(-takes.high * length));
}
