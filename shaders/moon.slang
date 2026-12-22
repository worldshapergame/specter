// The sky clock's moon. The light that it casts is included in the world
// integrator. Resolve the visible body in display-linear light, after glare and
// reconstruction, so the sun's PSF and temporal filters never swallow a crescent.
import scene;
import random;
import spectral;

struct MoonFrame
{
    Frame base;
    float4 volume[4];
    float3 towards;
    float radius;
    float3 pole;
    float throughAir;
    uint* maps;
    float daylight;
    float earth;
};

// NASA LRO WAC albedo and LOLA topography, both cylindrical and centred
// on the near side. All four neighbouring samples lie in the same hemisphere.
float rock(uint* data, int2 texel)
{
    uint i = clamp(texel.y, 0, 1023) * 2048 + (texel.x & 2047);
    return float((data[i >> 2] >> ((i & 3) * 8)) & 255) / 255.0;
}

float elevation(uint* data, int2 texel)
{
    uint i = clamp(texel.y, 0, 719) * 1440 + (texel.x + 1440) % 1440;
    return float((data[524288 + (i >> 1)] >> ((i & 1) * 16)) & 65535) * 0.5;
}

// Half-metre samples. Turn height differences into local surface gradients.
float2 slopeAt(uint* data, float2 uv)
{
    float2 tc = uv * float2(1440,720) - 0.5;
    int2 at = int2(floor(tc));
    float a = elevation(data, at), b = elevation(data, at + int2(1,0));
    float c = elevation(data, at + int2(0,1)), d = elevation(data, at + 1);
    float2 f = frac(tc);
    return float2(lerp(b-a, d-c, f.y), lerp(a-c, b-d, f.x)) * (720.0 / (PI * 1737400.0));
}

float lunarSurface(MoonFrame* m, float2 disc, float3 sun)
{
    float mu = sqrt(saturate(1.0 - dot(disc,disc)));
    float3 n = float3(disc, mu);
    float2 uv = float2(0.5 + atan2(n.x, n.z) / (2 * PI), 0.5 - asin(clamp(n.y,-1,1)) / PI);
    float2 tc = uv * float2(2048,1024) - 0.5;
    int2 at = int2(floor(tc));
    float2 f = frac(tc);
    float a = lerp(lerp(rock(m->maps, at), rock(m->maps, at + int2(1,0)), f.x),
                   lerp(rock(m->maps, at + int2(0,1)), rock(m->maps, at + 1), f.x), f.y);
    float albedo = pow((a + 0.055) / 1.055, 2.4);
    float r = max(0.015, length(n.xz));
    float2 slope = slopeAt(m->maps, uv) / float2(r,1);
    float3 east = float3(n.z,0,-n.x) / r;
    float3 ground = normalize(n - east * slope.x - cross(n, east) * slope.y);
    float incidence = dot(ground, sun);
    // Finite solar half-angle at the local horizon. Limit the reach of a
    // tilted facet beyond the terminator by the curvature of the Moon.
    float lit = smoothstep(-0.00465, 0.00465, incidence)
              * smoothstep(-0.042, 0.002, dot(n,sun));
    float incoming = max(0.0, incidence);
    float ls = 2 * incoming / max(0.006, incoming + max(0.0, ground.z));
    float response = lerp(ls, incoming, 0.12) * (0.90 + 0.10 * mu);
    float opposition = 0.70 + 0.30 * pow(saturate(sun.z), 8);
    float earthshine = 0.002 * m->earth * m->earth;
    return albedo * lerp(earthshine, response * opposition, lit);
}

