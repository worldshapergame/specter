// The camera builds a layered visibility buffer. Keep triangle references so
// the ordinary material, motion, dispersion and path code serves both modes.
import scene;
import rays;
import surface;

// The primary pass only starts writing the shine list after caustics
// finish. Reuse its first word per pixel for the compact seed list.
// One atomic reservation per participating wave, at most one slot per
// pixel. The work header (including squares) is reset in Caustics::begin.
void queueSeed(uint pixel)
{
    uint first = 0;
    uint count = WaveActiveCountBits(true);
    if (WaveIsFirstLane())
        InterlockedAdd(frame->caustics.work->squares, count, first);
    uint index = WaveReadLaneFirst(first) + WavePrefixCountBits(true);
    ((uint*)frame->shines)[index] = pixel;
}

[shader("compute")]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    if (any(pixel >= frame->size))
        return;
    uint number = pixel.y * frame->size.x + pixel.x;
    float2 at = (pixel + 0.5 + frame->jitter) / float2(frame->size) * 2 - 1;
    float3 along = normalize(cameraRay(frame->eye, at));
    float3 from = frame->state->eyeFrom;
    float start = 0;
    [loop]
    for (uint layer = 0; layer < VISIBLE_LAYERS; ++layer)
    {
        uint* record = visibleAt(number, layer);
        Hit hit = trace(from, along, start, LAYER_WORLD | LAYER_OPENING, frame->spread);
        if (!hit.any || (frame->materials[hit.surface.material].flags & MATERIAL_OPENING) != 0)
        {
            record[0] = 0;
            break;
        }
        Material m = frame->materials[hit.surface.material];
        bool more = (m.flags & (MATERIAL_MEDIUM | MATERIAL_ALPHA | MATERIAL_CLEAR | MATERIAL_ADD | MATERIAL_MULTIPLY)) != 0;
        uint packed = packDirection(hit.surface.flat);
        float3 relative = from - frame->eye.position + along * hit.distance;
        record[0] = asuint(more ? -hit.distance : hit.distance);
        record[1] = packed;
        record[2] = asuint(dot(relative, unpackDirection(packed)));
        record[3] = hit.instance;
        record[4] = hit.part;
        record[5] = hit.triangle;
        if (layer == 0 && (frame->flags & (FRAME_SCREEN_PATHS | FRAME_CAUSTICS)) ==
            (FRAME_SCREEN_PATHS | FRAME_CAUSTICS) &&
            ((m.flags & (MATERIAL_MEDIUM | MATERIAL_MIRROR)) != 0 ||
            ((m.gloss & 0xff) <= uint(255 * POLISHED) && (m.gloss & 0xffff00) != 0)))
            queueSeed(number);
        if (layer == 0)
        {
            float* corner = cameraCorner(number);
            corner[0] = hit.corner.x;
            corner[1] = hit.corner.y;
        }
        if (!more)
            break;
        start = hit.distance * 1.000001 + 1e-4;
    }
}
