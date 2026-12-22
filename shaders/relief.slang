// What lies under the triangles of a surface. Its textures of heights say how far down it goes in each place: they are
// full where a triangle is as it is drawn, and nothing at the deepest. A ray goes on in there until it meets something,
// and light has to get down to it, past what stands beside it.
import scene;
import random;

// No surface is deeper, in meters.
static const float DEEPEST = 0.04;

// Nor than such a part of how wide its triangles are. Who made them of small ones gave what is larger a shape already; and
// in a texture that has many parts of a thing side by side, the heights of one say nothing of those of the next.
static const float OF_TRIANGLES = 0.05;

// What is less deep than such a part of what a pixel is wide there is flat, and from so much on it is all there.
static const float TOO_FINE = 0.3;
static const float PLAIN_TO_SEE = 1;

// Where in the depth of a surface something is, and what it takes to go on from there.
struct Dent
{
    uint heights; // or NO_MAP: it has none
    float level;  // how coarse a picture of them will do
    float high;   // from 0, at the deepest, to 1, where the triangle is
    float2 at;    // in the texture
    // How far in the texture a way goes along each of the two axes `around` the triangle's side, if it is as long as the
    // surface is deep
    float2 right;
    float2 up;
    float under;  // how far under the triangle it is, and how deep it is at most (these are never packed)
    float deep;

    static Dent none()
    {
        Dent dent;
        dent.heights = NO_MAP;
        dent.level = 0;
        dent.high = 1;
        dent.at = 0;
        dent.right = 0;
        dent.up = 0;
        dent.under = 0;
        dent.deep = 0;
        return dent;
    }

    bool any() { return heights != NO_MAP; }

    Dented pack()
    {
        Dented packed;
        packed.which = heights | uint(round(saturate(high) * 4095)) << 16 | uint(clamp(round(level), 0, 15)) << 28;
        uint2 both = uint2(round(frac(at) * 65535));
        packed.at = both.x | both.y << 16;
        packed.steps = float16_t4(float4(right, up));
        return packed;
    }

    static Dent unpack(Dented packed)
    {
        Dent dent;
        dent.heights = packed.which & 0xffff;
        dent.high = float(packed.which >> 16 & 4095) / 4095;
        dent.level = float(packed.which >> 28);
        dent.at = float2(packed.at & 0xffff, packed.at >> 16) / 65535;
        float4 steps = float4(packed.steps);
        dent.right = steps.xy;
        dent.up = steps.zw;
        dent.under = 0;
        dent.deep = 0;
        return dent;
    }

    float highAt(float2 place, float level)
    {
        return textures[NonUniformResourceIndex(heights)].SampleLevel(smooth, place, level).r;
    }

    // How far in the texture it is to where a way gets out at the top that does not go down.
    float2 outwards(float3 along, float3 flat)
    {
        float3 way = mul(around(flat), along);
        // (what goes nearly along the surface is out before long, in truth over the edge of something)
        return (right * way.x + up * way.y) * ((1 - high) / max(way.z, 0.03));
    }

    // How many places of the texture that is, at the level.
    float places(float2 far)
    {
        uint width, height;
        textures[NonUniformResourceIndex(heights)].GetDimensions(width, height);
        return length(far * float2(width, height)) * exp2(-level);
    }

    // How much of the light gets there that comes from `along` against the surface as a whole: what stands in its way a
    // little lets some of it by, as a lamp is not a point and heights are not known that well. `most` places are looked at.
    float lets(float3 along, float3 flat, uint most = 8)
    {
        if (!any())
            return 1;
        if (dot(along, flat) <= 0)
            return 0;
        float2 far = outwards(along, flat);
        float all = places(far);
        uint steps = uint(clamp(ceil(all), 1, most));
        float coarse = level + max(log2(all / steps), 0);
        float over = 0;
        for (uint i = 0; i < steps; i++)
        {
            float part = (i + 0.7) / steps;
            over = max(over, highAt(at + far * part, coarse) - lerp(high, 1, part));
        }
        return saturate(1 - HARD * over);
    }

    static const float HARD = 16;
};

// What both textures of a material say of its heights, for a ray that comes to one place on it.
struct Depth
{
    uint first;
    uint other;
    float ofFirst; // how much of the whole depth each of the two makes
    float ofOther;
    float deep;    // all of it, as a share of how wide a texture lies there

    static Depth of(Material m, Surface s, float footprint)
    {
        const uint BESIDES = MATERIAL_CUTOUT | MATERIAL_ALPHA | MATERIAL_ADD | MATERIAL_MULTIPLY | MATERIAL_MEDIUM
            | MATERIAL_MIRROR | MATERIAL_OPENING;
        Depth depth = {};
        depth.first = m.maps.heights & 0xffff;
        depth.other = m.maps2.heights & 0xffff;
        if ((depth.first & depth.other) == NO_MAP || (m.flags & BESIDES) != 0)
            return depth;
        float a = depth.first == NO_MAP ? 0 : frame->deeps[depth.first];
        float b = 0;
        if (s.second > 0 && m.base2 >= 0)
        {
            float second = secondAt(m.flags, m.base2, m.mixed, s.uv, s.second, footprint);
            b = depth.other == NO_MAP ? 0 : frame->deeps[depth.other] * second;
            a *= 1 - second;
        }
        depth.deep = a + b;
        depth.ofFirst = a / max(depth.deep, 1e-9);
        depth.ofOther = b / max(depth.deep, 1e-9);
        depth.deep *= comesIn(m);
        return depth;
    }

    float highAt(float2 uv, float level)
    {
        float high = 0;
        if (ofFirst > 0)
            high += ofFirst * textures[NonUniformResourceIndex(first)].SampleLevel(smooth, uv, level).r;
        if (ofOther > 0)
            high += ofOther * textures[NonUniformResourceIndex(other)].SampleLevel(smooth, uv, level).r;
        return high;
    }

    // The one that says the most, for what comes after
    uint which() { return ofOther > ofFirst ? other : first; }

    // Where a way that begins at the top and goes as `far` in the texture until it is at the bottom meets the surface:
    // after which part of it. No more than `most` places are looked at.
    float meets(float2 uv, float2 far, float level, float places, uint most, float firstStep, float lastStep)
    {
        uint steps = uint(clamp(ceil(places * (lastStep - firstStep)) + 1, 2, most));
        float before = firstStep, less = highAt(uv + far * firstStep, level) - (1 - firstStep);
        if (less >= 0)
            return firstStep;
        float part = 1, past = 0;
        for (uint i = 1; i <= steps; i++)
        {
            part = lerp(firstStep, lastStep, float(i) / steps);
            past = highAt(uv + far * part, level) - (1 - part);
            if (past >= 0)
                break;
            before = part;
            less = past;
        }
        if (past < 0) return 1;
        // Between the last place over it and the first one under it, as if it was even there, and once more
        for (uint i = 0; i < 2; i++)
        {
            float at = lerp(before, part, less / min(less - past, -1e-6));
            float here = highAt(uv + far * at, level) - (1 - at);
            if (here >= 0)
            {
                part = at;
                past = here;
            }
            else
            {
                before = at;
                less = here;
            }
        }
        return lerp(before, part, less / min(less - past, -1e-6));
    }
};
