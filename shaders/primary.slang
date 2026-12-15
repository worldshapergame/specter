// What the eye meets first: what shines there, the surface that light falls on, and what Ray Reconstruction wants to know.
import scene;
import spectral;
import random;
import rays;

// What a pixel shows most of. What is seen in a mirror is where it seems to be, behind the mirror.
struct Guide
{
    float weight; // how much of the pixel it is
    bool any;     // false: it is the sky
    Hit hit;
    float3 color;
    float3x3 turn; // from the world to where it seems to be
    float3 shift;
};

// What a ray has gathered, and how much of what lies further on still reaches the eye.
struct Sight
{
    float3 from;
    float3 along;
    float spread;
    Bands found;
    Bands clear;
    Random random;
    // LAYER_OWN, once it has been turned back
    uint own;
    // The water the ray is in, if half is not 0, how far along the ray it began, and where
    float3 within;
    float half;
    float since;
    Seen water;
    // The one surface in the pixel that light is gathered for, picked by how much of the pixel it is, for all there are
    Seen lit;
    Bands share;
    float weights;
    // From the world to where what the ray meets now seems to be
    float3x3 turn;
    float3 shift;
    Guide guide;

    [mutating]
    void see(Hit hit, float3 shown, float share)
    {
        float weight = clear.brightness() * share;
        if (weight <= guide.weight)
            return;
        guide.weight = weight;
        guide.any = true;
        guide.hit = hit;
        guide.color = shown;
        guide.turn = turn;
        guide.shift = shift;
    }

    // A surface that gives back this much of the light that falls on it
    [mutating]
    void offer(Seen here, float3 color, float share)
    {
        Bands part = clear * surfaceBands(color) * share;
        if (frame->view != VIEW_COLOR)
        {
            found = found + clear * lightBands(color) * share;
            return;
        }
        float weight = part.brightness();
        weights += weight;
        if (weight > 0 && random.next() * weights < weight)
        {
            lit = here;
            this.share = part * (1 / weight);
        }
    }

    // Looks through so much of the water: what does not get through comes from its surface, as if it lay there
    [mutating]
    void fade(float length)
    {
        float gone = 1 - exp2(-length / half);
        offer(water, within, gone);
        clear = clear * (1 - gone);
    }

    // Looks along one layer; false once nothing further on can be seen.
    [mutating]
    bool look(uint layer)
    {
        float nearest = 0;
        while (true)
        {
            Hit hit = trace(from, along, nearest, layer | own, spread);
            Material m = {};
            if (hit.any)
                m = frame->materials[hit.surface.material];
            if (!hit.any || (m.flags & MATERIAL_OPENING) != 0)
            {
                if (half > 0)
                    fade(1e9);
                return hit.any || (layer & LAYER_WORLD) == 0 || (frame->flags & FRAME_CLOSED) == 0;
            }
            Surface s = hit.surface;
            nearest = hit.distance * 1.000001 + 1e-4;
            Seen here;
            here.place = reached(from, along, hit.distance);
            here.flat = packDirection(s.flat);
            here.color = 0;
            here.normal = packDirection(s.normal);
            here.layer = layer & ~LAYER_OPENING;
            if ((m.flags & MATERIAL_MEDIUM) != 0)
            {
                bool leaves = (m.flags & MATERIAL_LEAVING) != 0;
                water = here;
                within = m.glow;
                half = m.half;
                if (leaves)
                {
                    water.flat = packDirection(-s.flat);
                    water.normal = packDirection(-s.normal);
                    fade(hit.distance - since);
                    half = 0;
                }
                since = hit.distance;
                continue;
            }
            if (half > 0)
                fade(hit.distance - since);
            since = hit.distance;
            Shown shown = shownAt(m, s, footprint(s, along, hit.distance, spread));
            if (frame->view == VIEW_NORMAL || frame->view == VIEW_MATERIAL)
            {
                shown.color = 0;
                shown.glow = frame->view == VIEW_NORMAL ? s.normal * 0.5 + 0.5
                    : frac(float3(0.61803, 0.75488, 0.56984) * (s.material + 1));
            }
            else if ((m.flags & MATERIAL_MIRROR) != 0)
            {
                // However many mirrors follow each other, chance ends it: the less is left, the sooner
                clear = clear * SILVER;
                float left = clear.most();
                if (random.next() >= left)
                    return false;
                clear = clear * (1 / left);
                from = outOf(here.place, s.flat);
                along = reflect(along, s.flat);
                // x - 2 n (n . (x - from)), and then as before
                float3 n = mul(turn, s.flat);
                shift += 2 * dot(from, s.flat) * n;
                turn -= 2 * float3x3(n.x * s.flat, n.y * s.flat, n.z * s.flat);
                nearest = 0;
                own = LAYER_OWN;
                since = 0;
                continue;
            }
            if ((m.flags & MATERIAL_MULTIPLY) != 0)
            {
                clear = clear * surfaceBands(min(m.cutout * (shown.color + shown.glow), 1));
                continue;
            }
            float a = (m.flags & MATERIAL_ALPHA) != 0 ? saturate(shown.alpha) : 1;
            float amount = (m.flags & MATERIAL_PREMULTIPLIED) != 0 ? 1 : a;
            if (any(shown.glow > 0))
                found = found + clear * lightBands(shown.glow) * amount;
            if (any(shown.color > 0))
                offer(here, shown.color, amount);
            if ((m.flags & MATERIAL_ADD) != 0)
                continue;
            see(hit, shown.color, a);
            if (a >= 1)
                return false;
            clear = clear * (1 - a);
            // What is nearly hidden is left out by chance, and counts for more when it is not
            float left = clear.most();
            if (left < FAINT)
            {
                if (random.next() * FAINT >= left)
                    return false;
                clear = clear * (FAINT / left);
            }
        }
        return false;
    }
};

