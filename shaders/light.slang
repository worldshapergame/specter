// What falls on what each pixel shows straight from the sun and from lamps.
import scene;
import spectral;
import random;
import surface;
import rays;
import cells;
import relief;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->size))
        return;
    uint number = pixel.y * frame->size.x + pixel.x;
    Seen seen = frame->seen[number];
    if (all(seen.color == 0) && all(seen.clear == 0))
        return;
    Lit lit = litAt(seen);
    if ((seen.layer & SEEN_DENTED) != 0)
        lit.dent = Dent.unpack(frame->dents[number]);
    uint cell = (seen.layer >> 8) - 1;
    Random random = Random(pixel, frame->number, 4);
    Bands even = unpackBands(seen.color) * (1 / PI);
    Bands clear = unpackBands(seen.clear);
    Skin skin = Skin.of(lit.normal, unpackDirection(seen.view), Gloss.unpack(seen.gloss), even.brightness() * PI,
        clear.brightness());
    float mirrored;
    Bands falls = sunOn(lit, skin, random, mirrored, true);
    Bands shows = falls * (even + clear * mirrored);
    bool moves;
    falls = lampsFrom(lit, skin, cell, true, true, 0, random, moves, mirrored);
    shows = shows + falls * (even + clear * mirrored);
    // (and what water and clear solids bent of lamps' light, or mirrors turned: as matt)
    bool known;
    shows = shows + lampsBent(lit, true, known) * even;
    shows = shows + localVolume(pixel, seen);
    lighten(pixel, exposed(shows));
}

// Henyey-Greenstein phase function, normalized over the sphere.
float hgPhase(float c, float g)
{
    float g2 = g * g;
    float denom = max(1 + g2 - 2 * g * c, 1e-4);
    return (1 - g2) / (4 * PI * denom * sqrt(denom));
}

// Keep the shared Frame layout stable. Extending it for film changed the compiled primary
// shader and lost all surface hits on the RTX 5060 Ti in GMod. Only this pass reads the tail.
struct FilmFrame
{
    Frame base;
    // Film only local participating medium in a box (shaders/light.slang's localVolume): centre xyz and extinction
    // (1/m); half extents xyz and height falloff (0: even); scattering albedo xyz and Henyey-Greenstein anisotropy;
    // march steps and nothing. Steps zero or density zero: clear air.
    float4 volumeCenter;
    float4 volumeHalf;
    float4 volumeAlbedo;
    float4 volumeSteps;
};

