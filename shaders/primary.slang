// What the eye meets first: what shines there, the surface that light falls on, and what Ray Reconstruction wants to know.
import scene;
import spectral;
import random;
import surface;
import rays;
import relief;
import grain;
import optics;

// What a pixel shows most of. What is seen in a mirror is where it seems to be, behind the mirror.
struct Guide
{
    float weight; // how much of the pixel it is
    bool any;     // false: it is the sky
    float3 color;
    float3 mirrors; // how much of evenly bright surroundings it gives back as from a mirror, and how rough that one is
    float rough;
    uint normal;
    float away;    // how far from the eye it seems to be
    float3 step;   // and how far it seems to have gone since the last frame
    // Where it seemed to be half the time light is gathered for ago, and all of it, from where it seems to be now
    float3 halfway;
    float3 all;
    bool held;     // the viewer holds it
};

// From the world to where what is seen in mirrors seems to be: any number of them only turn it, and leave it the right way
// round or the wrong one.
struct Turn
{
    float4 by = float4(0, 0, 0, 1); // a quaternion
    float way = 1;

    float3 of(float3 v)
    {
        return way * (v + 2 * cross(by.xyz, cross(by.xyz, v) + by.w * v));
    }

    // One more mirror, that lies like this. (It is half a turn around that, and all the other way round)
    [mutating]
    void mirror(float3 flat)
    {
        by = float4(by.w * flat + cross(by.xyz, flat), -dot(by.xyz, flat));
        way = -way;
    }

    // One more face that light went through, from going `was` to going `now`: what is seen that way seems to be on the
    // way it came, as far off as the whole way is long. (Turned by the smallest angle that does it)
    [mutating]
    void bend(float3 was, float3 now)
    {
        float4 r = float4(cross(now, was), 1 + dot(now, was));
        float size = length(r);
        if (size < 1e-6)
            return;
        r /= size;
        by = float4(by.w * r.xyz + r.w * by.xyz + cross(by.xyz, r.xyz), by.w * r.w - dot(by.xyz, r.xyz));
    }
};

// What a ray has gathered, and how much of what lies further on still reaches the eye. All of this stays in the card's
// registers on the way, and the fewer it needs the more rays go at once: so what can be packed or found again is.
struct Sight
{
    uint number; // of the pixel
    float3 from;
    float3 along;
    float spread;
    float grown; // how wide the ray was where it was last turned or bent, as wide as `spread` says it grows from there
    Bands found;
    Bands clear;
    // What comes from flames, and how bright that is on the game's screen
    Bands flamed;
    float onScreen;
    Random random;
    // LAYER_OWN, once it has been turned back
    uint own;
    // The water the ray is in, if `medium` is not 0: its material, 1 more; how far along the ray it is counted yet, and
    // its surface
    uint medium;
    float since;
    Seen water;
    // Which of its wavelengths it carries, as they part where they go out of what bends them unlike each other
    Parting parting;
    // The one surface in the pixel that light is gathered for, picked by how much of the pixel it is, for all there are
    Seen lit;
    Bands share;
    Bands shareClear;
    float weights;
    // And the one that mirrors by itself
    Seen shine;
    Bands shineClear;
    float shineWeights;
    // The most any of them does, and how rough that one is
    float3 shineMost;
    float shineRough;
    // From the world to where what the ray meets now seems to be
    Turn turn;
    float gone; // how far it had come when it was turned back last
    Guide guide;

    [mutating]
    void see(Hit hit, float3 shown, float mirrors, Bands sheen, float rough, float share, bool held)
    {
        float weight = clear.brightness() * share;
        if (weight <= guide.weight)
            return;
        guide.weight = weight;
        guide.any = true;
        guide.color = shown * (1 - mirrors);
        guide.mirrors = sheen.color() * mirrors;
        guide.rough = rough;
        guide.normal = packDirection(turn.of(hit.surface.normal));
        guide.away = gone + hit.distance;
        Places places = hit.places();
        guide.step = turn.of(places.now - places.before);
        guide.held = held;
        guide.halfway = 0;
        guide.all = 0;
        if (frame->blur > 0)
        {
            Course path = hit.course();
            float3 now = path.back(0);
            guide.halfway = turn.of(path.back(frame->blur / 2) - now);
            guide.all = turn.of(path.back(frame->blur) - now);
        }
    }

