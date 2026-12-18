// The late warp, and the frames Specter makes between the game's own (src/warp.rs).
//
// One shown pixel at a time: where the picture's camera saw what the shown camera sees now. Turning is exact for any
// depth, so the camera is turned to the newest mouse input with no holes but at the screen's edges. What is drawn over
// the scene (the game's panels: where the frame differs from Specter's own picture) stays where it is, and so do
// things that move with the camera (a held weapon: they did not move on screen while the camera turned). Between the
// game's frames, everything else is carried on along its own motion, found by a few fixed-point steps. A frame that a
// maker of frames between (DLSS, FSR) made is turned the same way: its panels are told from the game's own frame.
// The steps start on what was here and stay on it if it stood still, so something nearer that comes here from around
// is looked for too, and shown in front. Where no place is found (something moved off what was behind it, which the
// game's frame never saw), the farthest thing nearby is shown there: what is behind goes on behind what moved.

// A camera: right and up as long as the tangents of half the picture, as shaders/scene.slang's Eye has them.
struct Look
{
    float4 forward;
    float4 right;
    float4 up;
};

struct Warp
{
    Look made;   // the camera of the game's frame
    Look before; // of the frame before it
    Look shown;  // where the shown frame looks
    float4 sizes;  // of the image written, and of the game's frame
    float4 sizes2; // of Specter's picture, and of its traced images (the motion)
    float along;   // how far on, in frames of the game's, things are carried along their motion
    uint flags;
    uint pad0;
    uint pad1;
};

static const uint SWAP = 1;     // the screen's bytes are blue, green, red
static const uint ENCODE = 2;   // the screen's are in sRGB, read here as light
static const uint MOTION = 4;   // the frame before is known: things that move with the camera can be told
static const uint SCENE = 8;    // Specter's picture is there: panels can be told
static const uint MOUSE = 16;   // the shown camera is turned by the mouse: the camera's own turning is not carried on
static const uint MADE = 32;    // the frame was made between the game's: its scene is itself, its panels the game's

[[vk::binding(0)]] Texture2D<float4> frame;
[[vk::binding(1)]] Texture2D<float4> scene;
[[vk::binding(2)]] Texture2D<float2> motion;
[[vk::binding(3)]] RWTexture2D<float4> shownImage;
[[vk::binding(4)]] SamplerState smooth;
[[vk::binding(5)]] StructuredBuffer<Warp> warps;
[[vk::binding(6)]] Texture2D<float4> real; // the game's own frame: `frame` unless that was made between
[[vk::binding(7)]] Texture2D<float> nearness; // of Specter's picture, as its motion: 1 / distance ahead, 0 the sky

// The way through a point of a picture (0 to 1 across, from the upper left).
float3 way(Look look, float2 at)
{
    float2 middle = at * 2 - 1;
    return look.forward.xyz + middle.x * look.right.xyz - middle.y * look.up.xyz;
}

// Where along a way a camera sees, as `way` has it.
float2 seen(Look look, float3 way)
{
    float away = max(dot(way, look.forward.xyz), 1e-4);
    float2 at = float2(dot(way, look.right.xyz) / dot(look.right.xyz, look.right.xyz),
                       -dot(way, look.up.xyz) / dot(look.up.xyz, look.up.xyz)) / away;
    return clamp(at, -16, 16) * 0.5 + 0.5;
}

// How far what is at `at` in the game's frame came since the frame before, by the camera's turning alone (0 to 1).
float2 turning(Warp warp, float2 at)
{
    return seen(warp.before, way(warp.made, at)) - at;
}

// The motion of what is at `at`: where it was in the frame before, less where it is (0 to 1). What the renderer's
// frame before did not see (at edges, where its rays went through another place of their pixels, and behind what
// moved) it marks with a motion from outside the picture, so that nothing of it is remembered; that is no motion to
// carry anything along. Such a place goes as the one around it that is about as near, or else as the camera turned.
float2 moved(Warp warp, float2 at)
{
    float2 traced = warp.sizes2.zw;
    int2 pixel = clamp(int2(at * traced), 0, int2(traced) - 1);
    float2 own = motion.Load(int3(pixel, 0));
    if (all(abs(own) < traced))
        return own / traced;
    float here = nearness.Load(int3(pixel, 0));
    float closest = 1e30;
    float2 like = 0;
    bool found = false;
    for (int y = -2; y <= 2; y++)
    {
        for (int x = -2; x <= 2; x++)
        {
            int2 there = clamp(pixel + int2(x, y), 0, int2(traced) - 1);
            float2 theirs = motion.Load(int3(there, 0));
            if (any(abs(theirs) >= traced))
                continue;
            float thereNear = nearness.Load(int3(there, 0));
            float apart = abs(thereNear - here) / max(max(thereNear, here), 1e-6) + 1e-3 * (x * x + y * y);
            if (apart < closest)
            {
                closest = apart;
                like = theirs;
                found = true;
            }
        }
    }
    return found ? like / traced : turning(warp, at);
}

// How near what is at `at` is: 1 / its distance ahead, nought for the sky.
float near(Warp warp, float2 at)
{
    float2 traced = warp.sizes2.zw;
    return nearness.Load(int3(clamp(int2(at * traced), 0, int2(traced) - 1), 0));
}

