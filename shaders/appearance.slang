// How light looks: to a viewer standing in the scene, and then on a screen to one looking at it. CIE's model of how
// colours look (CAM16: Li et al., 2017; CIE 248:2022) tells how light, how colourful and of what hue a colour looks to
// one used to some light; and the other way, what colour looks so to another. In the dark the eye sees partly by its rods
// (as much as CIE 191:2010 says, of the colour Cao et al., 2008, give). As specter_core::appearance, which says where
// each number comes from; frame->seeing has what is found for each frame.
import scene;
import spots;

static const float3 LUMINANCE = float3(0.2126, 0.7152, 0.0722);
// What the rods take of each candela per square meter of light, 1 at their most
static const float3 ROD = float3(0.00415449, 0.6122969, 0.3699998);
// cos 2 and sin 2, for how a hue leans
static const float2 TWO = float2(-0.41614684, 0.9092974);

float3 times(float3 rows[3], float3 c)
{
    return float3(dot(rows[0], c), dot(rows[1], c), dot(rows[2], c));
}

// What the eye sees of light `c`, by the cones and by the rods.
float3 rods(float3 c)
{
    // (no light makes a rod answer less than none: what lies beyond the colours a screen shows may seem to)
    return frame->seeing.cones * c + max(dot(ROD, c), 0) * frame->seeing.rods;
}

// What the cones send on, from what CAM16 adapts in.
float3 answer(float lit, float3 adapted)
{
    float3 f = pow(lit * abs(adapted) / 100, 0.42);
    return 400 * sign(adapted) * f / (f + 27.13) + 0.1;
}

// The other way.
float3 unanswer(float lit, float3 sent)
{
    float3 y = sent - 0.1;
    float3 a = min(abs(y), 399.99);
    return sign(y) * (100 / lit) * pow(27.13 * a / (400 - a), 1 / 0.42);
}

// How light (J), how colourful (M), and of what hue (as its cosine and sine) a colour looks.
struct Looks
{
    float lightness;
    float colourful;
    float2 hue;
};

// How far from the middle of all hues one leans.
float eccentric(float2 hue)
{
    return (hue.x * TWO.x - hue.y * TWO.y + 3.8) / 4;
}

// (`adapted`: what CAM16 adapts in, after the gains)
Looks look(Viewing viewing, float3 adapted)
{
    float3 s = answer(viewing.lit, adapted);
    float2 ab = float2(s.r - 12 * s.g / 11 + s.b / 11, (s.r + s.g - 2 * s.b) / 9);
    float achromatic = (2 * s.r + s.g + s.b / 20 - 0.305) * viewing.bright;
    Looks looks;
    looks.lightness = 100 * pow(max(achromatic / viewing.white, 0), viewing.power);
    float apart = length(ab);
    looks.hue = apart > 0 ? ab / apart : float2(1, 0);
    float t = viewing.tint * eccentric(looks.hue) * apart / (s.r + s.g + 21 * s.b / 20);
    float chroma = pow(max(t, 0), 0.9) * sqrt(looks.lightness / 100) * viewing.pale;
    looks.colourful = chroma * pow(viewing.lit, 0.25);
    return looks;
}

// What colour looks so, in what CAM16 adapts in, after the gains.
float3 unlook(Viewing viewing, Looks looks)
{
    if (looks.lightness <= 0)
        return 0;
    float root = sqrt(looks.lightness / 100);
    float chroma = looks.colourful / pow(viewing.lit, 0.25);
    float t = pow(chroma / (root * viewing.pale), 1 / 0.9);
    float p2 = viewing.white * pow(looks.lightness / 100, 1 / viewing.power) / viewing.bright + 0.305;
    float leaning = eccentric(looks.hue);
    // (so colourful a colour is no colour at all: as colourful as can be, then)
    float lean = 11 * looks.hue.x + 108 * looks.hue.y;
    if (lean < 0)
        t = min(t, 0.9 * 23 * viewing.tint * leaning / -lean);
    float gamma = 23 * p2 * t / (23 * viewing.tint * leaning + t * lean);
    float2 ab = gamma * looks.hue;
    float3 sent = float3(460 * p2 + 451 * ab.x + 288 * ab.y, 460 * p2 - 891 * ab.x - 261 * ab.y,
        460 * p2 - 220 * ab.x - 6300 * ab.y) / 1403;
    return unanswer(viewing.lit, sent);
}

// A finite shoulder with a continuous slope at the knee and at display white.
float rolled(float lightness, float knee)
{
    if (lightness <= knee)
        return lightness;
    float room = 100 - knee;
    float t = saturate((lightness - knee) / (2.5 * room));
    return knee + room * t * (2.5 + t * (0.5 * t - 2));
}

// A colour brighter in one of the three than the screen can show loses as much of how intense it is as it has to, as light
// and of the same hue as it is.
float3 fitted(float3 c)
{
    float most = max(c.r, max(c.g, c.b));
    if (most <= 1)
        return c;
    float bright = dot(c, LUMINANCE);
    return bright < 1 ? bright + (c - bright) * (1 - bright) / (most - bright) : 1;
}

// What the screen is to show, where 1 is its white, of light in the traced picture at a pixel.
float3 appearance(float3 c, uint2 pixel)
{
    Seeing seeing = frame->seeing;
    c *= frame->exposure / frame->held;
    c *= adapted((float2(pixel) + 0.5) / float2(frame->shown), dot(c, LUMINANCE));
    if (all(c == 0))
        return 0;
    // From light where the screen's white is 1 to light where the white the eye is used to is
    c = rods(c / seeing.shown);
    Looks looks = look(seeing.scene, times(seeing.toCones, c));
    // CAM16 s = 100 sqrt(M/Q). Scale M at fixed brightness and hue.
    looks.colourful *= frame->saturation * frame->saturation;
    // A small chroma lift in the gamut-mapped path before the display
    // shoulder. Leave neutral tones, saturated colours and white alone.
    if ((frame->flags & FRAME_NO_TABLES) == 0)
    {
        float mid = smoothstep(5, 35, looks.lightness) * (1 - smoothstep(70, 100, looks.lightness));
        float chroma = smoothstep(1, 8, looks.colourful) * (1 - smoothstep(28, 62, looks.colourful));
        looks.colourful *= 1 + 0.12 * mid * chroma;
    }
    float lightness = looks.lightness;
    looks.lightness = rolled(lightness, seeing.knee);
    // (as saturated as it was: what the screen cannot show of how bright it is, it does not make up for by colour)
    if (looks.lightness < lightness)
        looks.colourful *= sqrt(looks.lightness / lightness);
    c = times(seeing.fromCones, unlook(seeing.screen, looks)) * seeing.shown;
    // Keep dark adaptation below diffuse white. Above it, release the
    // brightness limit smoothly so a bright light can use every screen code.
    // Give bright diffuse neutrals access to paper white without
    // lifting blacks or bleaching coloured light below the shoulder.
    float neutral = smoothstep(0.5, 1.0, seeing.shown) * (1 - smoothstep(3, 21, looks.colourful));
    float shoulder = 100 - seeing.knee;
    float peak = smoothstep(100 - 0.32 * neutral * shoulder,
        100 + (1.5 - 0.85 * neutral) * shoulder, lightness);
    return lerp(fitted(c), float3(1), peak);
}
