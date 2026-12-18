// What the eye, or a camera, does to light on its way in (crates/specter-core/src/sight.rs works out how; the kernels
// that import this do it to the picture). A point's light is spread as the optics spread it: by convolution with that
// spread, done as products of waves (fast Fourier transforms) on two grids. A near one, of texels `cell` pixels wide,
// takes what lands up to NEAR_REACH texels away; a far one, of texels four times as wide, the rest of the picture.
import scene;
import random;

// What `Optics::flags` says.
static const uint OPTICS_GLARE = 1;   // spread light as the eye or the lens does
static const uint OPTICS_CAMERA = 2;  // a camera sees: all light is spread, and its lens and sensor do the rest
static const uint OPTICS_REMAKE = 4;  // the spread changed: make its waves anew
static const uint OPTICS_FOCUS = 8;   // depth of field
static const uint OPTICS_GRAIN = 16;  // the sensor's noise
static const uint OPTICS_SUN = 32;    // the sun is spread too

static const uint NEAR_WIDE = 1024;
static const uint NEAR_HIGH = 512;
static const uint FAR_WIDE = 512;
static const uint FAR_HIGH = 512;
// Near texels the near grid spreads light to, the last NEAR_TAPER of them less and less, the far one more and more
static const float NEAR_REACH = 64;
static const float NEAR_TAPER = 16;

// As in sight.rs
static const float FIRST = 1e-6;
static const float PER_DOUBLING = 32;
static const uint RADII = 704;
static const uint INNER = 4;

Optics* optics()
{
    return frame->optics;
}

// The picture the optics work on: the cleaned one, or else the traced one.
uint2 pictureSize()
{
    return frame->cleaned != 0 ? frame->shown : frame->size;
}

float3 pictureRaw(uint2 pixel)
{
    return frame->cleaned != 0 ? clean[pixel].rgb : light[pixel].rgb;
}

// The same as the lens draws it: with what is nearer or further than where it is focused blurred (`dof`).
float3 pictureAt(uint2 pixel)
{
    if ((optics()->flags & OPTICS_FOCUS) != 0)
        return optics()->blurred[pixel.y * pictureSize().x + pixel.x].rgb;
    return pictureRaw(pixel);
}

void pictureSet(uint2 pixel, float3 c)
{
    if (frame->cleaned != 0)
        clean[pixel] = float4(c, 1);
    else
        light[pixel] = float4(c, 1);
}

// The way from the eye through the middle of a pixel of the picture, not made 1 long.
float3 wayThrough(float2 pixel)
{
    float2 at = (pixel + 0.5) / float2(pictureSize()) * 2 - 1;
    return frame->eye.forward + frame->eye.right * at.x - frame->eye.up * at.y;
}

// 1 over how far (in meters) what a pixel shows is, along the way the eye looks; 0 for the sky.
float nearness(uint2 pixel)
{
    uint2 traced = min(uint2(float2(pixel) * float2(frame->size) / float2(pictureSize())), frame->size - 1);
    return depthGuide[traced] * frame->unitsPerMeter;
}

// How many pixels a camera's lens blurs what a pixel shows over (radius), as the thin lens does: by how much nearer
// than where it is focused (below 0: further).
float blurOf(uint2 pixel)
{
    Optics* o = optics();
    return clamp(o->blurAt * (nearness(pixel) - o->focus), -o->reach, o->reach);
}

// Where in `Optics::tiles` the picture averaged over squares 2 to the power of `level` wide begins (1 to 3), after the
// most each 16 by 16 square is blurred: each level as many squares across as fit in as many 16 by 16 ones, two to each
// (`dof_tiles`).
uint dofLevel(uint level, uint2 size)
{
    uint tiles = ((size.x + 15) / 16) * ((size.y + 15) / 16);
    uint at = tiles;
    for (uint l = 1; l < level; l++)
        at += 2 * tiles * (16 >> l) * (16 >> l);
    return at;
}

// How bright a colour is (BT.2020's luminance).
float brightness(float3 c)
{
    return dot(c, float3(0.2627, 0.6780, 0.0593));
}

bool seesSun(uint2 pixel)
{
    return (optics()->flags & OPTICS_SUN) != 0
        && dot(normalize(wayThrough(float2(pixel))), frame->sunTowards) > optics()->sunWithin;
}