// Single scattering inside the local medium of a box, along the camera ray from the eye to what the pixel shows:
// each march step picks one light (the sun or a lamp) by its strength there and follows one shadow ray. This is the
// light the haze adds to the pixel; deterministic per pixel and frame through `Random`.
Bands localVolume(uint2 pixel, Seen seen)
{
    Frame* base = frame;
    FilmFrame* film = (FilmFrame*)base;
    float density = film->volumeCenter.w;
    int steps = int(film->volumeSteps.x);
    if (density <= 0 || steps < 1)
        return Bands(0);
    float3 eye = frame->eye.position;
    float3 delta = seen.place - eye;
    float distance = sqrt(dot(delta, delta));
    if (distance < 1e-4)
        return Bands(0);
    float3 dir = delta / distance;
    float3 lo = film->volumeCenter.xyz - film->volumeHalf.xyz;
    float3 hi = film->volumeCenter.xyz + film->volumeHalf.xyz;
    float3 safe = float3(dir.x >= 0 ? max(dir.x, 1e-7) : min(dir.x, -1e-7),
        dir.y >= 0 ? max(dir.y, 1e-7) : min(dir.y, -1e-7),
        dir.z >= 0 ? max(dir.z, 1e-7) : min(dir.z, -1e-7));
    float3 t0 = (lo - eye) / safe;
    float3 t1 = (hi - eye) / safe;
    float3 tnear = min(t0, t1);
    float3 tfar = max(t0, t1);
    float a = max(max(tnear.x, max(tnear.y, tnear.z)), 0.0);
    float b = min(min(tfar.x, min(tfar.y, tfar.z)), distance);
    if (b <= a)
        return Bands(0);
    float dt = (b - a) / steps;
    float falloff = film->volumeHalf.w;
    float z0 = lo.z;
    float g = film->volumeAlbedo.w;
    Random random = Random(pixel, frame->number, 77);
    Bands total = Bands(0);
    float optical = 0;
    for (int i = 0; i < steps; i++)
    {
        float t = a + (i + random.next()) * dt;
        float3 x = eye + dir * t;
        float height = falloff > 0 ? exp(-falloff * max(x.z - z0, 0.0)) : 1.0;
        float sigma = density * height;
        float trans = exp(-optical);
        optical += sigma * dt;
        // Pick one light by how much it could bring here.
        float sumW = 0;
        int pick = -2; // -1: the sun, >= 0: a lamp
        float pickW = 0;
        if (frame->sun.most() > 0)
        {
            float w = frame->sun.brightness();
            sumW = w;
            if (random.next() * sumW < w) { pick = -1; pickW = w; }
        }
        for (uint l = 0; l < frame->lampCount; l++)
        {
            Lamp lamp = frame->lamps[l];
            if (lamp.far != 0)
                continue;
            float3 wv = lamp.place - x;
            float d2 = dot(wv, wv);
            float cone = 1;
            if (lamp.power > 0)
            {
                float within = dot(-wv / max(sqrt(d2), 1e-4), lamp.along);
                cone = within > lamp.outer
                    ? within * pow(saturate((within - lamp.outer) / max(lamp.inner - lamp.outer, 1e-4)), lamp.power) : 0;
            }
            if (cone <= 0)
                continue;
            // Cone lamps (the window shaft) scatter much more strongly than they light surfaces, so the beam
            // reads without the whole room turning to haze.
            float beamGain = lamp.power > 0 ? 55.0 : 1.0;
            float w = beamGain * lamp.strength.brightness() * cone / max(d2, lamp.radius * lamp.radius);
            if (w <= 0)
                continue;
            sumW += w;
            if (random.next() * sumW < w) { pick = int(l); pickW = w; }
        }
        if (pickW <= 0)
            continue;
        Bands incoming = Bands(0);
        if (pick < 0)
        {
            float3 toSun = normalize(frame->sunTowards);
            Wet wet;
            float vis = sunlightPassage(x, toSun, LAYER_WORLD, wet);
            if (vis > 0)
                incoming = frame->sun * (vis * hgPhase(dot(toSun, dir), g));
        }
        else
        {
            Lamp lamp = frame->lamps[uint(pick)];
            float3 wv = lamp.place - x;
            float d = max(sqrt(dot(wv, wv)), 1e-4);
            float3 toLamp = wv / d;
            float cone = 1;
            if (lamp.power > 0)
            {
                float within = dot(-toLamp, lamp.along);
                cone = within > lamp.outer
                    ? within * pow(saturate((within - lamp.outer) / max(lamp.inner - lamp.outer, 1e-4)), lamp.power) : 0;
            }
            float until = max(d - max(lamp.radius, 0.05), 0.0);
            float vis = cone > 0 ? (until > 0 ? passage(x, toLamp, until, LAYER_WORLD) : 1.0) : 0.0;
            float lampGain = lamp.power > 0 ? 55.0 : 1.0;
            if (vis > 0)
                incoming = lamp.strength * (lampGain * vis * cone / max(d * d, lamp.radius * lamp.radius) * hgPhase(dot(toLamp, dir), g));
        }
        if (incoming.most() > 0)
            total = total + incoming * (trans * sigma * dt * (sumW / pickW));
    }
    return lightBands(total.color() * film->volumeAlbedo.xyz);
}
