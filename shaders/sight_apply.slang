// What the eye or the camera sees of the picture, written back over it: each pixel keeps its own share of the light it
// spreads, and gets what the optics spread to it from everywhere (both grids, between their texels) and from the sun,
// which is spread as bright as it is, and as much of it as is seen. A camera's lens then draws each colour a little
// larger or smaller (what its glass leaves of colour), lets less light to the edges (vignetting: the light comes at the
// sensor aslant, and its front opening hides part of its iris from there), and its sensor counts what comes as
// electrons, which are never quite as many as came on average.
import scene;
import sight;
import random;

float3 texelOf(float2* grid, uint wide, uint plane, uint2 t)
{
    uint at = t.y * wide + t.x;
    return float3(grid[at], grid[plane + at].x);
}

// Between the middles of the texels of a grid, at so many texels from the first one's middle.
float3 gridAt(float2* grid, uint wide, uint high, uint2 used, float2 at)
{
    float2 c = clamp(at, 0, float2(used) - 1);
    uint2 low = uint2(c);
    uint2 next = min(low + 1, used - 1);
    float2 f = c - float2(low);
    uint plane = wide * high;
    float3 top = lerp(texelOf(grid, wide, plane, low), texelOf(grid, wide, plane, uint2(next.x, low.y)), f.x);
    float3 bottom = lerp(texelOf(grid, wide, plane, uint2(low.x, next.y)), texelOf(grid, wide, plane, next), f.x);
    return max(lerp(top, bottom, f.y), 0);
}

// Where on the picture a way is, from -1 to 1 across and down.
float2 onPicture(float3 way)
{
    Eye eye = frame->eye;
    if (frame->lens != 0) return panorama(eye, way);
    float away = dot(way, eye.forward);
    return float2(dot(way, eye.right) / dot(eye.right, eye.right), -dot(way, eye.up) / dot(eye.up, eye.up))
        / (abs(away) > 1e-6 ? away : 1e-6);
}

// The sun's light that the eye or the lens spreads here, as much as is seen of it.
float3 sunGlare(uint2 pixel)
{
    Optics* o = optics();
    float seen = o->state[0];
    if ((o->flags & OPTICS_SUN) == 0 || seen <= 0)
        return 0;
    float3 way = normalize(wayThrough(float2(pixel)));
    // (also on the sun's own pixels: what the picture holds of it there is clipped far below it, and the core of its own
    // spread is far brighter than anything around it)
    // (from the chord between the two: acos of their dot is too coarse that near the sun's middle)
    float angle = 2 * asin(clamp(length(way - frame->sunTowards) / 2, 0, 1));
    float2 apart = (float2(pixel) + 0.5) / float2(pictureSize()) * 2 - 1 - onPicture(frame->sunTowards);
    apart *= float2(pictureSize());
    float towards = atan2(apart.y, apart.x);
    // Near the sun its disc is not a point: its spread is as sight.rs averaged it over the disc, going over into a
    // point's out where the two are the same
    float4 v = spreadTable(angle);
    float place = angle / max(frame->sunRadius, 1e-6) / SUN_REACH * (SUN_STEPS - 1);
    if (place < SUN_STEPS - 1)
    {
        uint low = uint(place);
        float4 disc = lerp(o->sunDisc[low], o->sunDisc[low + 1], place - low);
        v = lerp(disc, v, smoothstep(0.75 * (SUN_STEPS - 1), SUN_STEPS - 1, place));
    }
    float3 spread = shaped(v, angle, towards, o->cellAngle / o->cell);
    return wide(frame->sun.color()) * frame->held * seen * spread;
}

// Between the texels of the ghosts that the lens draws of the picture.
float3 ghostImageAt(float2 pixel)
{
    Optics* o = optics();
    float2 c = clamp(pixel / (4 * o->cell) - 0.5, 0, float2(o->farUsed) - 1);
    uint2 low = uint2(c);
    uint2 next = min(low + 1, o->farUsed - 1);
    float2 f = c - float2(low);
    float4* at = o->ghostImage;
    float3 top = lerp(at[low.y * GHOST_WIDE + low.x].rgb, at[low.y * GHOST_WIDE + next.x].rgb, f.x);
    float3 bottom = lerp(at[next.y * GHOST_WIDE + low.x].rgb, at[next.y * GHOST_WIDE + next.x].rgb, f.x);
    return lerp(top, bottom, f.y);
}

