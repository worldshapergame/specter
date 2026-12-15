// Takes captured vertices back from the picture to the world.
import scene;
import moving;

[shader("compute")]
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= moved->vertices)
        return;
    Captured from = moved->captured[id.x];
    float3 out = placeOf(id.x) - moved->eye;
    // What has no outside goes towards the eye; the rest is moved with its triangles
    if (moved->nearer > 0 && (moved->flags & MOVED_TWO_SIDED) != 0)
        out *= max(1 - moved->nearer / max(length(out), 1e-3), 0.5);
    Vertex to;
    to.position = moved->eye + out;
    to.normal = 0;
    to.uv = from.uv;
    to.second = (moved->flags & MOVED_SECOND) != 0
        ? (from.alpha >> (moved->flags >> MOVED_SECOND_AT & 31) & 0xff) / 255.0 : 0;
    uint3 c = from.color >> uint3(16, 8, 0) & 0xff;
    if ((moved->flags & MOVED_LINEAR) != 0)
        c = uint3(toCurve(c.x), toCurve(c.y), toCurve(c.z));
    to.paint = (moved->flags & MOVED_PAINTED) != 0 ? c.x | c.y << 8 | c.z << 16 : 0xffffff;
    to.paint |= (moved->flags & MOVED_PAINTED_ALPHA) != 0 ? from.alpha & 0xff000000 : 0xff000000;
    moved->to[moved->firstVertex + id.x] = to;
}
