// Goes through all patches: forgets those nobody asks for any more, and picks which to look at in this frame.
import scene;
import random;
import cells;

// How many frames a patch is kept that nobody asks for
static const uint KEPT = 240;
// About how many are looked at in a frame, besides the new ones
static const float EACH_FRAME = 16384;
// New ones are looked at in every frame until this often
static const float NEW = 8;

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint cell = id.x;
    if (frame->cells.keys[cell] == 0)
        return;
    uint age = frame->number - frame->cells.used[cell];
    if (age > KEPT)
    {
        frame->cells.keys[cell] = 0;
        frame->cells.known[cell].count = 0;
        frame->cells.gists[cell].flags = 0;
        return;
    }
    if (age != 0)
        return;
    InterlockedAdd(frame->state->used[frame->number & 1], 1);
    float share = EACH_FRAME / max(float(frame->state->used[~frame->number & 1]), 1);
    Random random = Random(uint2(cell, 0), frame->number, 5);
    Known* known = frame->cells.known + cell;
    float often = clamp(float(frame->lampsFixed) / LOOKS, NEW, MEMORY); // (one that goes through all lamps goes on)
    if (known.count < often || known.trend > 0.02 || outdoorGone(known.outdoor) > 0
        || any(frame->cells.gists[cell].moving != 0)
        || random.next() < share)
        frame->cells.list[Count.add(frame->counts)] = cell;
}