// The ghosts the lens draws here: of the picture's light (`ghosts`), and of the sun's, sharp, as bright as it is: each
// an image of the iris, as much of the sun's light as it holds spread evenly over it.
float3 ghostsAt(uint2 pixel)
{
    Optics* o = optics();
    float3 c = ghostImageAt(float2(pixel) + 0.5);
    float seen = o->state[0];
    float3 forward = frame->eye.forward;
    if ((o->flags & OPTICS_SUN) == 0 || seen <= 0 || dot(frame->sunTowards, forward) <= 0)
        return c;
    float2 tangent = float2(length(frame->eye.right), length(frame->eye.up));
    float2 here = ((float2(pixel) + 0.5) / float2(pictureSize()) * 2 - 1) * tangent;
    float2 sun = onPicture(frame->sunTowards) * tangent;
    // As much of it comes into the lens as its front opening lets through from there
    float into = overlap(o->iris, o->front, length(sun) * o->frontApart);
    if (into <= 0)
        return c;
    float3 light = wide(frame->sun.color()) * frame->held * seen * into;
    float pixelWide = 2 * tangent.x / pictureSize().x;
    for (uint g = 0; g < o->ghostCount; g++)
    {
        float4 where = o->ghosts[2 * g];
        float r = where.y;
        float apart = length(here - where.x * sun);
        // (its edge as soft as the sun's disc is wide, drawn so much larger or smaller)
        float edge = abs(where.x) * frame->sunRadius + 0.5 * pixelWide;
        float inside = 1 - smoothstep(r - edge, r + edge, apart);
        c += light * o->ghosts[2 * g + 1].rgb * inside / (PI * r * r);
    }
    return c;
}

// Of the picture as it was, each colour where the lens draws it.
float3 drawnBy(uint2 pixel)
{
    Optics* o = optics();
    uint2 size = pictureSize();
    float2 middle = float2(size) / 2;
    float2 from = float2(pixel) + 0.5 - middle;
    float3 c;
    for (uint i = 0; i < 3; i++)
    {
        float2 at = clamp(middle + from / (1 + o->leftColour[i]) - 0.5, 0, float2(size) - 1);
        uint2 low = uint2(at);
        uint2 next = min(low + 1, size - 1);
        float2 f = at - float2(low);
        float top = lerp(o->before[low.y * size.x + low.x][i], o->before[low.y * size.x + next.x][i], f.x);
        float bottom = lerp(o->before[next.y * size.x + low.x][i], o->before[next.y * size.x + next.x][i], f.x);
        c[i] = lerp(top, bottom, f.y);
    }
    return c;
}

// How much of a disc of radius a another of radius b covers, their middles so far apart.
float overlap(float a, float b, float apart)
{
    if (apart >= a + b)
        return 0;
    if (apart <= abs(a - b))
        return min(a, b) * min(a, b) / (a * a);
    float alpha = acos(clamp((apart * apart + a * a - b * b) / (2 * apart * a), -1, 1));
    float beta = acos(clamp((apart * apart + b * b - a * a) / (2 * apart * b), -1, 1));
    float lens = a * a * (alpha - sin(alpha) * cos(alpha)) + b * b * (beta - sin(beta) * cos(beta));
    return lens / (PI * a * a);
}

float vignetting(uint2 pixel)
{
    Optics* o = optics();
    float2 at = (float2(pixel) + 0.5) / float2(pictureSize()) * 2 - 1;
    float tangent = length(at * float2(length(frame->eye.right), length(frame->eye.up)));
    float aslant = tangent * o->awayPupil;
    float square = 1 / (1 + aslant * aslant);
    return square * square * overlap(o->iris, o->front, tangent * o->frontApart);
}

// So many electrons counted where on average `mean` come (Poisson; as sight.rs `counted`).
float counted(float mean, float2 u)
{
    if (mean < 20)
    {
        float p = exp(-mean), sum = p, count = 0;
        while (u.x > sum && count < 100)
        {
            count += 1;
            p *= mean / count;
            sum += p;
        }
        return count;
    }
    return mean + sqrt(mean) * sqrt(-2 * log(1 - u.x)) * cos(2 * PI * u.y);
}

float3 grainOf(float3 c, uint2 pixel)
{
    Optics* o = optics();
    Random random = Random(pixel, frame->number, 0x5e45);
    for (uint i = 0; i < 3; i++)
    {
        float e = counted(max(c[i], 0) * o->electrons[i], random.both());
        float2 u = random.both();
        e += sqrt(o->readNoise[i]) * sqrt(-2 * log(1 - u.x)) * cos(2 * PI * u.y);
        float noisy = max(e, 0) / max(o->electrons[i], 1e-12);
        float limit = asfloat(o->unused.y) * o->white;
        c[i] += clamp(noisy - c[i], -limit, limit);
    }
    return c;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    Optics* o = optics();
    uint2 pixel = id.xy;
    if (any(pixel >= pictureSize()))
        return;
    bool camera = (o->flags & OPTICS_CAMERA) != 0;
    float3 c = camera ? drawnBy(pixel) : pictureAt(pixel) + overAt(pixel);
    if ((o->flags & OPTICS_GLARE) != 0)
    {
        float s = o->cell;
        float2 here = float2(pixel) + 0.5;
        c -= (1 - o->own.rgb) * spreading(pixel);
        c += gridAt(o->near, NEAR_WIDE, NEAR_HIGH, o->nearUsed, here / s - 0.5);
        c += gridAt(o->far, FAR_WIDE, FAR_HIGH, o->farUsed, here / (4 * s) - 0.5);
        c += sunGlare(pixel);
    }
    if (camera)
    {
        if ((o->flags & OPTICS_GHOSTS) != 0)
            c += ghostsAt(pixel);
        if ((o->flags & OPTICS_VIGNETTE) != 0)
            c *= vignetting(pixel);
        if ((o->flags & OPTICS_GRAIN) != 0)
            c = grainOf(c, pixel);
    }
    pictureSet(pixel, heldOf(c));
}
