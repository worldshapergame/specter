// The scene as the kernels see it. The records match specter-render's geometry.rs, light.rs and renderer.rs.
import spectral;

struct Vertex
{
    float3 position;
    uint normal;
    float2 uv;
    float second;
    uint paint; // a colour on the screen's curve, red lowest
};

struct Part
{
    uint firstIndex;
    uint material;
    int shift; // how much further on its vertices were in verticesBefore, or NOT_SEEN
    float lies; // above 0: how much of its sizes counts where others are in one plane with it; below: its size itself
};

static const int NOT_SEEN = int(0x80000000);

static const uint OWN_MATERIAL = 0xffffffff;

struct Instance
{
    Vertex* vertices;
    uint* indices;
    Part* parts;
    Vertex* verticesBefore;
    uint material; // OWN_MATERIAL: as the parts say
    uint sizedTriangles; // 1: there is a size for each triangle, a number; 0: for each part, in sixteenths
    uint* sizes;
    float3x4 before;
    float3x4 now;
};

static const uint MATERIAL_OPENING = 1;
static const uint MATERIAL_CUTOUT = 2;
static const uint MATERIAL_ALPHA = 4;
static const uint MATERIAL_ADD = 8;
static const uint MATERIAL_MULTIPLY = 32;
static const uint MATERIAL_EVEN = 128;          // the texture's alpha is not how solid it is
static const uint MATERIAL_PREMULTIPLIED = 256; // its colours already are as weak as its alpha says
static const uint MATERIAL_CLAMPED_U = 512;     // the texture's edge goes on for ever
static const uint MATERIAL_CLAMPED_V = 1024;
static const uint MATERIAL_MIRROR = 2048;
static const uint MATERIAL_MEDIUM = 4096;       // clear itself; behind it begins what dims light, its glow the colour
static const uint MATERIAL_LEAVING = 8192;      // and here that ends
// The medium is a clear solid that the surface closes round, with no glow: what it takes of each wavelength over each
// unit of length is in `tint`, `cutout`, `glowByAlpha` and `more` (rays.slang's mediumTakes, store.rs's GpuMaterial::solid)
static const uint MATERIAL_SOLID = 64;
// A pane of clear matter, which the game draws as what is behind it (through.rs's Behind): it shows nothing of its own,
// its alpha is 0, and its colours are what gets through it, over what its faces give back (store.rs's
// GpuMaterial::moving)
static const uint MATERIAL_CLEAR = 16;
// How wide at most, as an angle, it blurs what is seen through it, as frosted glass does: in steps of this over 255 in the
// top byte of its gloss (store.rs's `frost`)
static const float FROST_MOST = 0.5;
float frostOf(Material m)
{
    return float(m.gloss >> 24) * (FROST_MOST / 255);
}
static const uint MATERIAL_FOUND = 16384;       // where its own light falls is found otherwise than by rays that meet it
static const uint MATERIAL_WIRE = 131072;
static const uint MATERIAL_FEEDBACK = 262144;
static const uint MATERIAL_DISPLAY = 524288;
static const uint MATERIAL_SHAPE = 65536;       // the texture's colours say nothing
static const uint MATERIAL_DRIFTS = 32768;      // where it is turned straight to the eye, it is no light but takes it

// Pictures of what a surface is like in each place, made by shaders/matter.slang: numbers of textures, or NO_MAP.
struct Maps
{
    uint both;    // which way it leans, and in the upper half what it is made of
    // How high it is, from the deepest to where its triangles are (shaders/relief.slang); and in the upper half what each
    // part of it is like closer up than that (shaders/grain.slang)
    uint heights;
    // Its colours drawn finer than the game has them (`DRAW` in shaders/net.slang), and what is in the upper half:
    uint fine;

    // So many times the texture was made twice as fine
    uint finer() { return (fine & 0xffff) == NO_MAP ? 0 : fine >> 17 & 3; }
    // Its alpha is how high each place is over what a texel can tell
    bool high() { return (fine & 0xffff) != NO_MAP && (fine >> 16 & 1) != 0; }
};

struct Material
{
    float3 tint; // how much of the light that falls on it comes back, over the texture's colour
    float alpha;
    float3 glow; // its own light, over the texture's colour
    float cutout; // texels with less alpha are holes; or what a colour that multiplies is multiplied by itself
    int base;
    int base2;
    uint flags;
    // In a medium: how much more it takes of light over each unit of length than pure water does, of every wavelength
    // alike (optics.rs's dissolved). (In a clear solid, MATERIAL_SOLID, what it takes of the last wavelength)
    float more;
    // How much more of both there is where the texture's alpha is full. A medium has neither: there, the way into it, one
    // long, where that is one way for all its triangles (a draw the capture found to be the face of one, store.rs's
    // GpuMaterial::moving); else 0, and its triangles' sides and MATERIAL_LEAVING say it (rays.slang's leavesMedium)
    float3 tintByAlpha;
    uint gloss; // how it mirrors, a byte each: how rough, how much it reflects, how much of it is bare metal
    float3 glowByAlpha;
    Maps maps;
    float bright; // how bright its own light is where that is white; 0: as bright as white is to the eye now
    Maps maps2; // and of the second texture
    int mixed; // the texture that says where the second begins sooner or later, or -1
    Maps mapsBefore; // what was known of both until `since`, a time as `Frame.time` is
    Maps mapsBefore2;
    float since;
    int detail;     // the texture that lies over the others, or -1
    float often;    // how often it does for each time that they do,
    float detailed; // and how much of it counts
    float eta;      // a clear solid's index, exactly; 0: as how much its faces give back says, to a 255th
};

// How long it takes until something that is now known of a surface is all that is seen, in seconds
static const float COMES_IN = 0.6;

static const uint NO_MAP = 0xffff;

struct Eye
{
    float3 position;
    float3 forward;
    float3 right; // (as long as the tangent of half the picture's width)
    float3 up;

    // Where in a picture of this size something is seen, in pixels from its upper left corner.
    float2 find(float3 at, float2 size)
    {
        return findAlong(at - position, size);
    }

    float2 findAlong(float3 way, float2 size)
    {
        if (frame->lens != 0)
            return (panorama(this, way) * 0.5 + 0.5) * size;
        // (what is behind the eye is seen nowhere: somewhere far outside will do)
        float away = max(dot(way, forward), 1e-3);
        float2 at = float2(dot(way, right) / dot(right, right), -dot(way, up) / dot(up, up)) / away;
        return (clamp(at, -16, 16) * 0.5 + 0.5) * size;
    }
};

struct Lamp
{
    float3 place;
    float radius;
    Bands strength; // what falls on a surface facing it one unit away
    float3 along;   // the middle of where it shines to
    float power;    // 0: it shines all round
    float inner;    // cosines of where its light begins to get less, and where it ends
    float outer;
    uint far;       // it lights the surroundings, and nothing else
    float holder;   // nothing this near stops its light
    float3 right;   // how far to the right and up of a picture's middle a way goes, 1 being its edge
    int picture;
    float3 up;
    uint throws;    // not 0: it throws that picture
    float bright;   // how bright an eye finds its strength
    float usual;    // and that of a lamp that comes and goes, while it is there
    float fading;   // by how much that was another a few frames ago
    uint carried;   // not 0: the viewer holds it, and it only gets as far from them as there is room; which one it is
};

// One of the game's draws that shines.
struct Shiner
{
    uint* indices;
    Vertex* vertices;
    uint material;
    uint triangles;
    uint first; // the number of its first ember
    uint count; // how many it has
    uint how;   // into 4 to the power of how many parts each triangle is cut; and 16: the viewer holds it
    uint every; // where each of its triangles is followed by its turned copy: 2; else 1 (or 0)
};

// A place on one of them.
struct Ember
{
    float3 place;
    uint flat;   // the side it shines to, or 0: to all
    uint2 light; // what falls from it on a surface facing it one unit away
    float area;
    uint spare;
};

// One of the game's draws that shows how something dazzles the eye.
struct Glare
{
    uint* indices;
    Vertex* vertices;
    Vertex* verticesBefore;
    int shift;      // as in Part
    uint triangles;
    uint first;     // how many the ones before it have together
    uint how;       // GLARE_
};

static const uint GLARE_HELD = 1; // what dazzles is what the viewer holds
static const uint GLARE_FAR = 2;  // or in the surroundings
static const uint GLARE_TWICE = 4; // each of its triangles is followed by its turned copy

// What shines is one light with what is near it, where it is of the same kind: so many are told apart at once, of which
// each odd one is held by the viewer, and each second pair of them flames.
static const uint GROUPS = 1024;
static const uint GROUP_HELD = 1;
static const uint GROUP_FLAMES = 2;
static const uint NONE = 0xffffffff;

