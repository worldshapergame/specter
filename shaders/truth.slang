// The slow way, with nothing kept, shared or guessed: what every faster one has to come out at. One path for each pixel,
// as long as chance lets it be, added to those of all pictures before.
import scene;
import spectral;
import random;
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
    Way way;
    way.from = eye.position;
    way.along = normalize(eye.forward + at.x * eye.right - at.y * eye.up);
    way.spread = frame->spread;
    way.layers = LAYER_HELD;
    way.own = 0;
    way.carried = Bands(1);
    way.found = Bands(0);
    Lit lit;
    Bands color;
    while (way.next(random, lit, color))
    {
        way.carried = way.carried * color;
        way.found = way.found + way.carried * (sunOn(lit, random) + lampsOn(lit, random)) * (1 / PI);
        // The less is left to carry, the sooner a path ends, and what goes on counts for more. (Between walls that take
        // nothing away, it ends all the same.)
        float left = min(way.carried.most(), 0.98);
        if (random.next() >= left)
            break;
        way.carried = way.carried * (1 / left);
        way.from = lit.start();
        way.along = leaving(lit.normal, random.both());
        if (dot(way.along, lit.flat) <= 0)
            break;
        way.spread = 0.2;
        way.layers = lit.far ? LAYER_FAR : LAYER_WORLD | LAYER_OPENING;
        way.own = LAYER_OWN;
    }
    float4* sum = frame->sum + pixel.y * frame->size.x + pixel.x;
    float4 all = float4(way.found.color(), 1);
    if (frame->summed > 1)
        all += *sum;
    *sum = all;
    light[pixel] = float4(all.rgb / all.a, 1);
}
