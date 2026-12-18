// A camera's depth of field: the lens draws each point that is not where it is focused as the shape of its opening,
// as wide as the thin lens says (`blurOf`), and as much light over all of it as came. Gathered for each pixel from
// the points around it whose shapes cover it: each brings its light over the shape's area. The opening is the iris,
// round wide open and of rounded blades stopped down, and away from the middle of the picture the lens's front opening
// hides part of it (the "cat's eye"); behind where the lens is focused the shape is drawn the other way round. What is
// further than what a pixel shows is hidden by it, but for as far as that is blurred itself.
import scene;
import sight;
import random;

// Points looked at for each pixel at most: as many as there are pixels within the reach, up to this.
static const uint MOST = 64;

// What is around a place the gather looks at: its light, how far that is blurred (by how bright each part of it is),
// and how far what is there is blurred (by how much of it each part is), each as `blurOf`.
struct Around
{
    float3 light;
    float radius;
    float spread;
};

// The picture at a place (in pixels), averaged over squares 2 to the power of `level` wide around it (`dof_tiles`),
// between their middles.
Around levelAt(uint level, float2 p, uint2 size)
{
    Around around;
    if (level == 0)
    {
        uint2 pixel = uint2(clamp(p, 0, float2(size) - 1));
        around.light = max(pictureRaw(pixel), 0);
        around.radius = blurOf(pixel);
        around.spread = around.radius;
        return around;
    }
    Optics* o = optics();
    uint2 wide = (size + 15) / 16 * (16 >> level);
    uint base = dofLevel(level, size);
    float2 c = clamp(p / float(1 << level) - 0.5, 0, float2(wide) - 1);
    uint2 low = uint2(c);
    uint2 next = min(low + 1, wide - 1);
    float2 f = c - float2(low);
    float4 mixed = 0;
    float spread = 0;
    for (uint k = 0; k < 4; k++)
    {
        uint2 t = uint2((k & 1) != 0 ? next.x : low.x, (k & 2) != 0 ? next.y : low.y);
        float share = ((k & 1) != 0 ? f.x : 1 - f.x) * ((k & 2) != 0 ? f.y : 1 - f.y);
        uint at = base + 2 * (t.y * wide.x + t.x);
        mixed += o->tiles[at] * share;
        spread += o->tiles[at + 1].x * share;
    }
    float bright = brightness(mixed.rgb);
    around.light = mixed.rgb;
    around.radius = bright > 0 ? mixed.a / bright : spread;
    around.spread = spread;
    return around;
}

// So many pixels as a point that far is blurred over is seen blurred from a pixel that is `own` blurred: no more than
// that where it is further (blurred less for being nearer where the lens is focused, if it is behind that), as what is
// here hides it but for as far as that is blurred.
float seenBlur(float radius, float own)
{
    float a = abs(radius);
    if (radius < own)
        a = min(a, abs(own));
    return max(a, 0.5);
}

// Whether a point blurred over `radius` pixels, `d` pixels away, covers a pixel at `at` on the picture (-1 to 1).
bool covers(float2 d, float radius, float2 at)
{
    Optics* o = optics();
    // In shares of the widest opening: the iris is as large as a disc of radius `iris`
    float2 q = d / max(abs(radius), 0.5) * o->iris;
    if (radius < 0)
        q = -q;
    if (o->blades == 0)
    {
        if (dot(q, q) > o->iris * o->iris)
            return false;
    }
    else
    {
        // Each blade's edge an arc as round as the widest opening, its middle so far beyond the lens's middle
        float off = 1 - o->bladesIn;
        for (uint k = 0; k < o->blades; k++)
        {
            float angle = 2 * PI * k / o->blades;
            float2 c = q + off * float2(cos(angle), sin(angle));
            if (dot(c, c) > 1)
                return false;
        }
    }
    float2 tangent = at * float2(length(frame->eye.right), length(frame->eye.up));
    float2 front = q - tangent * o->frontApart;
    return dot(front, front) <= o->front * o->front;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Optics* o = optics();
    uint2 size = pictureSize();
    uint2 pixel = id.xy;
    if (any(pixel >= size))
        return;
    uint at = pixel.y * size.x + pixel.x;
    float3 here = pictureRaw(pixel);
    int2 tile = int2(pixel / 16), tiles = int2((size + 15) / 16);
    float reach = 0;
    for (int y = -2; y <= 2; y++)
        for (int x = -2; x <= 2; x++)
        {
            int2 t = clamp(tile + int2(x, y), 0, tiles - 1);
            reach = max(reach, o->tiles[t.y * tiles.x + t.x].x);
        }
    if (reach < 0.5)
    {
        o->blurred[at] = float4(here, 1);
        return;
    }
    float2 on = (float2(pixel) + 0.5) / float2(size) * 2 - 1;
    float own = blurOf(pixel);
    // The pixel itself, for its own area
    float spread = max(abs(own), 0.5);
    float weight = 1 / (PI * spread * spread);
    float3 sum = here * weight;
    float weights = weight;
    uint count = clamp(uint(ceil(PI * reach * reach)), 1, MOST);
    float each = PI * reach * reach / count;
    // (each point looked at stands for so much around it: it takes the picture averaged over about as much, so that a
    // small bright thing is not missed between them, and comes as large as the lens draws it all the same)
    uint level = uint(clamp(round(log2(each) / 2), 0, 3));
    // (turned another way for each pixel, so that what is looked at does not line up from pixel to pixel)
    float turn = 2 * PI * frac(52.9829189 * frac(dot(float2(pixel), float2(0.06711056, 0.00583715))));
    for (uint i = 0; i < count; i++)
    {
        float r = reach * sqrt((i + 0.5) / count), angle = turn + 2.399963 * i;
        float2 d = r * float2(cos(angle), sin(angle));
        int2 from = int2(floor(float2(pixel) + 0.5 + d));
        if (all(from == int2(pixel)))
            continue;
        Around there = levelAt(level, float2(pixel) + 0.5 + d, size);
        // Its light comes as far as the brightest of it is blurred; what it stands for of all that covers this pixel,
        // as far as most of it is
        float a = seenBlur(there.radius, own);
        if (covers(-d, there.radius < 0 ? -a : a, on))
            sum += there.light * each / (PI * a * a);
        float b = seenBlur(there.spread, own);
        if (covers(-d, there.spread < 0 ? -b : b, on))
            weights += each / (PI * b * b);
    }
    o->blurred[at] = float4(sum / weights, 1);
}
