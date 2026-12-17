// How much the eye sees of what dazzles it. That is light strewn in the eye itself, so it lies over all there is to see,
// and is as strong as the part of its source that is not hidden. A game draws it on a card around the source: somewhere in
// the world, or, for a sun, a little way ahead of the eye wherever that goes.
import scene;
import spectral;
import random;
import rays;

static const uint TRIES = 32;
// How wide such a source is, and how far before its middle whatever holds it may begin, in meters
static const float SOURCE = 0.05;
// The least a sun is wide, over its distance
static const float SUN = 0.0045;
// How near to the sun's middle a card's is that shows the sun: the cosine
static const float BY_THE_SUN = 0.966;

// What is known of a card, kept in its corners from frame to frame.
static const uint STANDS = 1;  // it stays where it is while the eye moves
static const uint FOLLOWS = 2; // it goes where the eye goes: its source is further away than anything

// The middle of a card, for both of its halves: that of the longest side.
float3 middleOf(Vertex* vertices, uint3 v)
{
    float3 a = vertices[v.x].position, b = vertices[v.y].position, c = vertices[v.z].position;
    float ab = dot(a - b, a - b), bc = dot(b - c, b - c), ca = dot(c - a, c - a);
    return ab >= bc && ab >= ca ? (a + b) / 2 : bc >= ca ? (b + c) / 2 : (c + a) / 2;
}

uint knownOf(Glare* glare, uint3 v, float3 middle)
{
    if (glare.shift == NOT_SEEN)
        return 0;
    uint3 old = uint3(int3(v) + glare.shift);
    float3 went = frame->eye.position - frame->before.position;
    float3 moved = middle - middleOf(glare.verticesBefore, old);
    float far = length(went);
    // (from less than that nothing can be told)
    if (far > 0.005 * frame->unitsPerMeter)
    {
        if (length(moved) < 0.25 * far)
            return STANDS;
        if (length(moved - went) < 0.25 * far)
            return FOLLOWS;
    }
    return glare.verticesBefore[old.x].normal;
}

[shader("compute")]
[numthreads(8, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint triangle = id.x;
    if (triangle >= frame->glareCount)
        return;
    Glare* glare = frame->glares;
    while (triangle - glare.first >= glare.triangles)
        glare = glare + 1;
    uint* index = glare.indices + (triangle - glare.first) * ((glare.how & GLARE_TWICE) != 0 ? 2 : 1) * 3;
    uint3 v = uint3(index[0], index[1], index[2]);
    float3 middle = middleOf(glare.vertices, v);
    uint known = knownOf(glare, v, middle);

    float3 eye = frame->eye.position;
    float3 way = middle - eye;
    float away = max(length(way), 1e-3);
    bool sun = frame->sun.most() > 0;
    bool endless = known != STANDS
        && (sun ? dot(way / away, frame->sunTowards) > BY_THE_SUN : known == FOLLOWS);
    bool beyond = endless || (glare.how & GLARE_FAR) != 0;
    float wide = endless ? away * max(frame->sunRadius, SUN) : SOURCE * frame->unitsPerMeter;
    uint near = LAYER_WORLD | ((glare.how & GLARE_HELD) != 0 ? 0 : LAYER_HELD);
    float3x3 axes = around(way / away);
    float seen = 0;
    for (uint i = 0; i < TRIES; i++)
    {
        // Evenly over its disc
        float angle = 2.399963 * i, out = wide * sqrt((i + 0.5) / TRIES);
        float3 to = way + (axes[0] * cos(angle) + axes[1] * sin(angle)) * out;
        float distance = length(to);
        float3 along = to / distance;
        float through = beyond ? passageOfSky(eye, along, near) : 1;
        if (through > 0)
        {
            float until = endless ? 1e7 : max(distance - SOURCE * frame->unitsPerMeter, 0);
            through *= passage(eye, along, until, beyond ? LAYER_FAR : near);
        }
        seen += through;
    }
    for (uint i = 0; i < 3; i++)
    {
        glare.vertices[v[i]].second = seen / TRIES;
        glare.vertices[v[i]].normal = known;
    }
}
