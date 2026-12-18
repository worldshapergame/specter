// The steps of brightness the eye tells apart. They match specter-core's eye.rs.
static const uint STEPS = 128;
static const float DARKEST = -22;
static const float BRIGHTEST = 20;
// What the meter counts: how much of the picture is how bright; how much of it is lit how brightly (as bright as a white
// surface would be there); and for each of the latter, the sums of how red and how blue that light is, of its
// brightness, in SHADES.
static const uint METERED = 4 * STEPS;
static const float SHADES = 64;