    // A surface that gives back this much of the light that falls on it evenly, and `mirrors` as from many tiny mirrors,
    // of which metal makes as much of each wavelength as `sheen` says
    [mutating]
    void offer(Seen here, Dent dent, float3 color, float mirrors, Bands sheen, float share)
    {
        if (frame->view != VIEW_COLOR)
        {
            found = found + clear * lightBands(color) * share;
            return;
        }
        Bands part = clear * surfaceBands(color) * (share * (1 - mirrors));
        float weight = part.brightness() + clear.brightness() * share * mirrors;
        weights += weight;
        if (weight > 0 && random.next() * weights < weight)
        {
            // (and over its layer, the water it lies in, for shaders/bounce.slang)
            lit = here;
            lit.layer |= medium << 8;
            if (dent.any())
                frame->dents[number] = dent.pack();
            this.share = part * (1 / weight);
            shareClear = mirrors > 0 ? clear * sheen * (share / weight) : Bands(0);
        }
    }

    // A surface that mirrors by itself, so much of evenly bright surroundings; `once`: so much of it one face gives back,
    // which is all the shining pass knows of (a pane's far face gives back the same way). `surface`: it is water's own,
    // met from above
    [mutating]
    void mirror(Seen here, Dent dent, float mirrors, float once, Bands sheen, float rough, bool surface)
    {
        float weight = clear.brightness() * mirrors;
        shineWeights += weight;
        if (weight > 0 && random.next() * shineWeights < weight)
        {
            shine = here;
            // (over its colour, which a shine's record has no use for, the water it lies in, or that it is water's own
            // surface: for shaders/shine.slang)
            shine.color = uint2(surface ? 0 : medium, surface ? 1 : 0);
            if (dent.any())
                frame->dents[frame->size.x * frame->size.y + number] = dent.pack();
            shineClear = clear * sheen * (mirrors / max(once, 1e-6) / weight);
        }
        if (weight > luminance(shineMost))
        {
            shineMost = sheen.color() * weight;
            shineRough = rough;
        }
        clear = clear * (1 - mirrors);
    }

    // Looks through so much of the water: of what does not get through, what its depths give back comes from its surface,
    // as if it lay there. How much that is depends on the wavelength: pure water takes red far sooner than blue, and
    // gives none of it back. (In a clear solid nothing comes instead)
    [mutating]
    void fade(float length)
    {
        Material* m = frame->materials + (medium - 1);
        Bands through = keptOver(mediumTakes(*m), length);
        Bands gone = Bands(1 - through.low, 1 - through.high);
        float3 within = m.glow;
        if (frame->view != VIEW_COLOR)
            found = found + clear * lightBands(within) * gone;
        else
        {
            Bands part = clear * mediumGivesBack(*m) * gone;
            float weight = part.brightness();
            weights += weight;
            if (weight > 0 && random.next() * weights < weight)
            {
                lit = water;
                this.share = part * (1 / weight);
                shareClear = Bands(0);
            }
        }
        clear = clear * through;
    }

    // A number from 0 up to 1 for this pixel in this frame: from frame to frame it goes round all of them as evenly as
    // can be (by the golden ratio), from where it began by chance for this pixel. So the pixels beside one another pick
    // otherwise, and each picks all in turn: what the cleaning puts together of them is as even as can be.
    float evenly()
    {
        return float((Random.mix(number) + frame->number * 0x9e3779b9u) >> 8) * 0x1p-24;
    }

    // What is nearly hidden is left out by chance, and counts for more when it is not.
    [mutating]
    bool hidden()
    {
        float left = clear.most();
        if (left >= FAINT)
            return false;
        if (random.next() * FAINT >= left)
            return true;
        clear = clear * (FAINT / left);
        return false;
    }