struct Spark
{
    float3 place;
    uint flat; // as in Ember
};

static const uint SPARKS = 8;

// Something that shines in many places near each other, as one light.
struct Glow
{
    Bands strength; // of all of them
    float3 middle;
    float radius;   // hardly any of them is further from there
    float bright;
    float square;   // of the radius of a ball that is as bright and shines as much
    uint held;      // the viewer holds it
    uint spare;
    Spark sparks[SPARKS]; // some of the places, each for an equal share
};

// A place on a patch of the scene, where its light is looked at.
struct Spot
{
    float3 place;
    uint flat;
    uint normal;
    uint far;
};

// What is being learnt of a patch's light.
struct Known
{
    Bands rest;  // what falls there but straight from sun and known lamps
    float sun;   // how often the sun got there
    float suns;  // of so many times
    float count; // how often it was looked at
    float split; // how sure it is that a wall goes through it
    float3 anchor; // where that is judged from
    float trend; // how much of `rest` is about to be another, because a light is
    Bands moving; // what falls there from lamps that move, over other surfaces
    float outdoor; // how bright the light outside was, in lux, when it was last learnt for: `Frame`'s `outdoor`
};

// And what came of it, for all who meet it.
struct Gist
{
    Bands all;  // the light that falls there
    uint2 rest; // that of it which is neither straight from the sun nor from a lamp it knows
    uint2 moving; // that of it which comes from lamps that move
    uint flags; // and in the upper half how much of what is straight from there comes from about one side
    float trend; // how much of it is about to be another
    uint towards; // that side
    uint told;    // a lamp, from 1, that shines there and that the patch may not know
};

static const uint GIST_READY = 1;
static const uint GIST_MIXED = 2; // shadows end on it
static const uint GIST_SPLIT = 4; // a wall goes through it: it is not known which side it speaks of

struct Cells
{
    uint* keys;   // 0: nothing is kept there
    uint* used;   // the frame it was last asked for in
    uint* met;    // and the one light went over it in
    Spot* spots;
    Known* known;
    Gist* gists;
    uint* lamps;  // for each some lamps it knows: their numbers from 1, and how often each gets there in the upper half
    uint* tests;  // what was learnt of those since: how often it was looked for, and in the lower half how often it was there
    float2* tallies; // and all that until then
    uint* list;   // the ones to look at in this frame
};

// How much work there is for a pass that finds out only then.
struct Count
{
    uint3 groups;
    uint items;

    // Where the next one goes.
    static uint add(Count* count)
    {
        uint at;
        InterlockedAdd(count.items, 1, at);
        if (at % 64 == 0)
            InterlockedAdd(count.groups.x, 1);
        return at;
    }
};

// Light bent or mirrored on its way from the sun, as shaders/caustic_cells.slang keeps it.

// A tile of the plane that faces the sun, as it is kept in its place for its level: the places repeat, so that the
// tiles around the eye always have one.
struct CausticTile
{
    int2 at;     // which of its level's tiles it is: where it is on the plane, in its widths from the axes' crossing
    uint wanted; // the frame a surface last asked for light from it, or 0
    uint asked;  // how many tiles around it light may come from, the most that was asked since it was last sent paths
    uint reach;  // and as far around it as paths are sent
    uint run;    // in how many frames in a row they were
    uint lit;    // the frame a path last laid light down where it is, or 0
    uint mirrors; // the frame something under it was last found to mirror the sun's light onto something else, or 0
    // Of its 8 by 8 squares, one bit each (the first row in the lowest bits): those a path sent from it this frame met
    // something that bends or mirrors the sun's light under, and those found so in each of the two frames before
    uint marksLow;
    uint marksHigh;
    uint2 found;
    uint2 foundBefore;
    // Of the squares, the same of where it is on the plane: those a path laid light down in, in this frame, since the
    // last LANDED_EVERY frames began, and in those before
    uint2 landing;
    uint2 landed;
    uint2 landedBefore;
    // Of a lamp's tile: the squares sent many paths, each decided anew only in the frames it is its turn (so that one
    // sent one path in turn, standing for the frames until its next turn, is not sent many in those too)
    uint2 sending;
};

// A lamp that paths are sent from as from the sun, kept from frame to frame (shaders/caustics_plan.slang).
struct CausticLamp
{
    float3 place;
    uint lamp;    // its number in the frame's lamps, 1 more; 0: none
    uint carried; // as the lamp has it
    uint since;   // in how many frames in a row it was sent paths, this one too
    uint moved;   // the last frame it moved or turned in
    uint way;     // where it shines to, packed (`packWay`), to see whether it turns
};

// The work for passes that find out only on the card, and what is kept from frame to frame.
struct CausticWork
{
    uint3 cast;  // groups of paths in this frame
    uint sent;   // how many tiles they are sent from
    uint3 keep;  // groups of patches to go through
    uint laid;   // how many paths laid their light down
    uint squares; // how many squares of the tiles are sent many paths, in a grid
    uint explored; // and how many only one, to find out whether anything under them bends or mirrors the sun's light
    // (kept from frame to frame)
    uint cells;  // how many places are taken
    uint lost;   // how often a patch found no room, ever
    float lampLight; // what the brightest lamp paths are sent from brings one metre away, on each unit of a surface
};

// What the optics of the eye or of a camera do to the picture (shaders/sight.slang, crates/specter-core/src/sight.rs).
struct Optics
{
    float2* near;       // two planes of complex numbers (red and green, blue), NEAR_WIDE by NEAR_HIGH each
    float2* far;        // and FAR_WIDE by FAR_HIGH
    float4* nearKernel; // what the spread is on each, as waves: (red + green) / 2, (red - green) / 2, blue
    float4* farKernel;
    float* state;       // how much of the sun is seen; how near the middle of the picture is (1 over meters); whether
                        // anything is spread (1) or not (0)
    float4* blurred;    // depth of field: the picture as the lens draws it, near and far things blurred
    float4* before;     // the picture as it was before the camera's lens: for what reads beside each pixel
    float4* tiles;      // depth of field: the most any pixel in each 16 by 16 square is spread (.x)
    float4* ghostLight; // the light a lens's ghosts are of, a far texel each at its finest, at GHOST_LEVELS levels
    float4* ghostImage; // and what they draw of it, a far texel each
    float4* over;       // light beyond what each pixel of the traced picture holds (as large as it): `showFound`
    uint flags;         // OPTICS_*
    uint cell;          // pixels a near texel is wide; a far one is 4 times as wide
    uint2 nearUsed;     // texels of each grid that the picture covers
    uint2 farUsed;
    float cellAngle;    // radians a near texel is wide
    float white;        // the light the screen shows as white (in what the picture holds)
    float sunWithin;    // the cosine of how far from the sun's middle its disc ends, and a little more
    uint blades;        // of a camera's iris: 0 round
    float faces;        // half the range of ways each blade's edge faces
    float focus;        // 1 over the meters the camera is focused at
    float blurAt;       // pixels a point is spread over, as wide as it is out of focus in 1 over meters
    float frontApart;   // how far the lens's front opening is from its iris, as seen from where a pixel is: per its tangent
    float front;        // and how wide it is, both as shares of the widest iris
    float iris;         // how wide the iris is open, as a share of its widest (the radius of a disc as large)
    float bladesIn;     // how far in its blades reach: the largest circle in the opening, as a share of its widest
    float reach;        // the most pixels a point is blurred over (radius)
    float awayPupil;    // the tangent of where a pixel is, over that of the light that reaches the sensor there
    uint seed;
    float pupil;        // the eye's pupil, in meters
    float acuity;       // pixels the eye, adapted to the dark, smears what it sees (a standard deviation): 0 none
    float adapted;      // the light it is adapted to, cd/m²
    uint ghostCount;    // of `ghosts`
    uint2 unused;
    float4 own;         // the share of light that stays in a pixel's own near texel
    float4 electrons;   // sensor: electrons for each unit of light the picture holds, of each channel
    float4 readNoise;   // and the variance that reading adds, in electrons squared
    float4 leftColour;  // how much larger each channel is drawn than green, as a share
    float4 table[704];  // light per steradian at angles FIRST times 2 to the power of each over 32; .a: share an iris spreads,
                        // or the eye's lens breaks into needles
    float4 inner[16];   // share of light in the near texels next to a point's (sight.rs: inner_index)
    float4 sunDisc[128]; // the spread of the sun's disc, out to SUN_REACH of its radii (sight.rs: over_disc)
    float4 ghosts[32];  // two each: where its middle is as a share of where the light is, and its radius (a tangent);
                        // the share of the light it holds
};

