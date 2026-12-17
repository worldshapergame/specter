// Where the game's own draws shine: each of their triangles is looked at in some places, the same ones in each frame, so
// that what they bring all in all does not flicker.
import scene;
import spectral;
import random;
import cells;

// The middle of one of 4^steps equal parts of a triangle.
float2 middleOf(uint part, uint steps)
{
    float2 a = float2(0, 0), b = float2(1, 0), c = float2(0, 1);
    for (uint step = 0; step < steps; step++)
    {
        float2 ab = (a + b) / 2, bc = (b + c) / 2, ca = (c + a) / 2;
        switch (part >> (2 * step) & 3)
        {
        case 0: b = ab; c = ca; break;
        case 1: a = ab; c = bc; break;
        case 2: a = ca; b = bc; break;
        default: a = bc; b = ca; c = ab; break;
        }
    }
    return (a + b + c) / 3;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= frame->emberCount)
        return;
    // Whose place in the list this is
    uint from = 0, to = frame->shinerCount;
    while (to - from > 1)
    {
        uint middle = (from + to) / 2;
        if (frame->shiners[middle].first <= id.x)
            from = middle;
        else
            to = middle;
    }
    Shiner shiner = frame->shiners[from];
    uint steps = shiner.how & 15, parts = 1 << (2 * steps);
    uint at = id.x - shiner.first;
    uint triangle = at / parts;
    // (where there are too many, one of them by chance stands for its neighbours: the same one in each frame, as long as
    // the draw is shared out alike. Picked anew each frame, a draw whose glow is masked to a few of its triangles, as a
    // chandelier's candles, would bring now much and now little, and all it lights would flicker)
    float each = 1;
    if (shiner.count < shiner.triangles * parts)
    {
        each = float(shiner.triangles) / shiner.count;
        Random random = Random(uint2(at, shiner.triangles), shiner.count, 8);
        triangle = min(uint((at + random.next()) * each), shiner.triangles - 1);
    }
    float2 corner = middleOf(at % parts, steps);
    uint* index = shiner.indices + triangle * max(shiner.every, 1) * 3;
    Vertex a = shiner.vertices[index[0]], b = shiner.vertices[index[1]], c = shiner.vertices[index[2]];
    Surface s = surfaceOn(a, b, c, corner, float3x4(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0));
    float area = length(cross(b.position - a.position, c.position - a.position)) / 2 * each / parts;
    Material m = frame->materials[shiner.material];
    Shown shown = shownAt(m, s, s.texelSpread * sqrt(area / each));
    float share = 1;
    if ((m.flags & MATERIAL_CUTOUT) != 0)
        share = shown.alpha >= m.cutout ? 1 : 0;
    else if ((m.flags & MATERIAL_ALPHA) != 0 && (m.flags & MATERIAL_PREMULTIPLIED) == 0)
        share = saturate(shown.alpha);

    Ember ember;
    ember.place = a.position * (1 - corner.x - corner.y) + b.position * corner.x + c.position * corner.y;
    // Flames are drawn as cards, but are not flat: they shine to all sides alike
    ember.flat = flames(m) ? 0 : max(packDirection(s.flat), 1);
    Bands light = lightBands(shown.glow) * (share * area);
    ember.light = pack(light, 0.5);
    ember.area = area;
    ember.spare = 0;
    // (what is not there at all is nowhere)
    bool any = light.most() > 0 && all(abs(ember.place) < 1e6);
    int3 around = int3(floor(ember.place / (2 * cellSize(ember.place))));
    uint name = Random.mix(uint(around.x) + Random.mix(uint(around.y) + Random.mix(uint(around.z))));
    uint kind = ((shiner.how & 16) != 0 ? GROUP_HELD : 0) | (flames(m) ? GROUP_FLAMES : 0);
    ((uint*)frame->groups)[id.x] = any ? name % (GROUPS / 4) * 4 + kind : NONE;
    frame->embers[id.x] = ember;
}