static const float FAINT = 0.05;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->size))
        return;
    Eye eye = frame->eye;
    float2 size = float2(frame->size);
    float2 at = (pixel + 0.5 + frame->jitter) / size * 2 - 1;
    float3 along = normalize(eye.forward + at.x * eye.right - at.y * eye.up);

    Sight sight = {};
    sight.from = eye.position;
    sight.along = along;
    sight.spread = frame->spread;
    sight.clear = Bands(1);
    sight.random = Random(pixel, frame->number, 0);
    sight.turn = float3x3(1, 0, 0, 0, 1, 0, 0, 0, 1);
    if (sight.look(LAYER_HELD) && sight.look(LAYER_WORLD | LAYER_OPENING) && sight.look(LAYER_FAR))
    {
        sight.found = sight.found + sight.clear
            * (frame->view == VIEW_COLOR ? skyBands(sight.along) : lightBands(skyAt(sight.along)));
        if (sight.clear.brightness() > sight.guide.weight)
            sight.guide.any = false;
    }
    light[pixel] = float4(sight.found.color(), 1);
    sight.lit.color = pack(sight.share * sight.weights, sight.random.next());
    frame->seen[pixel.y * frame->size.x + pixel.x] = sight.lit;

    Guide guide = sight.guide;
    if (!guide.any)
    {
        // As far as there is: only the eye's turning moves it
        diffuseGuide[pixel] = 0.5;
        specularGuide[pixel] = 0;
        normalGuide[pixel] = float4(-along, 1);
        depthGuide[pixel] = 0;
        motionGuide[pixel] = frame->before.findAlong(along, size) - eye.findAlong(along, size);
        return;
    }
    Places places = guide.hit.places();
    float3 now = mul(guide.turn, places.now) + guide.shift;
    float3 before = mul(guide.turn, places.before) + guide.shift;
    diffuseGuide[pixel] = guide.color;
    specularGuide[pixel] = 0.04;
    normalGuide[pixel] = float4(mul(guide.turn, guide.hit.surface.normal), 1);
    // 1 a unit away from the eye, 0 at no end
    depthGuide[pixel] = 1 / max(dot(now - eye.position, eye.forward), 1);
    motionGuide[pixel] = frame->before.find(before, size) - eye.find(now, size);
}