// Keep the temporal estimate independent of its spatial reconstruction.
// Only the reader uses resolved, so diffusion cannot accumulate over time.
struct CausticReceiver
{
    Bands mean;
    Bands resolved;
    int4 grid; // cell xyz, side | level << 3 | source << 9
};

struct Caustics
{
    uint* keys;    // for each place: 0, or what the patch kept there is known by
    uint* sums;    // what came to it in this frame of each wavelength, in steps
    CausticReceiver* held;   // what is known of the light that falls on each unit of its surface
    uint* states;  // in how many frames that was found, CAUSTIC_MOVING, CAUSTIC_ROSE and CAUSTIC_FELL
    uint* reached; // the frame the eye last looked for light on it
    float* squared; // what is known of the square of how bright what comes to it is, all wavelengths together
    CausticTile* tiles;
    uint* send;    // for each tile: the frame it is to be sent paths in
    uint* list;    // the tiles sent paths in this frame
    uint* squares; // and their squares: from the first on, those sent many; from the last back, those sent one
    CausticLamp* sources; // the lamps paths are sent from
    uint* lampsLit; // for each place in a coarse grid over the world: the frame a path from a lamp last laid light there
    CausticWork* work;
    float3 towards; // the way to the sun when the tiles were laid out, which their plane faces
    uint paths;    // how many to send in a frame
    uint truth;    // not 0: for the slow way, where all frames since it began are added up
    uint round;    // how many frames the passes ran in before this one: which tiles are looked under in turn
};

// What light falls on in a pixel of the traced picture.
struct Seen
{
    float3 place;
    uint flat;
    uint2 color; // how much of the light that falls there comes to the eye, of each wavelength; all 0: none does evenly
    uint normal;
    uint layer;  // LAYER_ it belongs to, and over that what is said where it is used
    uint2 clear; // and how much of what it gives back as from a mirror does
    uint view;   // the way from there to the eye
    uint gloss;  // how it mirrors: as a Gloss is packed
};

// For Seen, where it is for later: what its patch remembers is counted already, and what moving lamps bring is not, nor
// what it mirrors of others.
static const uint LATER_MOVING = 8;
// Then, from this bit on, in how many of 15 cases to look for what it mirrors.
static const uint LATER_GLANCES = 4;
// And: it lies in water, which its patch says (cells.slang's waterOf). (Its own bits are all taken)
static const uint LATER_WET = 4;
// For Seen, what the eye sees and what is kept for later, over the water it lies in or the pixel's number: it stands
// for the depths of water (rays.slang's Lit.depths). (Those take no more than 23 bits: not 8.4 million pixels)
static const uint SEEN_DEPTHS = 1u << 31;
// For Seen, in what mirrors: it is seen in a mirror itself
static const uint SEEN_TURNED = 128;

// And: it lies in the depth of a surface, and `dents` says where.
static const uint SEEN_DENTED = 64;

// A Dent of shaders/relief.slang, packed.
struct Dented
{
    uint which; // the texture of heights, and over that how high it is there, in 12 bits, and the level to read
    uint at;    // where in the texture
    float16_t4 steps;
};

static const uint GRAIN_LEVELS = 10;

// A small piece of what a kind of material is like from very near, for shaders/grain.slang; as in specter-render's grain.rs.
struct Grain
{
    uint leans;   // the number of the texture that says which way it leans
    uint besides; // and of the one with how much brighter it is than around there, and how much rougher
    float turns;  // TURNS_
    float wide;   // so many meters
    float spread[GRAIN_LEVELS]; // the mean square of how it leans, in each level

    float spreadAt(float level)
    {
        float at = clamp(level, 0, GRAIN_LEVELS - 1);
        uint first = uint(at);
        return lerp(spread[first], spread[min(first + 1, GRAIN_LEVELS - 1)], at - first);
    }
};

// What the card keeps from frame to frame, for itself.
struct State
{
    float skyMean; // the brightness of what the picture of the sky sends down
    uint2 used;    // how many patches were asked for, in frames of even and of odd number
    float held[HANDS]; // how far from the eye the lamps are that the viewer holds
    uint glows;    // how many of them there are now
    uint skySun;   // the brightest of the picture of the sky, and its way: shaders/sky_sun.slang
    // What the eye is in, as shaders/hand.slang follows it each frame before anything looks from there: 0 air, else
    // the material of the medium, 1 more; where a face of it is, and its packed normal on the side away from the medium
    uint eyeIn;
    float3 eyeAt;
    uint eyeOut;
    // Where the eye was then, and whether that is known
    float3 eyeWas;
    uint eyeKnown;
    // Where rays from the eye begin: the eye, but off a face of a medium that it is on, on the side it is found on
    float3 eyeFrom;
    // In how many frames in a row the nearest face seen said the eye is in other than it is taken to be in
    uint eyeDoubt;
    // What the middle of the picture showed, as the frame before found it: how far from the eye, 0 the sky; and how far
    // it seemed to have gone since the one before that
    float gazeAway;
    float3 gazeStep;
    // Where the eye was half the time light is gathered for ago, and all of it, as it turns its own way while the head
    // turns; and as it turns with the head, as it does for what the viewer holds: shaders/hand.slang, for this frame
    Eye blurEyes[4];
    // How much of the picture of the sky is plain, gradients that are painted with nothing in front (shaders/sky.slang):
    // where it is, the air's own light stands in for it
    float skyPlain;
    // The middle of the sun the sky's picture shows: the sum of the ways of its squares as bright as `Frame.skySunHalf`
    // at least, near `Frame.skySunWas`, MIDDLE_ONE to one, and how many (shaders/sky_sun.slang)
    int4 skyMiddle;
};

static const uint HANDS = 8;

// What CIE's model of how colours look (CAM16) needs to know of a viewer: how they are used to light, in what is around.
// As specter_core::appearance::Viewing.
struct Viewing
{
    float3 gains;   // what each of the three is multiplied by, for the white they are used to
    float lit;      // F_L
    float bright;   // N_bb, which is also N_cb
    float power;    // c times z: the power lightness goes with
    float white;    // A_w: what white sends on
    float tint;     // 50000 / 13 times N_c times N_cb
    float pale;     // (1.64 - 0.29^n)^0.73
    float surround; // c
};

// From light where 1 is the white the eye is used to, to light where 1 is the screen's white: as
// specter_core::appearance::Look.
struct Seeing
{
    float3 toCones[3]; // from light, with what the rods add, to what CAM16 adapts in for the viewer in the scene
    Viewing scene;
    Viewing screen;
    float3 fromCones[3]; // from what CAM16 adapts in for the viewer at the screen to light as the screen tells it
    float cones; // how much of what the eye sees the cones see (CIE 191's m)
    float3 rods; // what the rods see, of each of what they take of light
    float knee;  // lightness from here on is rolled into the screen's white
    float shown; // what the screen's light is multiplied by at last
};

// A star: its way among the stars (x toward the equinox, z toward the north celestial pole), and its light outside the
// air on a surface facing it. As specter_core::stars::Star.
struct Star
{
    float3 way;
    float unused;
    Bands light;
};