// Whether what is at `at` moves with the camera: it stayed on screen while the camera turned.
bool held(Warp warp, float2 at)
{
    if ((warp.flags & MOTION) == 0)
        return false;
    float2 traced = warp.sizes2.zw;
    float turned = length(turning(warp, at) * traced);
    return turned > 2 && length(moved(warp, at) * traced) < 0.25 * turned;
}

// How far what is at `at` goes on in a frame of the game's (0 to 1, against the way it moved), less the camera's
// turning when the mouse says that better.
float2 carried(Warp warp, float2 at)
{
    float2 own = moved(warp, at);
    if ((warp.flags & MOUSE) != 0)
        own -= turning(warp, at);
    return own;
}

// How far, in traced pixels, what is at `from` misses `start` when carried on.
float misses(Warp warp, float2 start, float2 from)
{
    return length((start + warp.along * carried(warp, from) - from) * warp.sizes2.zw);
}

// How far around, in traced pixels, nearer things that come here are looked for.
static const float AROUND[3] = { 3, 10, 24 };

bool differs(float3 a, float3 b)
{
    float3 apart = abs(a - b);
    return max(apart.x, max(apart.y, apart.z)) > 3.5 / 255;
}

float encode(float light)
{
    return light <= 0.0031308 ? light * 12.92 : 1.055 * pow(light, 1 / 2.4) - 0.055;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id: SV_DispatchThreadID)
{
    Warp warp = warps[0];
    float2 size = warp.sizes.xy;
    if (any(float2(id.xy) >= size))
        return;
    float2 at = (float2(id.xy) + 0.5) / size;
    float2 frameSize = warp.sizes.zw;
    int3 framePixel = int3(clamp(int2(at * frameSize), 0, int2(frameSize) - 1), 0);
    float4 here = frame.Load(framePixel);
    float4 color = here;
    bool made = (warp.flags & MADE) != 0;
    bool scene_known = (warp.flags & SCENE) != 0;
    float2 pictureSize = warp.sizes2.xy;
    float3 sceneHere = scene.Load(int3(clamp(int2(at * pictureSize), 0, int2(pictureSize) - 1), 0)).rgb;
    // Panels drawn over the scene, and what the camera holds, stay where they are
    float3 realHere = made ? real.Load(framePixel).rgb : here.rgb;
    bool panel = scene_known && differs(realHere, sceneHere);
    if (!panel && !held(warp, at))
    {
        // Where the frame's camera saw what is seen now
        float2 from = seen(warp.made, way(warp.shown, at));
        // and, carried on along its own motion (less the camera's turning, which the mouse says better), where it was
        if (warp.along > 0 && (warp.flags & MOTION) != 0)
        {
            float2 start = from;
            for (int step = 0; step < 4; step++)
                from = start + warp.along * carried(warp, from);
            float2 traced = warp.sizes2.zw;
            // Something nearer, from around, whose own motion brings it here, is in front of what the steps found
            float nearest = misses(warp, start, from) <= 1 ? near(warp, from) : -1;
            for (int ring = 0; ring < 3; ring++)
            {
                for (int around = 0; around < 8; around++)
                {
                    float angle = around * 0.7853982;
                    float2 there = start + float2(cos(angle), sin(angle)) * AROUND[ring] / traced;
                    if (near(warp, there) <= nearest)
                        continue;
                    float2 come = start + warp.along * carried(warp, there);
                    float comeNear = near(warp, come);
                    if (comeNear > nearest && misses(warp, start, come) <= 1)
                    {
                        nearest = comeNear;
                        from = come;
                    }
                }
            }
            // Found no place: what is seen now was behind something in the game's frame. Of the places around, as far
            // as the steps missed by, the farthest is shown.
            float reach = misses(warp, start, from);
            if (nearest < 0 && scene_known)
            {
                float2 best = from;
                float nearest = near(warp, from);
                for (int around = 0; around < 8; around++)
                {
                    float angle = around * 0.7853982;
                    float2 there = from + float2(cos(angle), sin(angle)) * min(reach, 64) / traced;
                    float thereNear = near(warp, there);
                    if (thereNear < nearest)
                    {
                        nearest = thereNear;
                        best = there;
                    }
                }
                // (at the middle of its own texel: the fill never takes in some of what is near)
                from = (floor(best * traced) + 0.5) / traced;
            }
        }
        // (the scene alone where there is Specter's picture: the panels over it stay out of the turned one). Where what
        // is taken lies under something the game drew over the scene (fire, smoke, sprites: they have no motion of
        // Specter's), the game's own frame is shown as it is, not the scene without it.
        if (scene_known && !made)
        {
            float3 sceneFrom = scene.SampleLevel(smooth, from, 0).rgb;
            color = differs(frame.SampleLevel(smooth, from, 0).rgb, sceneFrom) ? here : float4(sceneFrom, 1);
        }
        else
            color = frame.SampleLevel(smooth, from, 0);
    }
    if ((warp.flags & ENCODE) != 0)
        color.rgb = float3(encode(color.r), encode(color.g), encode(color.b));
    if ((warp.flags & SWAP) != 0)
        color = color.bgra;
    shownImage[id.xy] = color;
}