// The Yale catalogue is magnitude ordered. Resolve point sources at the
// output pixel footprint, rather than passing their tiny peaks into RR,
// autoexposure and solar diffraction. Extinction still follows air mass.
float3 catalogue(float3 ray, float height)
{
    float3 way = float3(dot(ray,frame->starsX),dot(ray,frame->starsY),dot(ray,frame->starsZ));
    uint cell = frame->starCells[starCell(way)];
    uint* list = frame->starCells + 6*STAR_CELLS*STAR_CELLS + (cell & 65535);
    float tangent = frame->lens == 0 ? length(frame->eye.right) : frame->lensWidth;
    float sigma = min(0.004, 1.18 * tangent / frame->shown.x);
    float spread = 0.5 / max(1e-10, sigma*sigma);
    float3 stars = 0;
    [loop]
    for (uint i=0; i<(cell >> 16); i++)
    {
        Star star = frame->stars[list[i]];
        float3 delta = way - star.way;
        float dist = dot(delta,delta) * spread;
        if (dist < 9)
        {
            float mass = 1 / (height + 0.50572 * pow(asin(height)*180/PI + 6.07995, -1.6364));
            Bands light = star.light * Bands(exp(-frame->starsDepth.low * mass),exp(-frame->starsDepth.high * mass));
            float energy = light.brightness();
            float3 rgb = max(0,lerp(float3(energy), light.color(),0.55));
            stars += rgb * (exp(-dist) / (energy + 3.8e-7));
        }
    }
    return saturate(stars);
}

float3 lunarSky(uint2 pixel, float3 sky)
{
    Frame* base = frame;
    MoonFrame* m = (MoonFrame*)base;
    float2 step = 2.0 / float2(frame->shown);
    float2 p = (float2(pixel) + 0.5) * step - 1;
    float3 ray = normalize(cameraRay(frame->eye, p));
    uint2 q = min(uint2((float2(pixel) + 0.5) * float2(frame->size) / float2(frame->shown)), frame->size - 1);
    if (frame->depths[(frame->number & 1) * frame->size.x * frame->size.y + q.y * frame->size.x + q.x] != 0)
        return sky;
    float height = saturate(dot(ray, frame->airUp));
    float3 foreground = sky;
    if ((frame->flags & FRAME_NIGHT_STARS) != 0 && height > 0)
    {
        float dark = smoothstep(0.035,0.26,-dot(frame->airSun,frame->airUp));
        // A meter filled entirely by airglow otherwise maps it to middle grey.
        // Keep the horizon, Milky Way and bright atmospheric features.
        float value = max(sky.r,max(sky.g,sky.b));
        float background = 1 - smoothstep(0.09,0.35,value);
        foreground *= 1 - 0.963 * dark * background;
        sky = foreground + (1 - foreground) * catalogue(ray,height) * dark;
    }
    float3 delta = ray - m->towards;
    if ((frame->flags & FRAME_MOON_VISIBLE) == 0 || dot(delta,delta) > 0.0004)
        return sky;
    float3 east = cross(m->towards, m->pole);
    if (dot(east,east) < 1e-8)
        east = cross(m->towards, abs(m->towards.x) < 0.9 ? float3(1,0,0) : float3(0,1,0));
    east = normalize(east);
    float3 north = cross(east, m->towards);
    float3 sun = float3(dot(frame->airSun,east), dot(frame->airSun,north), -dot(frame->airSun,m->towards));
    float3 dx = normalize(cameraRay(frame->eye, p + float2(step.x,0))) - ray;
    float3 dy = normalize(cameraRay(frame->eye, p + float2(0,step.y))) - ray;
    if (length(delta) > m->radius + length(dx) + length(dy))
        return sky;
    // Fixed quadrature in angular space, independent of the subpixel jitter.
    uint side = max(length(dx),length(dy)) > m->radius * 0.12 ? 6 : 2;
    float sum = 0, covered = 0;
    [loop]
    for (uint j=0; j<side*side; ++j)
    {
        float2 offset = (float2(j % side, j / side) + 0.5) / float(side) - 0.5;
        float3 v = delta + offset.x * dx + offset.y * dy;
        float2 uv = float2(dot(v,east),dot(v,north)) / m->radius;
        if (dot(uv,uv) < 1 && dot(v + m->towards, frame->airUp) > 0)
        {
            sum += lunarSurface(m, uv, sun);
            covered++;
        }
    }
    // A separate highlight shoulder keeps the sunlit highlands below white.
    // Daylight adds atmospheric foreground. At night the body occludes stars.
    float area = 1.0 / float(side * side);
    float3 body = min(sum / max(1.0, covered) * sqrt(m->throughAir), 0.92) * float3(1,0.99,0.965);
    float3 surface = foreground + (1 - foreground) * body * lerp(1.0,0.60,m->daylight);
    return lerp(sky, surface, covered * area);
}
