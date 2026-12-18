// The picture as an eye adapted to the dark sees it: `acuity_rows` smeared down the columns too, and of that as much
// taken at each place as the eye smears it there. Where it is brighter around than what the eye is adapted to, the eye
// sees it finer (its cones see it): as fine as so much light lets it, the share of the smeared picture taken so that
// what is seen is spread as far as it should be (the variance of the mixture).
import scene;
import sight;

// How far an eye adapted to so much light (cd/m²) smears what it sees, as sight.rs `night_blur` has it.
float nightBlur(float luminance)
{
    float acuity = 17.25 * atan(1.4 * log10(max(luminance, 1e-9)) + 0.35) + 25.72;
    return radians(0.3416 / max(acuity, 0.5));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Optics* o = optics();
    uint2 size = pictureSize();
    if (any(id.xy >= size))
        return;
    float sigma = o->acuity;
    int reach = min(int(ceil(3 * sigma)), 32);
    float3 sum = 0;
    float weights = 0;
    for (int i = -reach; i <= reach; i++)
    {
        uint y = uint(clamp(int(id.y) + i, 0, int(size.y) - 1));
        float w = exp(-0.5 * i * i / (sigma * sigma));
        sum += w * o->before[y * size.x + id.x].rgb;
        weights += w;
    }
    float3 smeared = sum / weights;
    float around = max(brightness(smeared) / max(frame->held, 1e-12), o->adapted);
    float pixel = 2 * length(frame->eye.right) / size.x;
    float here = nightBlur(around) / pixel;
    float take = clamp(here * here / (sigma * sigma), 0, 1);
    pictureSet(id.xy, heldOf(lerp(pictureRaw(id.xy), smeared, take)));
}