// The light of a pixel that the optics spread: the eye spreads all of it too, so only what a screen can not show is
// spread here (light brighter than white); a camera's lens all. Not the sun's: that is spread as it is, not as clipped.
float3 spreading(uint2 pixel)
{
    if (any(pixel >= pictureSize()) || seesSun(pixel))
        return 0;
    float3 c = pictureAt(pixel);
    if ((optics()->flags & OPTICS_CAMERA) != 0)
        return max(c, 0);
    return max(c - optics()->white, 0);
}

// How much more of the light that an iris's edges spread goes this way (an angle on the picture) than on average.
float raysOf(float angle)
{
    Optics* o = optics();
    if (o->blades == 0)
        return 1;
    float each = 2 * PI / o->blades;
    float a = angle - each * floor(angle / each);
    float b = angle + PI;
    b -= each * floor(b / each);
    float on = (min(a, each - a) <= o->faces ? 1.0 : 0.0) + (min(b, each - b) <= o->faces ? 1.0 : 0.0);
    return PI * on / (2 * o->blades * o->faces);
}

// The light per steradian this far (radians) from where a point lands, this way on the picture, as a share of it.
float3 spreadAt(float angle, float way)
{
    float place = clamp(log2(max(angle / FIRST, 1)) * PER_DOUBLING, 0, RADII - 1.001);
    uint low = uint(place);
    float4 v = lerp(optics()->table[low], optics()->table[low + 1], place - low);
    return v.rgb * (1 + v.a * (raysOf(way) - 1));
}

// ----- Fourier transforms in the memory a group shares -----

static const uint FFT_MOST = 1024;
static const uint FFT_THREADS = 256;
// Up to four rows of FFT_MOST complex numbers
groupshared float2 fftRows[4 * FFT_MOST];

float2 times(float2 a, float2 b)
{
    return float2(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

uint reversed(uint i, uint bits)
{
    return reversebits(i) >> (32 - bits);
}

// Transforms `count` rows of n = 2^bits in fftRows (row r from r * FFT_MOST), in place: they must have been put there in
// bit-reversed order. `sign`: -1 there, +1 back (not divided by n).
void transform(uint thread, uint n, uint count, float sign)
{
    uint halves = n / 2;
    for (uint half = 1; half < n; half *= 2)
    {
        GroupMemoryBarrierWithGroupSync();
        for (uint b = thread; b < halves * count; b += FFT_THREADS)
        {
            uint row = b / halves, k = b % halves;
            uint j = k % half;
            uint i = row * FFT_MOST + (k / half) * 2 * half + j;
            float angle = sign * PI * float(j) / float(half);
            float2 t = times(float2(cos(angle), sin(angle)), fftRows[i + half]);
            float2 a = fftRows[i];
            fftRows[i] = a + t;
            fftRows[i + half] = a - t;
        }
    }
    GroupMemoryBarrierWithGroupSync();
}

uint bitsOf(uint n)
{
    return firstbithigh(n);
}

// Rows there or back, of the near grid for the first groups and of the far one for the rest: those the picture covers
// (`whole`: all, as for the spread itself). Back, only what the picture covers is kept.
void rows(uint group, uint thread, bool whole, float sign)
{
    Optics* o = optics();
    uint nearRows = whole ? NEAR_HIGH : o->nearUsed.y;
    bool near = group < nearRows;
    uint y = near ? group : group - nearRows;
    uint wide = near ? NEAR_WIDE : FAR_WIDE, high = near ? NEAR_HIGH : FAR_HIGH;
    uint2 used = whole ? uint2(wide, high) : near ? o->nearUsed : o->farUsed;
    if (y >= used.y)
        return;
    float2* grid = near ? o->near : o->far;
    uint plane = wide * high, bits = bitsOf(wide);
    for (uint x = thread; x < wide; x += FFT_THREADS)
    {
        bool in = sign > 0 || x < used.x;
        fftRows[reversed(x, bits)] = in ? grid[y * wide + x] : 0;
        fftRows[FFT_MOST + reversed(x, bits)] = in ? grid[plane + y * wide + x] : 0;
    }
    transform(thread, wide, 2, sign);
    uint keep = sign > 0 && !whole ? used.x : wide;
    for (uint x = thread; x < keep; x += FFT_THREADS)
    {
        grid[y * wide + x] = fftRows[x];
        grid[plane + y * wide + x] = fftRows[FFT_MOST + x];
    }
}
