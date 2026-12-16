// What shaders/net.slang and shaders/net_matrix.slang are told to do: `Job` in crates/specter-render/src/learned.rs.

public struct Job
{
    // Where they are: pointers to halves, which a push constant may not hold everywhere
    public uint64_t from_;  // the layer it looks at: all numbers of a place, then those of the next
    public uint64_t other_; // one more that is added
    public uint64_t to_;
    public uint64_t weights_;
    public uint2 before; // how large `from` is
    public uint2 size;   // and `to`
    public uint into;    // how many numbers `from` has for each place
    public uint outof;   // and `to`
    public uint step;
    public uint flags;
    // For READ: so large the picture is without its margin, which shows what is on the other side of it
    public uint2 inner;
    public int texture;
    public int leans; // the one that says how it leans, or -1; and how that does
    public uint kind;
    public uint linear; // 1 where the texture's colours come as light: what was learned is told as they are stored
    public uint places; // so many beside each other are worked on by a group
    public uint first;  // the row of groups to begin with
    // For READ and DRAW: where in the texture the piece that is worked on begins, if that is not all of it: hints[0].xy
    // For JUDGE: what else speaks for each kind, as halves. `flags` are two more: how much of it lets through what is
    // behind it, and how much has holes
    public uint4 hints[2];
};

public static const uint READ = 0;    // a texture, and the way it leans where that is known
public static const uint CLOSE = 1;   // 3 by 3 places
public static const uint AROUND = 2;  // 7 by 7 places, each number by itself
public static const uint MIX = 3;     // all numbers of a place, by way of three times as many
public static const uint POINT = 4;   // the same, straight
public static const uint SMALLER = 5; // 2 by 2 places to one
public static const uint LARGER = 6;  // between the places of one that is half as large
public static const uint WHOLE = 7;   // one answer for all of it
public static const uint JUDGE = 8;   // what it is, going by all answers and what else is known: `Verdict`

public static const uint INNER = 11;  // in each row, the mean of each number and of its square
// CLOSE on the card's matrix units, where both have a multiple of 16 numbers for each place: shaders/net_matrix.slang
public static const uint MATRIX = 12;

// For textures that are drawn finer than they are, by what tools/matter/export_span.py exports:
public static const uint DRAW = 9;     // what is said of each place becomes 4 by 4 of them, packed; and half as fine, not packed yet
public static const uint PACK = 10;   // the rest of the levels: the second from those halves, and then as the texture has them

public static const uint ONLY_MORE = 1; // what is below 0 becomes 0
public static const uint ADDS = 2;      // `other` is added

public static const uint HAS_HOLES = 4; // for READ: the texture's alpha says how solid it is
public static const uint BY_CHANCE = 8; // and the last number of each place is any from 0 to 1
public static const uint HEIGHTS = 16;  // for DRAW and PACK: alpha becomes how high each place is, and not what the texture's is
// For the upscaler (tools/matter/export_span.py):
public static const uint SILU_IN = 32;  // what is looked at is first x * sigmoid(x)
public static const uint GATE = 64;     // for CLOSE: (what it says + `other`) * (sigmoid(what it says) - 0.5)
