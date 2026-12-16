// Packs 4 by 4 places of a picture as the card reads them.

// Sixteen numbers from `least` to `most` as two of those and three bits each.
public uint2 eighths(float values[16], int least, int most)
{
    // (two ends and six steps between, the first end being the higher one)
    uint2 all = uint2(uint(most) & 0xff | (uint(least) & 0xff) << 8, 0);
    if (most == least)
        return all;
    for (uint i = 0; i < 16; i++)
    {
        uint down = uint(clamp(round((most - values[i]) / (most - least) * 7), 0, 7));
        uint pick = down == 0 ? 0 : down == 7 ? 1 : down + 1;
        uint at = 16 + i * 3;
        if (at < 32)
            all.x |= pick << at;
        if (at >= 32)
            all.y |= pick << (at - 32);
        else if (at > 29)
            all.y |= pick >> (32 - at);
    }
    return all;
}

public uint2 block(float values[16], float by, int lowest)
{
    float least = 1, most = -1;
    for (uint i = 0; i < 16; i++)
    {
        least = min(least, values[i]);
        most = max(most, values[i]);
        values[i] *= by;
    }
    return eighths(values, max(int(round(least * by)), lowest), min(int(round(most * by)), int(by)));
}

// Three numbers for each of sixteen places, as two colours and two bits each.
public uint2 colors(float3 values[16])
{
    float3 least = 1, most = 0, middle = 0;
    for (uint i = 0; i < 16; i++)
    {
        least = min(least, values[i]);
        most = max(most, values[i]);
        middle += values[i] / 16;
    }
    // (what gets less where the one that changes most gets more goes the other way)
    float3 range = most - least;
    uint leads = range.x >= range.y && range.x >= range.z ? 0 : range.y >= range.z ? 1 : 2;
    float3 together = 0;
    for (uint i = 0; i < 16; i++)
        together += (values[i][leads] - middle[leads]) * (values[i] - middle);
    float3 low = select(together < 0, most, least);
    most = select(together < 0, least, most);
    least = low;
    float3 steps = float3(31, 63, 31);
    if (all((most - least) * steps < 1))
    {
        // Nearly the same everywhere: a third of the way from one end to the other, which says it three times as exactly
        int3 thirds = int3(round(middle * steps * 3)), near = (thirds + 1) / 3;
        uint3 a = uint3(near), b = uint3(clamp(near + thirds - near * 3, 0, int3(steps)));
        return uint2(a.x << 11 | a.y << 5 | a.z | (b.x << 11 | b.y << 5 | b.z) << 16, 0xaaaaaaaa);
    }
    uint3 a = uint3(round(least * steps)), b = uint3(round(most * steps));
    uint2 all = uint2(a.x << 11 | a.y << 5 | a.z | (b.x << 11 | b.y << 5 | b.z) << 16, 0);
    float3 way = b / steps - a / steps;
    float far = dot(way, way);
    if (far == 0)
        return all;
    for (uint i = 0; i < 16; i++)
    {
        uint along = uint(clamp(round(dot(values[i] - a / steps, way) / far * 3), 0, 3));
        uint pick = along == 0 ? 0 : along == 3 ? 1 : along + 1;
        all.y |= pick << i * 2;
    }
    return all;
}
