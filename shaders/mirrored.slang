// The light on what is seen in mirrors, so clearly that it has to be as right as if it was seen straight: with what depth
// it has, and no edges between patches.
import scene;
import spectral;
import random;
import rays;
import cells;
import relief;

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= frame->counts[3].items)
        return;
    uint pixels = frame->size.x * frame->size.y;
    Seen later = frame->later[pixels + id.x];
    uint number = (later.layer & ~SEEN_DEPTHS) >> 8;
    uint2 pixel = uint2(number % frame->size.x, number / frame->size.x);
    Random random = Random(pixel, frame->number, 8);
    Lit lit = litAt(later.place, later.flat, later.normal, later.layer);
    // (what water it lies in, as shaders/later.slang has it)
    lit.depths = (later.layer & SEEN_DEPTHS) != 0;
    if ((later.layer & LATER_WET) != 0)
        lit.medium = waterOf(lit);
    if ((later.layer & SEEN_DENTED) != 0)
        lit.dent = Dent.unpack(frame->dents[2 * pixels + number]);
    float away = distance(lit.place, frame->seen[number].place);
    Given given = giving(lit, unpackDirection(later.view), Gloss.unpack(later.gloss), unpackBands(later.color),
        unpackBands(later.clear), away, true, false, 0, random);
    float3 reflection = exposed(given.all);
    if ((frame->flags & 512) != 0)
    {
        // A pending sample already contains the direct glint. Combine
        // in full precision and bound the whole result before reconstruction.
        float* pending = frame->depths + 5 * (pixels + number);
        float3 glint = float3(pending[0], pending[1], pending[2]);
        float3 combined = heldOf(glint + reflection);
        pending[0] = combined.x;
        pending[1] = combined.y;
        pending[2] = combined.z;
    }
    else
        lighten(pixel, reflection);
}
