// The slow way, with nothing kept, shared or guessed: what every faster one has to come out at. One path for each pixel,
// as long as chance lets it be, added to those of all pictures before.
import scene;
import spectral;
import random;
import surface;
import rays;

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->size))
        return;
    Random random = Random(pixel, frame->summed, 2);
    Eye eye = frame->eye;
    float2 at = (pixel + random.both()) / float2(frame->size) * 2 - 1;
    Way way = {};
    way.from = eye.position;
    way.along = normalize(eye.forward + at.x * eye.right - at.y * eye.up);
    way.spread = frame->spread;
    way.layers = LAYER_HELD;
    way.own = 0;
    way.glows = true;
    way.carried = Bands(1);
    way.found = Bands(0);
    Lit lit;
    Bands color;
    Gloss gloss;
    // (what shows in a mirror that the eye does not look at, or into, is light that mirrors throw: still to come)
    bool sharp = true;
    while (sharp ? way.next(AllGlints(), random, lit, color, gloss) : way.next(NoGlints(), random, lit, color, gloss))
    {
        sharp = false;
        // What is given back evenly, of what is not mirrored, and that as by many tiny mirrors
        float part = givenBack(gloss, max(dot(lit.normal, -way.along), 0.002));
        color = color * (1 - part);
        Skin skin = Skin.of(lit.normal, -way.along, gloss, color.brightness(), 1);
        float mirrored;
        Bands falls = sunOn(lit, skin, random, mirrored);
        way.found = way.found + way.carried * falls * (color * (1 / PI) + Bands(mirrored));
        falls = lampsOn(lit, skin, true, random, mirrored);
        way.found = way.found + way.carried * falls * (color * (1 / PI) + Bands(mirrored));
        float glance = part / max(part + skin.even, 1e-6);
        float3 along;
        float unused;
        if (random.next() < glance)
            along = skin.glance(random.both(), unused);
        else
            along = leaving(lit.normal, random.both());
        float upright = dot(along, lit.normal);
        if (upright <= 0 || dot(along, lit.flat) <= 0)
            break;
        float likely = (1 - glance) * upright / PI + (glance > 0 ? glance * skin.chance(along) : 0);
        way.carried = way.carried * (color * (1 / PI) + Bands(skin.mirrors(along, 0))) * (upright / max(likely, 1e-9));
        // The less is left to carry, the sooner a path ends, and what goes on counts for more. (Between walls that take
        // nothing away, it ends all the same.)
        float left = min(way.carried.most(), 0.98);
        if (random.next() >= left)
            break;
        way.carried = way.carried * (1 / left);
        way.from = lit.start();
        way.along = along;
        way.spread = 0.2;
        way.layers = lit.far ? LAYER_FAR : LAYER_WORLD | LAYER_OPENING;
        way.own = LAYER_OWN;
        way.glows = false;
    }
    float4* sum = frame->sum + pixel.y * frame->size.x + pixel.x;
    float4 all = float4(way.found.color(), 1);
    if (frame->summed > 1)
        all += *sum;
    *sum = all;
    light[pixel] = float4(clamp(wide(all.rgb) / all.a * frame->held, 0, 60000), 1);
}
