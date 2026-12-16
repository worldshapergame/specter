"""Fits what clear things give back to curves the card can sum once for all of them, for crates/specter-core/src/optics.rs
and shaders/optics.slang.

Usage: python tools/spectral/fresnel.py

What a smooth clear thing gives back is exactly what Fresnel's equations say, for light that swings every way. But a
rough one gives back that summed over all its tiny mirrors, and the card can only look that sum up in a table if it is
the same few curves for every clear thing, each so much: Schlick's (1994), which is exact straight on and grazing, and
Hoffman's term (2023), which metals need anyway, and one more, c (1 - c)^3 of the cosine c. How much of the last two
fits best is worked out here for clear things from those that give back 1.75% straight on (ice, the least of solids and
fluids) to those that give back 25% (beyond diamond, 17%), as much nearer as can be to Fresnel by its share at every angle; and as a curve of the square
root of what they give back straight, which is how far Fresnel's equations move with it. Nothing here is tuned by eye.

Out come the numbers for both files, and how far the fit is from Fresnel: within 2 parts in 100 at any angle for water,
ice, glasses, acrylic, sapphire and diamond.
"""
import math

BENT = 1 / 7
LEAST = 0.0175
FROM, TO = math.sqrt(LEAST), 0.5
COSINES = [10 ** (-5 + 5 * i / 5999) for i in range(6000)]


def fresnel(c, eta):
    sideways = (1 - c * c) / (eta * eta)
    on = math.sqrt(max(1 - sideways, 0))
    along = (c - eta * on) / (c + eta * on)
    across = (eta * c - on) / (eta * c + on)
    return 0.5 * (along * along + across * across)


def schlick(c, straight):
    return straight + (1 - straight) * (1 - c) ** 5


def hoffman(c):
    return c * (1 - c) ** 6 / (BENT * (1 - BENT) ** 6)


def besides(c):
    return c * (1 - c) ** 3


def eta_of(straight):
    root = math.sqrt(straight)
    return (1 + root) / (1 - root)


def solve(a, b):
    """Gauss elimination with pivots: a x = b."""
    n = len(b)
    m = [row[:] + [b[i]] for i, row in enumerate(a)]
    for col in range(n):
        pivot = max(range(col, n), key=lambda r: abs(m[r][col]))
        m[col], m[pivot] = m[pivot], m[col]
        for r in range(col + 1, n):
            f = m[r][col] / m[col][col]
            for k in range(col, n + 1):
                m[r][k] -= f * m[col][k]
    x = [0.0] * n
    for r in reversed(range(n)):
        x[r] = (m[r][n] - sum(m[r][k] * x[k] for k in range(r + 1, n))) / m[r][r]
    return x


def best(straight):
    """How much of Hoffman's term and of the other curve to add to Schlick's, nearest to Fresnel by its share."""
    eta = eta_of(straight)
    a = [[0.0, 0.0], [0.0, 0.0]]
    b = [0.0, 0.0]
    for c in COSINES:
        f = fresnel(c, eta)
        parts = [hoffman(c) / f, besides(c) / f]
        off = (f - schlick(c, straight)) / f
        for i in range(2):
            b[i] += parts[i] * off
            for j in range(2):
                a[i][j] += parts[i] * parts[j]
    return solve(a, b)


def cubic(xs, ys):
    """The cubic nearest to the points, highest power first."""
    a = [[sum(x ** (6 - i - j) for x in xs) for j in range(4)] for i in range(4)]
    b = [sum(y * x ** (3 - i) for x, y in zip(xs, ys)) for i in range(4)]
    return solve(a, b)


def parts(straight, fit):
    root = math.sqrt(max(straight, 0))
    at = min(max(root, FROM), TO)
    fade = min(1, (1 - root) / (1 - TO))
    return [fade * sum(k * at ** (3 - i) for i, k in enumerate(one)) for one in fit]


def fitted(c, straight, fit):
    h, o = parts(straight, fit)
    more = (1 - c) ** 5
    flattest = min(straight / LEAST, 1)
    return straight * (1 - more) + flattest * (more + h * hoffman(c) + o * besides(c))


def main():
    straights = [LEAST + (0.25 - LEAST) * i / 46 for i in range(47)]
    found = [best(s) for s in straights]
    roots = [math.sqrt(s) for s in straights]
    fit = [cubic(roots, [f[0] for f in found]), cubic(roots, [f[1] for f in found])]
    print("// Rust (optics.rs)")
    print(f"pub const FIT_HOFFMAN: [f32; 4] = [{', '.join(f'{k:.8}' for k in fit[0])}];")
    print(f"pub const FIT_BESIDES: [f32; 4] = [{', '.join(f'{k:.8}' for k in fit[1])}];")
    print("// Slang (optics.slang)")
    print(f"static const float4 FIT_HOFFMAN = float4({', '.join(f'{k:.8}' for k in fit[0])});")
    print(f"static const float4 FIT_BESIDES = float4({', '.join(f'{k:.8}' for k in fit[1])});")
    for name, straight in [("ice", 0.0178), ("water", 0.0204), ("window glass", 0.0426), ("acrylic", 0.0393),
                           ("sapphire", 0.0767), ("diamond", 0.172), ("0.25", 0.25)]:
        eta = eta_of(straight)
        worst = max(abs(fitted(c, straight, fit) / fresnel(c, eta) - 1) for c in COSINES)
        print(f"// {name}: within {worst:.4f} of Fresnel")


if __name__ == "__main__":
    main()