    // Looks along one layer; false once nothing further on can be seen.
    [mutating]
    bool look(uint layer)
    {
        float nearest = 0;
        Plane plane = {};
        Hit hit = {};
        uint faces = 0;
        while (true)
        {
            StopsAtAll passing = {};
            foremost(from, along, nearest, layer | own, spread, passing, plane, hit);
            Material m = {};
            if (hit.any)
                m = frame->materials[hit.surface.material];
            bool open = !hit.any || (m.flags & MATERIAL_OPENING) != 0;
            Surface s = hit.surface;
            bool face = !open && (m.flags & MATERIAL_MEDIUM) != 0;
            bool leaves = false;
            if (face)
                leaves = leavesMedium(m.flags, m.tintByAlpha, hit.triangle, s.flat, along);
            // In water up to here: as the ray was, or as the face it goes out of says, where shaders/hand.slang did not
            // find the eye in it
            bool wet = medium != 0 || leaves;
            if (face && medium == 0)
            {
                // (or going into it: its surface is on the side the ray comes from)
                medium = hit.surface.material + 1;
                float side = leaves ? -1 : 1;
                water.place = reached(from, along, hit.distance);
                water.flat = packDirection(s.flat * side);
                water.normal = packDirection(s.normal * side);
                water.layer = layer & ~LAYER_OPENING | (own != 0 ? SEEN_TURNED : 0) | SEEN_DEPTHS;
                water.view = packDirection(-along);
                water.gloss = 0;
            }
            // Through the water up to here. (Past what is held, the world is looked for from the same place)
            if (wet)
            {
                float upto = !open ? hit.distance : (layer & LAYER_HELD) != 0 ? since : 1e9;
                if (upto > since)
                    fade(upto - since);
                since = upto;
            }
            if (open)
                return hit.any || (layer & LAYER_WORLD) == 0 || (frame->flags & FRAME_CLOSED) == 0;
            nearest = hit.distance * 1.000001 + 1e-4;
            // (into the water it is in: another face of it in the same place)
            if (face && !leaves && wet)
                continue;
            Seen here;
            here.place = reached(from, along, hit.distance);
            here.flat = packDirection(s.flat);
            here.color = 0;
            here.normal = packDirection(s.normal);
            here.layer = layer & ~LAYER_OPENING | (own != 0 ? SEEN_TURNED : 0);
            here.clear = 0;
            here.view = packDirection(-along);
            here.gloss = 0;
            float upright = max(dot(s.normal, -along), 0.002);
            if (face)
            {
                bool parts = SEEN_PARTS && (frame->flags & FRAME_PARTS) != 0 && frame->view == VIEW_COLOR;
                float eta = parts ? parting.index(m) : mediumEta(m);
                // (its waves, as Way.follow has them)
                float3 smooth = s.normal;
                hit.bend(m, along, hit.print(along, grown + hit.distance * spread));
                s.normal = faceNormal(along, hit.surface.normal, smooth, s.flat, leaves ? 1 / eta : eta);
                here.normal = packDirection(s.normal);
                upright = max(dot(s.normal, -along), 0.002);
                float3 at = from + along * hit.distance;
                float3 was = along;
                grown += hit.distance * spread;
                gone += hit.distance;
                if (leaves)
                {
                    // From within, the face gives back more the more aslant it is met, and beyond a cone round its
                    // normal all of it: by chance the ray is the one or the other, as much of the time as each is
                    float on;
                    bool back = random.next() < dielectric(upright, 1 / eta, on);
                    if (!back)
                    {
                        bent(was, s.normal, 1 / eta, along);
                        // (its colours part where they go out unlike each other, the first time as evenly as can be
                        // from pixel to pixel; then the group that goes on may not get out there)
                        if (parts)
                            back = parting.leave(m, was, s.normal, eta, partsWide(spread),
                                parting.bands == ALL_BANDS ? evenly() : -1, random, along, clear) == 2;
                    }
                    if (back)
                    {
                        from = outOf(here.place, s.flat);
                        along = reflect(was, s.normal);
                        turn.mirror(s.normal);
                        own = LAYER_OWN;
                        if (parts)
                            parting.mirror(s.normal);
                    }
                    else
                    {
                        turn.bend(was, along);
                        from = outOf(at, -s.flat);
                        spread *= eta;
                        medium = 0;
                        // (out of it, light opens out of a narrower cone: as Way.follow has it)
                        if (frame->view == VIEW_COLOR)
                            clear = clear * (eta * eta);
                    }
                }
                else
                {
                    if (frame->view == VIEW_COLOR)
                    {
                        Gloss gloss = faceOfMedium(m, s);
                        here.gloss = gloss.pack();
                        float mirrors = givenBack(gloss, upright);
                        see(hit, m.glow, mirrors, Bands(1), gloss.rough, mirrors, (layer & LAYER_HELD) != 0);
                        mirror(here, Dent.none(), mirrors, mirrors, Bands(1), gloss.rough, true);
                        here.gloss = 0;
                    }
                    // What gets in goes on bent towards the normal, and spreads less; and light from there is
                    // squeezed into a narrower cone in it, so less bright out of it, by the square of how many times
                    // slower it is there (as Way.follow has it)
                    bent(was, s.normal, eta, along);
                    if (parts)
                        parting.into(s.normal);
                    if (frame->view == VIEW_COLOR)
                        clear = clear * (1 / (eta * eta));
                    turn.bend(was, along);
                    from = outOf(at, -s.flat);
                    spread /= eta;
                }
                nearest = 0;
                plane = {};
                since = 0;
                // (caught: what it is in takes the rest, as rays.slang's MOST_FACES says)
                if (++faces >= MOST_FACES)
                {
                    if (medium != 0)
                        fade(1e9);
                    return false;
                }
                if (hidden())
                    return false;
                continue;
            }
            Slant wide = hit.print(along, grown + hit.distance * spread);
            Dent dent;
            if (!hit.sink(m, from, along, spread, wide.even(), layer | own, 32, dent))
            {
                nearest = hit.distance * 1.000001 + 1e-4;
                plane = {};
                continue;
            }
            if (dent.any())
            {
                s = hit.surface;
                here.place = reached(from, along, hit.distance) + s.flat * dent.under;
                here.layer |= SEEN_DENTED;
            }
            Shown shown = shownAt(m, s, wide);
            // (one pixel in sixteen is enough to know which textures are seen from near)
            uint2 pixel = uint2(number % frame->size.x, number / frame->size.x);
            if ((frame->flags & FRAME_LOOKING) != 0 && all(pixel % 4 == 0))
                looked(m, wide);
            Gloss gloss = glossAt(m, s, wide);
            // (and what a shown pixel covers there, however sharp the textures are: shaders/grain.slang's GRAIN_SEEN)
            float pixelWide = footprint(s, along, gone + hit.distance, 2 * length(frame->eye.up) / frame->shown.y);
            Finer finer = finerAt(m, s, wide.even(), gloss.rough, pixelWide);
            shown.color *= exp(finer.bright);
            gloss.rough = roughWith(finer, gloss.rough);
            float3 smooth = s.normal;
            hit.bend(m, along, wide, finer.lean);
            s.normal = hit.surface.normal;
            here.normal = packDirection(s.normal);
            upright = max(dot(s.normal, -along), 0.002);
            if (frame->view == VIEW_PLAIN && m.bright > 0)
                shown.glow /= m.bright;
            if (frame->view == VIEW_NORMAL || frame->view == VIEW_MATERIAL)
            {
                shown.color = 0;
                shown.glow = frame->view == VIEW_NORMAL ? s.normal * 0.5 + 0.5
                    : frac(float3(0.61803, 0.75488, 0.56984) * (s.material + 1));
            }
            else if ((m.flags & MATERIAL_MIRROR) != 0)
            {
                // However many mirrors follow each other, chance ends it: the less is left, the sooner. Not while much is,
                // for a pixel that ends here knows nothing of what its neighbours show, and what clears the noise from
                // the picture would take it for a hole
                clear = clear * SILVER;
                float left = clear.most() / DIM;
                if (left < 1)
                {
                    if (random.next() >= left)
                        return false;
                    clear = clear * (1 / left);
                }
                from = outOf(here.place, s.flat);
                along = reflect(along, s.flat);
                turn.mirror(s.flat);
                grown += hit.distance * spread;
                gone += hit.distance;
                nearest = 0;
                plane = {};
                own = LAYER_OWN;
                since = 0;
                continue;
            }
            if ((m.flags & MATERIAL_MULTIPLY) != 0)
            {
                clear = clear * surfaceBands(darkens(m, shown)
                    * plane.darkened(from, along, layer | own, spread, hit));
                if (hidden())
                    return false;
                continue;
            }
            float a = (m.flags & MATERIAL_ALPHA) != 0 ? saturate(shown.alpha) : 1;
            float amount = (m.flags & MATERIAL_PREMULTIPLIED) != 0 ? 1 : a;
            bool pane = (m.flags & MATERIAL_ALPHA) != 0;
            // (clear matter shows nothing of its own: what its colours say is what gets through it)
            Bands goesThrough = Bands(1);
            if ((m.flags & MATERIAL_CLEAR) != 0)
            {
                goesThrough = surfaceBands(saturate(shown.color));
                shown.color = 0;
            }
            if (any(shown.glow > 0))
            {
                float through = amount * letsOut(gloss, pane, upright);
                // (in water as many times brighter as light from air is in there: as Way.follow has it)
                if (medium != 0 && frame->view == VIEW_COLOR)
                {
                    float eta = mediumEta(frame->materials[medium - 1]);
                    through *= eta * eta;
                }
                Bands glow = clear * lightBands(shown.glow) * through;
                if (flames(m) && frame->view == VIEW_COLOR)
                {
                    flamed = flamed + glow;
                    onScreen += max(shown.glow.x, max(shown.glow.y, shown.glow.z)) * through * clear.most() / frame->flame;
                }
                else
                    found = found + glow;
            }
            Bands sheen = Bands(1);
            if (frame->view == VIEW_COLOR)
            {
                shown.color = lifted(m, shown.color, gloss.lifts);
                if (gloss.metal > 0)
                {
                    float bare = gloss.metal;
                    sheen = asMetal(gloss, shown.color, upright);
                    shown.color *= 1 - bare;
                }
            }
            // (what a pane does not give back gets through it, but for what its glass takes)
            Bands kept = Bands(1);
            float once = givenBack(gloss, upright);
            float mirrors = pane ? givenBackByPane(gloss, upright, kept) : once;
            here.gloss = gloss.pack();
            bool add = (m.flags & MATERIAL_ADD) != 0;
            if (!add)
                see(hit, shown.color, mirrors, sheen, gloss.rough, mirrors + (1 - mirrors) * a,
                    (layer & LAYER_HELD) != 0);
            if (mirrors > 0 && gloss.rough < POLISHED && frame->view == VIEW_COLOR)
            {
                mirror(here, dent, mirrors, once, sheen, gloss.rough, false);
                here.gloss = 0;
                mirrors = 0;
            }
            if (any(shown.color > 0) || mirrors > 0)
                offer(here, dent, shown.color, mirrors, sheen, amount);
            if (add)
                continue;
            if (a >= 1)
                return false;
            clear = clear * kept * goesThrough * (1 - a);
            if (hidden())
                return false;
            // Where the game bends what is behind a clear sheet by its bumps, or blurs it as frosted glass, its near face is
            // wavy or rough and its far face is not: the way goes on through it as through a thin wedge there
            float3 was = along;
            float eta = indexOf(gloss.reflects);
            bool clearly = (m.flags & MATERIAL_CLEAR) != 0;
            if (clearly && wedged(was, nearFace(m, s.normal, was, eta, random.both()), smooth, eta, along))
            {
                turn.bend(was, along);
                from = outOf(here.place, dot(s.flat, was) < 0 ? -s.flat : s.flat);
                grown += hit.distance * spread;
                gone += hit.distance;
                nearest = 0;
                plane = {};
                since = 0;
            }
        }
        return false;
    }
};