struct Frame
{
    Eye eye;
    Eye before; // where it was a frame ago
    uint2 size; // of the traced picture
    uint2 shown;
    float2 jitter; // how far from the middle of its pixel each ray goes through the picture
    float unitsPerMeter;
    float spread; // how much wider a ray as wide as a shown pixel gets with each unit of its way
    Instance* instances;
    Material* materials;
    int sky; // six pictures of what the game draws behind everything, or -1
    uint view;
    uint cleaned;
    uint number;
    Seen* seen;
    State* state;
    float4* sum;    // for the slow way: the light of all pictures so far
    uint summed;    // and how many those are, with this one
    uint flags;
    Lamp* lamps;
    uint lampCount;
    float skyStrength; // the brightness of what the sky sends down; its picture is made to fit that
    Bands sun;      // what falls on a surface facing it
    float3 sunTowards;
    float sunRadius;
    Bands skyPlain; // the sky's light, where there is no picture of it
    Cells cells;
    Count* counts;  // of the patches to look at, the places light is still to be found for, and what mirrors
    Seen* later;    // those places, and behind one for each pixel, those seen in mirrors
    Seen* shines;   // what mirrors: with the pixel each is for over its layer
    uint lampsFixed; // the lamps from there on come, go and move
    float sunFading; // by how much of itself the sun was another a few frames ago
    float outdoor;   // how bright the light outside is, in lux: the sun's on what faces it, and the sky's on the ground
    float3 skySunWas; // where the brightest of the sky's picture was last seen
    float skySunHalf; // and half its brightness there: 0 where the middle of what is that bright is not looked for
    float saturation;
    float exposure; // what light is multiplied by to be shown, where 1 is white
    float held;     // and what it is multiplied by in the traced picture
    uint glareCount; // how many triangles all glares have together
    float time; // in seconds, since it all began
    uint* meter;    // how much of the picture is how bright
    Shiner* shiners;
    Ember* embers;
    Glow* glows;
    uint4* groups;  // for each ember whose light it is part of: GROUPS of them, or NONE
    uint shinerCount;
    uint emberCount;
    float flame;    // how bright a flame is where the game shows it white
    uint burns;     // and whether it is as bright as one anywhere else
    Glare* glares;
    // 1 over how far what each pixel shows is from the eye, or 0: of frames of even and of odd number; and then how far it
    // was a frame ago
    float* depths;
    float2 jitterBefore; // as `jitter` was then
    float* deeps;   // for each texture of heights how deep it is, as a share of how wide it lies on a surface
    // Where in the depth of a surface light falls that `seen` has, then `shines`, then what `later` has for the latter: for
    // each pixel, and only if it says that it is SEEN_DENTED
    Dented* dents;
    Grain* grains; // one for each kind of material; or nothing
    // For each texture, how often it was seen larger than it is, where drawing it finer shows: if FRAME_LOOKING says so
    uint* looked;
    float deeper; // how much deeper the reliefs of surfaces are than found: 1 as found, 0 flat
    uint network; // actual neural grid in pixels, packed x/y, zero for full size
    Caustics caustics; // read where FRAME_CAUSTICS says so
    // For how many frames back light is gathered into this picture, 0: none; and what gathers it, BLUR_EYE or BLUR_CAMERA
    float blur;
    uint blurBy;
    // For each traced pixel, where what it shows was half that time ago and all of it, in its pixels from where it is now
    float4* paths;
    // For each tile of the shown picture, the longest of those in it, in shown pixels
    float4* blurTiles;
    float4* blurred; // what the blur makes of each shown pixel
    // The sky's light from the air for where the sun is (specter_core::air's table: AIR_ROWS by AIR_COLUMNS ways, each
    // the light but what the haze scatters once, then that for a phase of 1), or nothing; which way is up for it; what
    // its light is multiplied by to send down what the sky does, 0 where the sky's picture is kept; and the way to the
    // sun it is for, also under the horizon
    float4* air;
    float3 airUp;
    float airFit;
    float3 airSun;
    uint lens;
    // The stars (specter_core::stars), or nothing; the cells of the sky they are listed in, then the lists; the three
    // ways in the world toward the equinox, toward right ascension 6 hours and toward the north celestial pole; how much
    // they show (0 in the day); how wide each is seen, in radians; and what the air takes of starlight from straight up
    Star* stars;
    uint* starCells;
    float3 starsX;
    float starsOn;
    float3 starsY;
    float starsWide;
    float3 starsZ;
    float lensWidth;
    Bands starsDepth;
    Optics* optics;    // what the eye or the camera does to the picture; read where FRAME_OPTICS says so
    Seeing seeing;     // how light looks, in the scene and then on the screen (appearance.slang)
    uint4* probes;      // xyz world position as floats, w texture slot
    uint probeCount;
    float probeWhite;

    // A game adds flames to its picture, and each is as bright as its picture says. Real ones are the brighter the deeper
    // they are, up to where nothing gets through any more; and what is dim on a screen is far dimmer in the world. Of what
    // is shown as `shown` times white, all that lies over each other together, that is how much there is of it.
    float flaming(float shown)
    {
        return burns != 0 ? 2 * shown * shown / (1 + shown * shown * shown) : 1;
    }
};

// The scene says where the world ends in sky: light comes from nowhere else.
static const uint FRAME_CLOSED = 1;
// Some pixels of this frame count what they see of each texture in `looked`.
static const uint FRAME_LOOKING = 2;
// Nothing of a frame before is of this scene: what State keeps of it is not to be read.
static const uint FRAME_AFRESH = 4;
// The sun's light that water and clear solids bend, or mirrors turn, comes by paths from the sun: `caustics` has it.
static const uint FRAME_CAUSTICS = 8;
// The light is shown as it is, not as it looks (shaders/appearance.slang)
static const uint FRAME_AS_IT_IS = 32;
// The colours are shown without the tables of the screen (shaders/screen.slang)
static const uint FRAME_NO_TABLES = 64;
// What was made of the frame before is not to be mixed with this one: the view jumped, or light is held to another scale.
static const uint FRAME_CUT = 128;
static const uint FRAME_DIRECT_ONLY = 256;
static const uint FRAME_SCREEN_PATHS = 1024;
static const uint FRAME_SCREEN_REFLECTIONS = 2048;
static const uint FRAME_WORLD_SUN = 0x40000000u; // bit 30, above the six layer bits
static const uint FRAME_FILL = 0x80000000u; // enabled even on maps with no usable probes
static const uint FRAME_MOON_LIGHT = 4096; // directional slot currently carries reflected moonlight
static const uint FRAME_NIGHT_STARS = 16384; // clock-driven sky resolved at output resolution
static const uint FRAME_MOON_VISIBLE = 8192; // real sky body, including in daylight
// The wavelengths of what is seen part where they go out of what bends them unlike each other (rays.slang's Parting).
static const uint FRAME_PARTS = 16;
// And whether they part in the eye's own picture too, frame by frame. Not yet: what a pixel holds of one group of them in
// a frame may lie outside what the traced picture can hold (below 0 in `wide`: 500 nm has red at -0.73), and `exposed`
// cuts that off frame by frame, which adds light over many frames (white through glass that parts it: 6.5% brighter
// and 11% redder). The slow way sums its frames before it cuts anything off, and paths from the sun land in sums of each
// wavelength: only those part, until the traced picture holds every wavelength at 0 or more.
static const bool SEEN_PARTS = false;

static const uint VIEW_COLOR = 0;
static const uint VIEW_NORMAL = 1;
static const uint VIEW_MATERIAL = 2;
static const uint VIEW_PLAIN = 3; // colours without light

static const uint LAYER_WORLD = 1;
static const uint LAYER_FAR = 2;
static const uint LAYER_HELD = 4;
static const uint LAYER_OWN = 8; // only for rays that do not come straight from the eye
static const uint LAYER_OPENING = 16; // where the world ends in sky
static const uint LAYER_GLARE = 32; // what is nowhere but in the eye

[[vk::binding(0, 0)]] RaytracingAccelerationStructure scene;
[[vk::binding(1, 0)]] SamplerState smooth;
[[vk::binding(2, 0)]] [[vk::image_format("rgba8")]] RWTexture2D<float4> picture;
// The traced picture: its light, and what is known of the surface each pixel shows
[[vk::binding(3, 0)]] [[vk::image_format("rgba16f")]] RWTexture2D<float4> light;
[[vk::binding(4, 0)]] [[vk::image_format("r11f_g11f_b10f")]] RWTexture2D<float3> diffuseGuide;
[[vk::binding(5, 0)]] [[vk::image_format("r11f_g11f_b10f")]] RWTexture2D<float3> specularGuide;
[[vk::binding(6, 0)]] [[vk::image_format("rgba16f")]] RWTexture2D<float4> normalGuide; // and the roughness
[[vk::binding(7, 0)]] [[vk::image_format("r32f")]] RWTexture2D<float> depthGuide;
[[vk::binding(8, 0)]] [[vk::image_format("rg16f")]] RWTexture2D<float2> motionGuide;
[[vk::binding(9, 0)]] [[vk::image_format("rg16f")]] RWTexture2D<float2> mirroredGuide; // motion of what is mirrored
[[vk::binding(10, 0)]] [[vk::image_format("rgba16f")]] RWTexture2D<float4> clean;
[[vk::binding(0, 1)]] Texture2D textures[];

[[vk::push_constant]] ConstantBuffer<Frame*> frame;

static const uint STAR_CELLS = 16; // specter_core::stars::CELLS

// The cell of the sky a way among the stars lies in, as specter_core::stars::cell.
uint starCell(float3 way)
{
    float3 size = abs(way);
    uint axis = size.x >= size.y && size.x >= size.z ? 0 : size.y >= size.z ? 1 : 2;
    uint face = axis * 2 + (way[axis] < 0 ? 1 : 0);
    float u = way[(axis + 1) % 3] / size[axis], v = way[(axis + 2) % 3] / size[axis];
    uint x = min(uint((u + 1) * 0.5 * STAR_CELLS), STAR_CELLS - 1);
    uint y = min(uint((v + 1) * 0.5 * STAR_CELLS), STAR_CELLS - 1);
    return (face * STAR_CELLS + y) * STAR_CELLS + x;
}

