// Light that is gathered into a picture over a while: each pixel is what was in it at each moment of that, added up. What
// moves leaves a trail along the way it went, as bright as it was for as long as it was there, and what it passed in
// front of shows through the rest of the time (after McGuire, Hennessy, Bukowski and Osman 2012, and Guertin, McGuire and
// Nowrouzezahrai 2014, but along each point's own way and not a straight one).
import scene;
import blur_paths;

// Moments looked at in a pixel, by how far things went around it: about one for every two pixels of way.
static const uint FEWEST = 4;
static const uint MOST = 24;
// How near a point has to come to a pixel to be in it then: as far as a pixel reaches, and what lies between the
// pixels its way is known at.
static const float NEAR = 1.0;

// What was in this pixel `share` of the time ago, if anything it can be told by: what each of these brings here then.
struct Then
{
    float nearest; // 1 over how far it is, the nearer the more
    uint2 shows;
    bool found;
    [mutating]
    void look(float2 here, float2 at, float share)
    {
        int2 size = int2(frame->shown);
        // Where what is there then went, twice: so it comes to what goes along a bend
        for (uint again = 0; again < 2; again++)
        {
            int2 p = clamp(int2(round(at)), 0, size - 1);
            at = here - backOn(pathOf(uint2(p)), share);
        }
        int2 p = int2(round(at));
        if (any(p < 0) || any(p >= size))
            return;
        float2 went = backOn(pathOf(uint2(p)), share);
        float depth = depthGuide[tracedAt(uint2(p))];
        // An inverse path that jumped across a silhouette can land on an
        // unrelated object. Accept it only if it projects back onto this pixel.
        if (length(float2(p) + went - here) <= NEAR && depth > nearest)
        {
            nearest = depth;
            shows = uint2(p);
            found = true;
        }
    }
};

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->shown))
        return;
    float4 around = longestAround(pixel);
    float far = wayOf(around);
    if (far < BLUR_LEAST)
        return;
    float4 own = pathOf(pixel);
    uint count = clamp(uint(ceil(far / 2)), FEWEST, MOST);
    // (the moments a little apart from pixel to pixel, so no steps show: Jimenez 2014's interleaved gradient noise)
    float shift = frac(52.9829189 * frac(dot(float2(pixel), float2(0.06711056, 0.00583715))));
    float2 here = float2(pixel);
    float3 sum = 0;
    float accepted = 0;
    for (uint i = 0; i < count; i++)
    {
        float share = (i + shift) / count;
        Then then = { -1, pixel, false };
        // What is here now, where it was then; and what went furthest around here
        then.look(here, here - backOn(own, share), share);
        then.look(here, here - backOn(around, share), share);
        if (then.found)
        {
            sum += pictureAt(then.shows);
            accepted += 1;
        }
    }
    // A hole has no reliable background sample. Use the actual centre
    // colour in proportion to missing coverage, never a distant failed tap.
    sum += (float(count) - accepted) * pictureAt(pixel);
    frame->blurred[pixel.y * frame->shown.x + pixel.x] = float4(sum / count, 1);
}