// What mirrors still give back of the light before chance may end a row of them
static const float DIM = 0.5;
static const float FAINT = 0.05;

float luminance(float3 color)
{
    return dot(color, float3(0.2126, 0.7152, 0.0722));
}

// For shaders/fresh.slang: how far what a pixel shows is, and was.
void remember(uint number, float now, float before)
{
    uint all = frame->size.x * frame->size.y;
    frame->depths[(frame->number & 1) * all + number] = now;
    frame->depths[2 * all + number] = before;
}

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
    sight.number = pixel.y * frame->size.x + pixel.x;
    // (as far off a face of water that the eye is on as rays leave one by, on its side: shaders/hand.slang)
    sight.from = frame->state->eyeFrom;
    sight.along = along;
    sight.parting = Parting.all(along);
    sight.spread = frame->spread;
    sight.clear = Bands(1);
    sight.random = Random(pixel, frame->number, 0);
    sight.turn = Turn();
    // (an eye in water sees through it from the start)
    State* state = frame->state;
    if (state->eyeIn != 0)
    {
        sight.medium = state->eyeIn;
        sight.water.place = state->eyeAt;
        sight.water.flat = state->eyeOut;
        sight.water.normal = state->eyeOut;
        sight.water.layer = LAYER_WORLD | SEEN_DEPTHS;
        sight.water.view = packDirection(-along);
        // (and as an eye sees from within it: by what would be as bright in air, which is less by the square of how
        // many times slower light is in it. Way.follow does the same)
        float eta = mediumEta(frame->materials[state->eyeIn - 1]);
        if (frame->view == VIEW_COLOR)
            sight.clear = Bands(1 / (eta * eta));
    }
    // (one walk for all three layers, in turn: so the kernel holds one copy of it)
    bool through = true;
    [loop]
    for (uint step = 0; step < 3 && through; step++)
        through = sight.look(step == 0 ? LAYER_HELD : step == 1 ? LAYER_WORLD | LAYER_OPENING : LAYER_FAR);
    if (through)
    {
        sight.found = sight.found + sight.clear
            * (frame->view == VIEW_COLOR ? skyBands(sight.along) + sunSeen(sight.along) + starsSeen(sight.along) : lightBands(skyAt(sight.along)));
        if (sight.clear.brightness() > sight.guide.weight)
            sight.guide.any = false;
    }
    if (sight.onScreen > 0)
        sight.found = sight.found + sight.flamed * frame->flaming(sight.onScreen);
    light[pixel] = float4(exposed(sight.found), 1);
    uint number = sight.number;
    sight.lit.color = pack(sight.share * sight.weights, sight.random.next());
    sight.lit.clear = pack(sight.shareClear * sight.weights, sight.random.next());
    frame->seen[number] = sight.lit;
    if (sight.shineWeights > 0)
    {
        sight.shine.clear = pack(sight.shineClear * sight.shineWeights, sight.random.next());
        sight.shine.layer |= number << 8;
        frame->shines[Count.add(frame->counts + 2)] = sight.shine;
    }

    Guide guide = sight.guide;
    if (!guide.any)
    {
        // As far as there is: only the eye's turning moves it
        diffuseGuide[pixel] = 0.5;
        specularGuide[pixel] = 0;
        normalGuide[pixel] = float4(-along, 1);
        remember(number, 0, 0);
        depthGuide[pixel] = 0;
        float2 motion = frame->before.findAlong(along, size) - eye.findAlong(along, size);
        motionGuide[pixel] = motion;
        mirroredGuide[pixel] = motion;
        if (frame->blur > 0)
        {
            Eye* then = &state->blurEyes[0];
            float2 here = eye.findAlong(along, size);
            frame->paths[number] = float4(then[0].findAlong(along, size), then[1].findAlong(along, size)) - here.xyxy;
            if (all(pixel == frame->size / 2))
                state->gazeAway = 0;
        }
        return;
    }
    float3 now = eye.position + along * guide.away;
    float3 before = now - guide.step;
    diffuseGuide[pixel] = wide(guide.color);
    // (what one that is not the one shown most of mirrors, too)
    bool rather = luminance(sight.shineMost) > guide.weight * luminance(guide.mirrors);
    specularGuide[pixel] = max(wide(rather ? sight.shineMost : guide.mirrors), 0);
    normalGuide[pixel] = float4(unpackDirection(guide.normal), rather ? sight.shineRough : guide.rough);
    // 1 a unit away from the eye, 0 at no end
    float depth = 1 / max(dot(now - eye.position, eye.forward), 1);
    depthGuide[pixel] = depth;
    remember(number, depth, 1 / max(dot(before - frame->before.position, frame->before.forward), 1));
    float2 motion = frame->before.find(before, size) - eye.find(now, size);
    motionGuide[pixel] = motion;
    mirroredGuide[pixel] = motion;
    if (frame->blur > 0)
    {
        // (as the eye was then: what the viewer holds goes with the head)
        Eye* then = &state->blurEyes[guide.held ? 2 : 0];
        float2 here = eye.find(now, size);
        frame->paths[number] = float4(then[0].find(now + guide.halfway, size), then[1].find(now + guide.all, size)) - here.xyxy;
        if (all(pixel == frame->size / 2))
        {
            state->gazeAway = guide.away;
            state->gazeStep = guide.step;
        }
    }
}