// Map pixels to rays directly. No oversized rectilinear image, missing
// corners or resampling of the HUD. The inverse below also applies to the
// previous camera, reflected motion and intermediate shutter positions.
float2 lensScale()
{
    return frame->lensWidth * float2(1, float(frame->shown.y) / frame->shown.x);
}

float3 cameraRay(Eye eye, float2 at)
{
    if (frame->lens == 0)
        return eye.forward + eye.right * at.x - eye.up * at.y;
    float2 p = at * lensScale();
    float3 right = normalize(eye.right), down = -normalize(eye.up);
    if (frame->lens == 4)
        return eye.forward * (1 - 0.25 * dot(p, p)) + right * p.x + down * p.y;
    if (frame->lens == 3)
        return eye.forward * cos(p.x) + right * sin(p.x) + down * p.y;
    // Panini D=1. Natural uses the same horizontal half-angle mapping,
    // a gentler vertical squeeze and a separate half-angle for elevation.
    float q = 0.25 * p.x * p.x;
    float3 horizontal = (eye.forward * (1 - q) + right * p.x) / (1 + q);
    if (frame->lens == 2)
        return horizontal + down * (p.y / (1 + q));
    float v = p.y / (1 + 0.35 * q);
    return horizontal * max(1 - 0.25 * v * v, 0.001) + down * v;
}

float2 panorama(Eye eye, float3 direction)
{
    float3 d = normalize(direction);
    float x = dot(d, normalize(eye.right)), y = -dot(d, normalize(eye.up)), z = dot(d, eye.forward);
    float h = max(length(float2(x, z)), 1e-6);
    float2 p;
    if (frame->lens == 4)
        p = 2 * float2(x, y) / max(1 + z, 1e-6);
    else if (frame->lens == 3)
        p = float2(atan2(x, z), y / h);
    else
    {
        p.x = 2 * x / max(h + z, 1e-6);
        float q = 0.25 * p.x * p.x;
        p.y = frame->lens == 2 ? y * (1 + q) / h : 2 * y * (1 + 0.35 * q) / (1 + h);
    }
    return clamp(p / lensScale(), -16, 16);
}

// Forward Z changes sign at 90 degrees. Use radial distance consistently
// for the depth guide and the previous frame visibility check in wide mode.
float lensDepth(Eye eye, float3 delta)
{
    return frame->lens != 0 ? length(delta) : dot(delta, eye.forward);
}

// The traced picture and its guides tell colours by a red, green and blue that are purer than a screen's (ITU-R BT.2020):
// so even those that a screen can not show, as of red paper under a candle, have some of each and none below 0. What
// cleans the picture can not do with less.
float3 wide(float3 c)
{
    return float3(dot(c, float3(0.627404, 0.329283, 0.043313)), dot(c, float3(0.069097, 0.919540, 0.011362)),
        dot(c, float3(0.016391, 0.088013, 0.895595)));
}

// And back to those of a screen.
float3 narrow(float3 c)
{
    return float3(dot(c, float3(1.660491, -0.587641, -0.072850)), dot(c, float3(-0.124550, 1.132900, -0.008349)),
        dot(c, float3(-0.018151, -0.100579, 1.118730)));
}

// The most a pixel of the traced picture holds: a half float ends at 65504, and past that it is no number at all, which
// the cleaning spreads over all that looks alike.
static const float MOST_HELD = 60000;

// Light no brighter than a pixel can hold, of the same colour: what is brighter is dimmed as a whole, as it would not
// be the same colour if only its brightest part were. (What is no number is none, and what is endless very much)
float3 heldOf(float3 c)
{
    c = clamp(select(isnan(c), 0, c), -1e30, 1e30);
    float most = max(c.r, max(c.g, c.b));
    return max(most > MOST_HELD ? c * (MOST_HELD / most) : c, 0);
}

// Light as it goes into the traced picture: no more than a pixel can hold.
float3 exposed(Bands bands)
{
    float3 c = bands.color();
    return heldOf(wide(clamp(select(isnan(c), 0, c), -1e30, 1e30)) * frame->held);
}

// The brightest light there is, in candela per square metre: the sun's disc is 1.6e9.
static const float MOST_FOUND = 4e9;

// Light as it goes into the traced picture where the eye's path found it: what a pixel can not hold of it (the sun in a
// mirror or in calm water is far brighter) is kept aside for the optics to spread, as bright as it is.
void showFound(uint2 pixel, Bands bands)
{
    float3 c = bands.color();
    c = min(wide(clamp(select(isnan(c), 0, c), 0, 1e30)), MOST_FOUND) * frame->held;
    float3 held = heldOf(c);
    light[pixel] = float4(held, 1);
    if (frame->optics != nullptr)
        frame->optics->over[pixel.y * frame->size.x + pixel.x] = float4(max(c - held, 0), 0);
}

// Light added to what a pixel holds already: the sum, too, no more than it can hold.
void lighten(uint2 pixel, float3 more)
{
    light[pixel] = float4(heldOf(light[pixel].rgb + more), 1);
}

float3 unpackDirection(uint packed)
{
    int2 both = int2(int(packed << 16) >> 16, int(packed) >> 16);
    float2 p = max(float2(both) / 32767.0, -1.0);
    float3 n = float3(p, 1.0 - abs(p.x) - abs(p.y));
    if (n.z < 0)
        n.xy = (1.0 - abs(n.yx)) * select(n.xy >= 0, 1.0, -1.0);
    return normalize(n);
}

// A place on a triangle, read from the instance it belongs to.
struct Surface
{
    float3 flat;   // the triangle's own normal, in the world, on the side it is seen from outside
    float3 normal; // the one between its corners
    float2 uv;
    float second;
    float4 paint;
    uint material;
    float texelSpread; // texture widths crossed by one unit of length along the surface
};

uint packDirection(float3 n)
{
    n /= max(abs(n.x) + abs(n.y) + abs(n.z), 1e-20);
    if (n.z < 0)
        n.xy = (1 - abs(n.yx)) * select(n.xy >= 0, 1.0, -1.0);
    int2 both = int2(round(clamp(n.xy, -1.0, 1.0) * 32767));
    return uint(both.x & 0xffff) | uint(both.y) << 16;
}

float3 toLight(float3 c)
{
    return select(c <= 0.04045, c / 12.92, pow((c + 0.055) / 1.055, 2.4));
}

float4 unpackPaint(uint packed)
{
    float4 c = float4(packed >> uint4(0, 8, 16, 24) & 0xff) / 255.0;
    return float4(toLight(c.rgb), c.a);
}

Surface surfaceAt(uint instance, uint part, uint triangle, float2 corner, float3x4 toWorld)
{
    Instance m = frame.instances[instance];
    Part p = m.parts[part];
    uint first = p.firstIndex + triangle * 3;
    Surface s = surfaceOn(m.vertices[m.indices[first]], m.vertices[m.indices[first + 1]],
        m.vertices[m.indices[first + 2]], corner, toWorld);
    s.material = m.material == OWN_MATERIAL ? p.material : m.material;
    return s;
}

uint materialOf(uint instance, uint part)
{
    Instance* m = frame->instances + instance;
    return m.material == OWN_MATERIAL ? m.parts[part].material : m.material;
}

// A place on a triangle that a ray may go through: what it takes to find out, and no more.
struct Veil
{
    float3 flat;
    float2 uv;
    float second;
    float paint; // its alpha
    float texelSpread;

    static Veil at(uint instance, uint part, uint triangle, float2 corner, float3x4 toWorld)
    {
        Instance* m = frame->instances + instance;
        uint* index = m.indices + m.parts[part].firstIndex + triangle * 3;
        Vertex a = m.vertices[index[0]], b = m.vertices[index[1]], c = m.vertices[index[2]];
        float3 across = cross(mul((float3x3)toWorld, b.position - a.position),
            mul((float3x3)toWorld, c.position - a.position));
        float area = length(across);
        float3 w = float3(1 - corner.x - corner.y, corner);
        Veil veil;
        veil.flat = across / max(area, 1e-20);
        veil.uv = a.uv * w.x + b.uv * w.y + c.uv * w.z;
        veil.second = a.second * w.x + b.second * w.y + c.second * w.z;
        veil.paint = dot(w, float3(a.paint >> 24, b.paint >> 24, c.paint >> 24)) / 255;
        // A wire draw is a cutout. Convert the barycentric weights to
        // distances to the three projected edges. Use the same footprint
        // for the original ray, shadow tests and reflected views.
        if ((frame->materials[materialOf(instance, part)].flags & MATERIAL_WIRE) != 0)
        {
            float3 point = a.position * w.x + b.position * w.y + c.position * w.z;
            float3 eye = mul(toWorld, float4(point, 1)) - frame->eye.position;
            float3 ab = mul((float3x3)toWorld, b.position - a.position);
            float3 ac = mul((float3x3)toWorld, c.position - a.position);
            float3 lengths = float3(length(cross(ac - ab, eye)), length(cross(ac, eye)), length(cross(ab, eye)));
            float3 edge = w * abs(dot(across, eye)) / max(lengths, 1e-10);
            // The texture LOD bias can make frame.spread zero. Line
            // coverage depends on the ray grid, independently of filtering.
            float pixel = 2.0 * frame->lensWidth / frame->size.x;
            veil.paint = min(edge.x, min(edge.y, edge.z)) <= pixel * length(eye) ? 1 : 0;
        }
        float2 u = b.uv - a.uv, v = c.uv - a.uv;
        veil.texelSpread = sqrt(abs(u.x * v.y - u.y * v.x) / max(area, 1e-20));
        return veil;
    }

