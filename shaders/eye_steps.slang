// The steps of brightness the eye tells apart. They match specter-core's eye.rs.
static const uint STEPS = 128;
static const float DARKEST = -22;
static const float BRIGHTEST = 20;
// What the meter counts: how much of the picture is how bright; how much of it is lit how brightly (as bright as a white
// surface would be there); and for each of the latter, of red, green and blue, the sums of the light that came back
// (over the step's own brightness) and of what of white light would have come back there, in SHADES.
static const uint METERED = 8 * STEPS;
static const float SHADES = 256;

// The middle of a step, as a power of two.
float middleOf(uint step)
{
    return DARKEST + (float(step) - 0.5) * ((BRIGHTEST - DARKEST) / (STEPS - 2));
}
