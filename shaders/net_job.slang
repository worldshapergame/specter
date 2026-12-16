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

// For DAT (tools/matter/export_dat.py), which draws textures finer still once SPAN has. shaders/dat_times.slang:
public static const uint DAT_TIMES = 13;   // the numbers of each place by a matrix
public static const uint DAT_CLOSE = 14;   // those of the 3 by 3 places around it
// shaders/dat_windows.slang:
public static const uint DAT_WINDOWS = 15; // attention within windows
public static const uint DAT_GRAM = 16;    // how each head's numbers go with each other over 256 places
// shaders/dat.slang:
public static const uint DAT_GIVEN = 17;   // what READ took of a piece, as DAT is given it
public static const uint DAT_NORM = 18;    // a layer norm
public static const uint DAT_AROUND = 19;  // 3 by 3 places, each number by itself
public static const uint DAT_POOL = 20;    // the sum of each number over 256 places
public static const uint DAT_POOLED = 21;  // the gate of each number, from its mean over all places
public static const uint DAT_MIX = 22;     // attention and convolution, each through a gate
public static const uint DAT_SOFTMAX = 23; // the attention of each head's numbers to each other

// Where DRAW's places begin in what it reads (`MARGIN` in shaders/net.slang)
public static const uint DRAW_MARGIN = 32;

public static const uint ONLY_MORE = 1; // what is below 0 becomes 0
public static const uint ADDS = 2;      // `other` is added

public static const uint HAS_HOLES = 4; // for READ: the texture's alpha says how solid it is
public static const uint BY_CHANCE = 8; // and the last number of each place is any from 0 to 1
public static const uint HEIGHTS = 16;  // for DRAW and PACK: alpha becomes how high each place is, and not what the texture's is
// For the upscaler (tools/matter/export_span.py):
public static const uint SILU_IN = 32;  // what is looked at is first x * sigmoid(x)
public static const uint GATE = 64;     // for CLOSE: (what it says + `other`) * (sigmoid(what it says) - 0.5)
// For DAT; ADDS adds `other` as floats:
public static const uint GELU = 128;
public static const uint LEAKY = 256;        // what is below 0 becomes a hundredth of it
public static const uint FROM_FLOAT = 512;   // `from` has floats
public static const uint TO_FLOAT = 1024;    // and `to`
public static const uint SHUFFLE = 2048;     // each 4 numbers of a place become one of 2 by 2 places
public static const uint SAID_OUT = 4096;    // into what DRAW reads
public static const uint SHIFTED = 8192;     // the windows are shifted by half of them
public static const uint BY_CONV = 16384;    // for DAT_MIX: the gate of each place goes by the convolution
public static const uint TIMES_OTHER = 32768; // for DAT_AROUND: times `other`
public static const uint TWICE = 65536;      // to a second place too

public float gelu(float x)
{
    // (erf by Abramowitz and Stegun 7.1.26, off by less than 1.5e-7)
    float z = abs(x) * 0.70710678;
    float t = 1 / (1 + 0.3275911 * z);
    float erf = 1 - t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429)))) * exp(-z * z);
    return 0.5 * x * (1 + sign(x) * erf);
}

// An address that is told as two halves
public uint64_t addressOf(uint2 parts)
{
    return uint64_t(parts.x) | uint64_t(parts.y) << 32;
}