    // As `shownAt` has it
    float alpha(Material* m, float footprint)
    {
        uint flags = m.flags;
        float most = m.alpha * paint;
        if ((flags & MATERIAL_EVEN) != 0 || most <= 0)
            return most;
        float shape = m.base >= 0 ? texel(m.base, uv, footprint, flags).a : 1;
        float by = secondAt(flags, m.base2, m.mixed, uv, second, footprint);
        if (by > 0)
            shape = lerp(shape, texel(m.base2, uv, footprint, flags).a, by);
        return most * shape;
    }
};

// The same from the triangle's corners, without a word on its material.
Surface surfaceOn(Vertex a, Vertex b, Vertex c, float2 corner, float3x4 toWorld)
{
    float3 w = float3(1 - corner.x - corner.y, corner);
    float3 ab = mul((float3x3)toWorld, b.position - a.position);
    float3 ac = mul((float3x3)toWorld, c.position - a.position);
    float3 across = cross(ab, ac);
    float area = length(across);

    Surface s;
    s.flat = across / max(area, 1e-20);
    float3 n = unpackDirection(a.normal) * w.x + unpackDirection(b.normal) * w.y + unpackDirection(c.normal) * w.z;
    // (instances are turned, moved and scaled evenly, so a normal goes the way a length does)
    s.normal = normalize(mul((float3x3)toWorld, n));
    // Seen from behind, where that can be
    if (dot(s.normal, s.flat) < 0)
        s.normal = -s.normal;
    s.uv = a.uv * w.x + b.uv * w.y + c.uv * w.z;
    s.second = a.second * w.x + b.second * w.y + c.second * w.z;
    s.paint = unpackPaint(a.paint) * w.x + unpackPaint(b.paint) * w.y + unpackPaint(c.paint) * w.z;
    s.material = 0;
    float2 u = b.uv - a.uv, v = c.uv - a.uv;
    s.texelSpread = sqrt(abs(u.x * v.y - u.y * v.x) / max(area, 1e-20));
    return s;
}

// A place on a triangle now, and where the same place was a frame ago.
struct Places
{
    float3 now;
    float3 before;
};

Places placesAt(uint instance, uint part, uint triangle, float2 corner, float3x4 toWorld)
{
    Instance m = frame.instances[instance];
    Part p = m.parts[part];
    uint first = p.firstIndex + triangle * 3;
    uint3 v = uint3(m.indices[first], m.indices[first + 1], m.indices[first + 2]);
    float3 w = float3(1 - corner.x - corner.y, corner);
    Places places;
    float3 at = m.vertices[v.x].position * w.x + m.vertices[v.y].position * w.y + m.vertices[v.z].position * w.z;
    places.now = mul(toWorld, float4(at, 1));
    if (p.shift == NOT_SEEN)
    {
        places.before = places.now;
        return places;
    }
    Vertex* old = m.verticesBefore;
    v = uint3(int3(v) + p.shift);
    at = old[v.x].position * w.x + old[v.y].position * w.y + old[v.z].position * w.z;
    places.before = mul(m.before, float4(at, 1));
    return places;
}

// The turn a matrix that turns makes, as its axis as long as its angle.
float3 turnOf(float3x3 r)
{
    float3 axis = float3(r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]);
    float sine = length(axis) / 2;
    float cosine = (r[0][0] + r[1][1] + r[2][2] - 1) / 2;
    return sine > 1e-7 ? axis * (atan2(sine, cosine) / (2 * sine)) : axis / 2;
}

// `v` turned by that.
float3 turnedBy(float3 v, float3 by)
{
    float angle = length(by);
    if (angle < 1e-7)
        return v + cross(by, v);
    float3 axis = by / angle;
    float c = cos(angle);
    return v * c + cross(axis, v) * sin(angle) + axis * (dot(axis, v) * (1 - c));
}

// What undoes a matrix.
float3x3 undone(float3x3 m)
{
    float3 x = cross(m[1], m[2]), y = cross(m[2], m[0]), z = cross(m[0], m[1]);
    return transpose(float3x3(x, y, z)) / dot(m[0], x);
}

// Where a point of a surface goes while light is gathered. What it is on turns evenly and moves evenly, as it did from a
// frame ago to now, and bends evenly: so a wheel's rim goes round, as a straight way from where it was to where it is
// does not.
struct Course
{
    float3 at;    // where it is from where what it is on is, now
    float3 bends; // and how much further off that was a frame ago, but for the turn
    float3 turn;  // the turn from now to a frame ago, as its axis as long as its angle
    float3 now;   // where what it is on is
    float3 step;  // and how far off that was a frame ago

    // Where it was so many frames ago (and on as it went, beyond one)
    float3 back(float frames)
    {
        return now + step * frames + turnedBy(at + bends * frames, turn * frames);
    }
};

Course courseAt(uint instance, uint part, uint triangle, float2 corner, float3x4 toWorld)
{
    Instance m = frame.instances[instance];
    Part p = m.parts[part];
    uint first = p.firstIndex + triangle * 3;
    uint3 v = uint3(m.indices[first], m.indices[first + 1], m.indices[first + 2]);
    float3 w = float3(1 - corner.x - corner.y, corner);
    float3 at = m.vertices[v.x].position * w.x + m.vertices[v.y].position * w.y + m.vertices[v.z].position * w.z;
    float3x3 turned = (float3x3)toWorld;
    Course path;
    path.at = mul(turned, at);
    path.now = float3(toWorld[0].w, toWorld[1].w, toWorld[2].w);
    path.bends = 0;
    path.turn = 0;
    path.step = 0;
    if (p.shift == NOT_SEEN)
        return path;
    Vertex* old = m.verticesBefore;
    v = uint3(int3(v) + p.shift);
    float3 was = old[v.x].position * w.x + old[v.y].position * w.y + old[v.z].position * w.z;
    path.bends = mul(turned, was - at);
    path.turn = turnOf(mul((float3x3)m.before, undone(turned)));
    path.step = float3(m.before[0].w, m.before[1].w, m.before[2].w) - path.now;
    return path;
}

static const uint BLUR_EYE = 0;
static const uint BLUR_CAMERA = 1;

// Where the eye was so many frames ago, as it went from where it was a frame ago to where it is evenly. An eye that
// looks at something turns against the head to stay on it (and does not see while it jumps to the next), so all it
// turns is towards what it looks at from where it is: `gaze` is that, or 0 for what is as far as the sky. A camera, and
// an eye with what the viewer holds, turns as the head does.
Eye eyeBack(Eye now, Eye before, float frames, bool follows, float3 gaze, float3 gazeStep)
{
    Eye eye = now;
    eye.position = now.position + (before.position - now.position) * frames;
    float3 turn;
    if (follows)
    {
        if (all(gaze == 0))
            return eye;
        float3 was = normalize(gaze - gazeStep * frames - eye.position);
        float3 is = normalize(gaze - now.position);
        float3 axis = cross(is, was);
        float sine = length(axis);
        turn = sine > 1e-7 ? axis * (atan2(sine, dot(is, was)) / sine) : axis;
    }
    else
    {
        float3x3 from = float3x3(normalize(now.right), normalize(now.up), normalize(now.forward));
        float3x3 to = float3x3(normalize(before.right), normalize(before.up), normalize(before.forward));
        turn = turnOf(mul(transpose(to), from)) * frames;
    }
    eye.forward = turnedBy(now.forward, turn);
    eye.right = turnedBy(now.right, turn);
    eye.up = turnedBy(now.up, turn);
    return eye;
}

// What a surface is where a ray meets it.
struct Shown
{
    float3 color; // without light
    float3 glow;
    float alpha;
};

// What of a texture a ray sees at once where it meets it, in texture widths.
interface Print
{
    // It is told apart as closely as the eye can: what was drawn finer is worth reading
    static const bool CLOSE;

    // As wide and high as it is, with as much of the texture in it
    float even();
    float4 read(Texture2D t, float2 size, float2 uv, uint flags);

    // The same on something that lies there so many times for each time that this texture does
    This times(float often);
};

float2 kept(float2 uv, float2 size, float level, uint flags)
{
    bool2 clamped = bool2((flags & MATERIAL_CLAMPED_U) != 0, (flags & MATERIAL_CLAMPED_V) != 0);
    // (half a texel away from the edge, nothing of the far side is mixed in)
    float2 edge = min(0.5 * exp2(max(level, 0)) / size, 0.5);
    return select(clamped, clamp(uv, edge, 1 - edge), uv);
}

// As wide as it is high: enough where nobody looks closely.
extension float : Print
{
    static const bool CLOSE = false;

    float even() { return this; }

    This times(float often) { return this * abs(often); }

    float4 read(Texture2D t, float2 size, float2 uv, uint flags)
    {
        float level = log2(max(this * sqrt(size.x * size.y), 1e-6));
        return t.SampleLevel(smooth, kept(uv, size, level, flags), level);
    }
}

// What a round ray covers of a surface that lies at a slant to it is long and narrow: these are both ways through it.
struct Slant : Print
{
    float2 narrow;
    float2 wide;

    static const bool CLOSE = true;

    float even() { return sqrt(abs(narrow.x * wide.y - narrow.y * wide.x)); }

    This times(float often)
    {
        Slant other = { narrow * often, wide * often };
        return other;
    }

    float4 read(Texture2D t, float2 size, float2 uv, uint flags)
    {
        float level = log2(max(min(length(narrow * size), length(wide * size)), 1e-6));
        return t.SampleGrad(smooth, kept(uv, size, level, flags), narrow, wide);
    }
};

// A texture where a ray that sees this much of it meets it.
float4 texel<P : Print>(int number, float2 uv, P footprint, uint flags)
{
    Texture2D t = textures[NonUniformResourceIndex(number)];
    uint width, height;
    t.GetDimensions(width, height);
    return footprint.read(t, float2(width, height), uv, flags);
}

// How much of its second texture shows.
float secondAt<P : Print>(uint flags, int base2, int mixed, float2 uv, float second, P footprint)
{
    if (base2 < 0 || second <= 0)
        return 0;
    if (mixed < 0)
        return second;
    float2 says = texel(mixed, uv, footprint, flags).rg;
    return smoothstep(saturate(says.g - says.r), max(saturate(says.g + says.r), saturate(says.g - says.r) + 1e-3), second);
}

// Whether a surface lies across the eye's view as a card the game turns to it does: as the picture itself does.
bool turnedToEye(float3 flat)
{
    return abs(dot(flat, frame->eye.forward)) > 0.99995;
}

bool drifts(uint flags, float3 flat)
{
    return (flags & MATERIAL_DRIFTS) != 0 && turnedToEye(flat);
}

// The colours of one of a material's two textures there, as fine as they were drawn.
float4 colorsAt<P : Print>(Material m, int number, Maps maps, Maps before, float2 uv, P footprint)
{
    if (!P.CLOSE || maps.finer() == 0)
        return texel(number, uv, footprint, m.flags);
    float4 color = texel(int(maps.fine & 0xffff), uv, footprint, m.flags);
    if (maps.high())
        color.a = 1;
    float share = before.finer() == 0 ? comesIn(m) : 1;
    return share < 1 ? lerp(texel(number, uv, footprint, m.flags), color, share) : color;
}

// Counts how much larger than it is a texture is seen here: three for more than twice, one for less. What is seen as large as
// it is or smaller gains nothing from being drawn finer, and counts nothing.
void looked(Material m, Slant wide)
{
    if (m.base < 0)
        return;
    uint2 size;
    uint levels;
    textures[m.base].GetDimensions(0, size.x, size.y, levels);
    float level = log2(max(min(length(wide.narrow * size), length(wide.wide * size)), 1e-6));
    if (level < 0)
        InterlockedAdd(frame->looked[m.base], level < -1 ? 3u : 1u);
}

// A game may lay one more texture over the others, so that they look less blurred from near or less alike from afar. Where
// that is half as bright as white, which is so on the whole, it changes nothing.
float3 detailed<P : Print>(Material m, float3 color, float2 uv, P footprint)
{
    if (m.detail < 0)
        return color;
    float3 by = lerp(1, 2 * texel(m.detail, uv * m.often, footprint.times(m.often), 0).rgb, m.detailed);
    // (no surface gives back more light than there is)
    return min(color * max(by, 0), max(color, 1));
}

// Nothing real gives back less light than this: coal and black paint do about as much. Games have textures of dark wood and
// cloth that are far below, for lamps that shine as much brighter as it takes.
static const float BLACKEST = 0.015;

// A colour as something real can have it: of what is too dark more, and its hue stays. But where a game has nothing at all,
// it means that.
float3 likeReal(float3 color)
{
    static const float NOTHING = 0.0015;
    static const float HUELESS = 0.002; // (what is nearly black has no hue but that of how it was packed)
    float bright = dot(color, float3(0.2126, 0.7152, 0.0722));
    float least = BLACKEST * BLACKEST * saturate(bright / NOTHING);
    float now = sqrt(bright * bright + least);
    float less = HUELESS * BLACKEST * BLACKEST / (BLACKEST * BLACKEST + bright * bright);
    return (color + less) * (now / (bright + less));
}

// What a place on it has for a colour, which is `by` times as bright as its texture there. Nothing gets brighter than white.
float3 lifted(Material m, float3 color, float by)
{
    color *= by / (1 + color * max(by - 1, 0));
    const uint OVER = MATERIAL_ALPHA | MATERIAL_ADD | MATERIAL_MULTIPLY | MATERIAL_MEDIUM | MATERIAL_MIRROR;
    return (m.flags & OVER) == 0 ? likeReal(color) : color;
}

// What a material's texture says where a ray that sees this much of it meets it.
Shown shownAt<P : Print>(Material m, Surface s, P footprint)
{
    float2 uv = s.uv;
    float4 color = 1;
    if (m.base >= 0)
        color = colorsAt(m, m.base, m.maps, m.mapsBefore, uv, footprint);
    float second = secondAt(m.flags, m.base2, m.mixed, uv, s.second, footprint);
    if (second > 0)
        color = lerp(color, colorsAt(m, m.base2, m.maps2, m.mapsBefore2, uv, footprint), second);
    color.rgb = detailed(m, color.rgb, uv, footprint);
    if ((m.flags & MATERIAL_SHAPE) != 0)
        color.rgb = 1;
    float byAlpha = color.a * s.paint.a;
    color.rgb *= s.paint.rgb;
    Shown shown;
    shown.color = color.rgb * max(m.tint + byAlpha * m.tintByAlpha, 0);
    shown.glow = color.rgb * max(m.glow + byAlpha * m.glowByAlpha, 0) * (m.bright > 0 ? m.bright : 1 / frame->exposure);
    shown.alpha = m.alpha * ((m.flags & MATERIAL_EVEN) != 0 ? s.paint.a : byAlpha);
    // Screens and signs stand somewhere in the world. Smoke is drawn on cards, each as flat as the picture itself
    if (drifts(m.flags, s.flat))
    {
        shown.color += shown.glow / m.bright;
        shown.glow = 0;
    }
    return shown;
}

// Whether its own light lies over whatever is behind it: then it is a flame, or a spark, and as bright as one.
bool flames(Material m)
{
    return (m.flags & (MATERIAL_ADD | MATERIAL_PREMULTIPLIED)) != 0 && m.bright > 0;
}

// How a place on a surface gives back light as from a mirror, or many tiny ones that lean a little.
struct Gloss
{
    float rough;    // from 0, as a mirror, to 1
    float reflects; // how much of the light that falls straight on it; 0: none from nowhere
    float metal;    // how much of it is bare metal, of which that is not told yet (this is never packed)
    float lifts;    // how much brighter its colour is than its texture: see `lifted` (nor is this)

    uint pack()
    {
        return uint(round(saturate(rough) * 65535)) | uint(round(saturate(reflects) * 65535)) << 16;
    }

    static Gloss unpack(uint packed)
    {
        Gloss gloss;
        gloss.rough = float(packed & 0xffff) / 65535;
        gloss.reflects = float(packed >> 16) / 65535;
        gloss.metal = 0;
        gloss.lifts = 1;
        return gloss;
    }
};

// How much is seen yet of what came to be known of a surface last, from 0 to 1.
float comesIn(Material m)
{
    return saturate((frame->time - m.since) / COMES_IN);
}

// What both maps of a material have at a place: metal, lift, how much is hidden in gaps, roughness. `even`: what it is without one.
float4 stuffAt<P : Print>(Material m, uint maps, uint maps2, Surface s, P footprint, float4 even)
{
    uint first = maps >> 16, other = maps2 >> 16;
    float4 says = first == NO_MAP ? even : texel(int(first), s.uv, footprint, m.flags);
    if ((first == NO_MAP && other == NO_MAP) || s.second <= 0)
        return says;
    float second = secondAt(m.flags, m.base2, m.mixed, s.uv, s.second, footprint);
    if (second <= 0)
        return says;
    return lerp(says, other == NO_MAP ? even : texel(int(other), s.uv, footprint, m.flags), second);
}

Gloss glossAt<P : Print>(Material m, Surface s, P footprint)
{
    Gloss gloss;
    gloss.rough = float(m.gloss & 0xff) / 255;
    gloss.reflects = float(m.gloss >> 8 & 0xff) / 255;
    gloss.metal = float(m.gloss >> 16 & 0xff) / 255;
    gloss.lifts = 1;
    // A clear card turned to the eye is no surface, but how the game draws air that bends light, as over a fire
    // must be made universal: a pane seen exactly face on is taken for such a card then, and gives nothing back
    if ((m.flags & MATERIAL_CLEAR) != 0 && turnedToEye(s.flat))
        gloss.reflects = 0;
    if ((m.maps.both & m.maps2.both) == 0xffffffff)
        return gloss;
    float4 even = float4((gloss.metal + 0.125) / 1.25, 1.0 / 3, 0, gloss.rough);
    float4 says = stuffAt(m, m.maps.both, m.maps2.both, s, footprint, even);
    float share = comesIn(m);
    if (share < 1)
        says = lerp(stuffAt(m, m.mapsBefore.both, m.mapsBefore2.both, s, footprint, even), says, share);
    gloss.rough = says.a;
    gloss.metal = saturate(says.r * 1.25 - 0.125);
    gloss.lifts = exp2(says.g * 6 - 2); // (a third is one of the few numbers that a block keeps as it is)
    float open = 1 - says.b;
    gloss.reflects *= open * open;
    return gloss;
}

// Which way both maps have it lean there.
float2 leanAt<P : Print>(Material m, uint maps, uint maps2, Surface s, P footprint)
{
    uint first = maps & 0xffff, other = maps2 & 0xffff;
    float2 lean = first == NO_MAP ? 0 : texel(int(first), s.uv, footprint, m.flags).xy;
    if ((first == NO_MAP && other == NO_MAP) || s.second <= 0)
        return lean;
    float second = secondAt(m.flags, m.base2, m.mixed, s.uv, s.second, footprint);
    if (second <= 0)
        return lean;
    return lerp(lean, other == NO_MAP ? 0 : texel(int(other), s.uv, footprint, m.flags).xy, second);
}

// As far from the middle as a height can be in what was drawn finer, counted in how wide its places are: as in
// shaders/net.slang.
static const float HIGHEST = 2;

// Which way it leans besides, as its colours were drawn finer.
float2 fineAt<P : Print>(Material m, Maps maps, Maps before, float2 uv, P footprint)
{
    if (!P.CLOSE || !maps.high())
        return 0;
    Texture2D t = textures[NonUniformResourceIndex(maps.fine & 0xffff)];
    uint width, height;
    t.GetDimensions(width, height);
    float2 size = float2(width, height);
    float level = max(log2(max(footprint.even() * sqrt(size.x * size.y), 1e-6)), 0);
    // (from there on all is even)
    if (level >= maps.finer())
        return 0;
    // Three places around it say how high it gets to each side
    static const float UP = 0.28867513;
    float wide = exp2(level);
    float a = t.SampleLevel(smooth, kept(uv + float2(-0.5, -UP) * wide / size, size, level, m.flags), level).a;
    float b = t.SampleLevel(smooth, kept(uv + float2(0.5, -UP) * wide / size, size, level, m.flags), level).a;
    float c = t.SampleLevel(smooth, kept(uv + float2(0, 2 * UP) * wide / size, size, level, m.flags), level).a;
    float2 rises = float2(b - a, (c - (a + b) / 2) / (3 * UP)) * 2 * HIGHEST / wide;
    return -rises / sqrt(1 + dot(rises, rises)) * (before.high() ? 1 : comesIn(m));
}

// Bends the normal of a place on a triangle as the material's pictures have it, and `more` than that. It is looked at
// `along` this.
void bend<P : Print>(Material m, uint instance, uint part, uint triangle, float3x4 toWorld, float3 along,
    P footprint, float2 more, inout Surface s)
{
    if ((m.maps.both & m.maps2.both & 0xffff) == NO_MAP)
        return;
    float2 lean = leanAt(m, m.maps.both, m.maps2.both, s, footprint);
    float share = comesIn(m);
    if (share < 1)
        lean = lerp(leanAt(m, m.mapsBefore.both, m.mapsBefore2.both, s, footprint), lean, share);
    if (P.CLOSE && (m.maps.high() || m.maps2.high()))
    {
        float second = s.second > 0 ? secondAt(m.flags, m.base2, m.mixed, s.uv, s.second, footprint) : 0;
        if (second < 1)
            lean += (1 - second) * fineAt(m, m.maps, m.mapsBefore, s.uv, footprint);
        if (second > 0)
            lean += second * fineAt(m, m.maps2, m.mapsBefore2, s.uv, footprint);
    }
    lean += more;
    lean *= min(0.95 / max(length(lean), 1e-3), 1);
    // Which ways the texture runs there
    Instance* placed = frame->instances + instance;
    uint* index = placed.indices + placed.parts[part].firstIndex + triangle * 3;
    Vertex a = placed.vertices[index[0]], b = placed.vertices[index[1]], c = placed.vertices[index[2]];
    float2 u = b.uv - a.uv, v = c.uv - a.uv;
    float turns = u.x * v.y - u.y * v.x;
    if (turns == 0)
        return;
    // The pictures lean the normal the corners have. Seen from the other side (the turned copy of a triangle that is
    // met from both, or one whose normals go against its corners) the same surface leans the other way round: its
    // normal is turned, but not the ways its texture runs. (The normals go by toWorld itself, not its inverse turned
    // over: as in surfaceOn, only a scale far from even could tell the two apart, and only in the sign there)
    float3 given = unpackDirection(a.normal) + unpackDirection(b.normal) + unpackDirection(c.normal);
    if (dot(mul((float3x3)toWorld, given), s.flat) < 0)
        lean = -lean;
    float3 ab = b.position - a.position, ac = c.position - a.position;
    float3 right = mul((float3x3)toWorld, ab * v.y - ac * u.y) * sign(turns);
    float3 down = mul((float3x3)toWorld, ac * u.x - ab * v.x) * sign(turns);
    right -= dot(right, s.normal) * s.normal;
    down -= dot(down, s.normal) * s.normal;
    float3 bent = s.normal * sqrt(max(1 - dot(lean, lean), 0.01)) + right * (lean.x / max(length(right), 1e-20))
        + down * (lean.y / max(length(down), 1e-20));
    // (what leans away from the eye is not seen: something before it is)
    bent = normalize(bent);
    float seen = dot(bent, -along);
    if (seen < 0.02)
        bent = normalize(bent + (0.02 - seen) * -along);
    s.normal = bent;
}

// The light from behind everything. The six pictures look along +x, +y, +z above and -x, -y, -z below; in each the next
// axis goes right and the one after it up, with a texel to spare all round.
float3 environmentAt(uint slot, float3 along)
{
    float3 size = abs(along);
    uint axis = size.x >= size.y && size.x >= size.z ? 0 : size.y >= size.z ? 1 : 2;
    Texture2D t = textures[NonUniformResourceIndex(slot)];
    uint width, height;
    t.GetDimensions(width, height);
    float inner = 1 - 6.0 / width;
    float2 at = float2(along[(axis + 1) % 3], -along[(axis + 2) % 3]) / size[axis] * inner * 0.5 + 0.5;
    return t.SampleLevel(smooth, (at + float2(axis, along[axis] < 0 ? 1 : 0)) / float2(3, 2), 0).rgb;
}

float3 skyAt(float3 along)
{
    if (frame.sky < 0)
        return 0;
    return environmentAt(uint(frame.sky), along);
}
