"""Writes PBRify's DAT upscaler (4x-PBRify_UpscalerV4, CC0, by Kim2091) as shaders/dat.slang runs it, and checks that what
it writes, done the way the card does it, says what DAT says.

python tools/matter/export_dat.py <4x-PBRify_UpscalerV4.safetensors> <dat.bin>
python tools/matter/export_dat.py <4x-PBRify_UpscalerV4.safetensors> <dat.bin> check [count]
python tools/matter/export_dat.py <4x-PBRify_UpscalerV4.safetensors> picture <folder>
python tools/matter/export_span.py same <that folder, after `guess <net.bin> <folder> <span.bin> <dat.bin>`>

DAT (Chen, Zhang et al., "Dual Aggregation Transformer for Image Super-Resolution", 2023) gives each place of a picture 180
numbers and changes them in 36 blocks, by turns looking at the places around it (in windows of 8 by 32 and 32 by 8) and at
how its numbers go together over the whole picture. Here its numbers are laid out for the card's matrix units: each of its
6 heads of 30 numbers gets 32, the last two always nought; every matrix is stored by what goes in, then by what comes out,
with its bias after it; batch norms are folded into what comes before them, and the scale of the windows' queries into
their weights.

The file: b"dat 01  ", then the count of residual groups and of blocks in each, then the count of parts, where each part
begins and how long it is (in halves, each beginning at a multiple of 32), then all parts as halves."""

import pathlib
import struct
import sys

import numpy as np
import torch
import torch.nn.functional as F

sys.path.insert(0, str(pathlib.Path(__file__).parent))
from export_span import BRIGHT, HIGH

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "datasets" / "spandrel"))

# What a place has, as DAT has them and as the card does
WIDE, HEADS, HEAD = 180, 6, 30
OWN = 32
PADDED = HEADS * OWN
# What its feed forward part has in between, and its two gates' inner numbers
HIDDEN = 2 * PADDED
CHANNEL_INNER, SPATIAL_INNER = 32, 16
# The upsampler's numbers, and what comes in: colours, less DAT's mean
FEAT, COLOURS = 64, 16
MEAN = (0.4488, 0.4371, 0.4040)
# Each part begins at a multiple of so many halves
ALIGN = 32
EPS_NORM = 1e-5
# Parts of one block, in this order (the seventh is the windows' place biases, or the heads' temperatures)
PARTS = 12


def padded(c):
    """Where number `c` of 180 is among the 192."""
    return c // HEAD * OWN + c % HEAD


PLACES = torch.tensor([padded(c) for c in range(WIDE)])
REAL = torch.zeros(PADDED, dtype=torch.bool)
REAL[PLACES] = True


def model(path):
    from safetensors.torch import load_file
    from spandrel import ModelLoader

    kept = load_file(str(path))
    for key in ("params_ema", "params"):
        kept = kept.get(key, kept)
    return ModelLoader("cpu").load_from_state_dict(kept).eval().model.float()


def matrix(weight, bias, into, outof, size_in, size_out):
    """A linear layer or 1 by 1 convolution (out, in) as the card's matrix: by what goes in, then what comes out; bias
    after. `into` and `outof` say where each of its numbers goes."""
    weight = weight.reshape(weight.shape[0], weight.shape[1])
    kept = torch.zeros(size_in, size_out)
    kept[into[:, None], outof[None, :]] = weight.T
    after = torch.zeros(size_out)
    if bias is not None:
        after[outof] = bias
    return torch.cat([kept.flatten(), after])


def close(weight, bias, into, outof, size_in, size_out):
    """A 3 by 3 convolution as the card's: for each of the 9 places, by row, a matrix as `matrix`; one bias after all."""
    kept = torch.zeros(9, size_in, size_out)
    for by in range(9):
        kept[by][into[:, None], outof[None, :]] = weight[:, :, by // 3, by % 3].T
    after = torch.zeros(size_out)
    if bias is not None:
        after[outof] = bias
    return torch.cat([kept.flatten(), after])


def folded(weight, bias, norm):
    """`weight` and `bias` with the batch norm after them taken in."""
    by = norm.weight / torch.sqrt(norm.running_var + norm.eps)
    bias = bias if bias is not None else torch.zeros_like(norm.running_mean)
    return weight * by.reshape(-1, *[1] * (weight.dim() - 1)), (bias - norm.running_mean) * by + norm.bias


def depthwise(weight, bias, places, size):
    """A 3 by 3 convolution of each number alone: 9 rows of `size`, then the bias."""
    kept = torch.zeros(9, size)
    kept[:, places] = weight.reshape(-1, 9).T
    after = torch.zeros(size)
    after[places] = bias
    return torch.cat([kept.flatten(), after])


def norm(layer, places, size):
    """A layer norm: its weights and biases, nought where nothing is."""
    kept = torch.zeros(2, size)
    kept[0, places], kept[1, places] = layer.weight, layer.bias
    return kept.flatten()


def gates(attention):
    """The two little gates of an attention part: on the mean of all places, and on each place alone."""
    inner = torch.arange(attention.channel_interaction[1].out_channels)
    weight, bias = folded(attention.channel_interaction[1].weight, attention.channel_interaction[1].bias,
                          attention.channel_interaction[2])
    first = matrix(weight, bias, PLACES, inner, PADDED, CHANNEL_INNER)
    last = attention.channel_interaction[4]
    second = matrix(last.weight, last.bias, inner, PLACES, CHANNEL_INNER, PADDED)
    inner = torch.arange(attention.spatial_interaction[0].out_channels)
    weight, bias = folded(attention.spatial_interaction[0].weight, attention.spatial_interaction[0].bias,
                          attention.spatial_interaction[1])
    third = matrix(weight, bias, PLACES, inner, PADDED, SPATIAL_INNER)
    last = attention.spatial_interaction[3]
    fourth = torch.zeros(SPATIAL_INNER + 1)
    fourth[inner] = last.weight.flatten()
    fourth[SPATIAL_INNER] = last.bias[0]
    return torch.cat([first, second]), torch.cat([third, fourth])


def window_biases(attention):
    """For each of the windows' two ways: the place bias of each head for each step between two places, by row."""
    tables = []
    for branch in attention.attns:
        with torch.no_grad():
            table = branch.pos(branch.rpe_biases)
        tables.append(table.T.flatten())
    return torch.cat(tables)


def block(datb, spatial):
    """The 12 parts of one block."""
    attention, ffn = datb.attn, datb.ffn
    third = torch.cat([PLACES, PLACES + PADDED, PLACES + 2 * PADDED])
    weight, bias = attention.qkv.weight.clone(), attention.qkv.bias
    bias = bias.clone() if bias is not None else torch.zeros(3 * WIDE)
    if spatial:
        scale = attention.attns[0].scale
        weight[:WIDE] *= scale
        bias[:WIDE] *= scale
    qkv = matrix(weight, bias, PLACES, third, PADDED, 3 * PADDED)
    proj = matrix(attention.proj.weight, attention.proj.bias, PLACES, PLACES, PADDED, PADDED)
    weight, bias = folded(attention.dwconv[0].weight, attention.dwconv[0].bias, attention.dwconv[1])
    dwconv = depthwise(weight, bias, PLACES, PADDED)
    channel, place = gates(attention)
    if spatial:
        seventh = window_biases(attention)
    else:
        seventh = torch.zeros(8)
        seventh[:HEADS] = attention.temperature.flatten()
    halves = torch.cat([PLACES, PLACES + PADDED])
    fc1 = matrix(ffn.fc1.weight, ffn.fc1.bias, PLACES, halves, PADDED, HIDDEN)
    gate_norm = norm(ffn.sg.norm, PLACES, PADDED)
    gate_conv = depthwise(ffn.sg.conv.weight, ffn.sg.conv.bias, PLACES, PADDED)
    fc2 = matrix(ffn.fc2.weight, ffn.fc2.bias, PLACES, PLACES, PADDED, PADDED)
    return [norm(datb.norm1, PLACES, PADDED), qkv, proj, dwconv, channel, place, seventh,
            norm(datb.norm2, PLACES, PADDED), fc1, gate_norm, gate_conv, fc2]


def parts(net):
    """All parts in the order dat.rs reads them."""
    colours, feat = torch.arange(3), torch.arange(FEAT)
    yield close(net.conv_first.weight, net.conv_first.bias, colours, PLACES, COLOURS, PADDED)
    yield norm(net.before_RG[1], PLACES, PADDED)
    for group in net.layers:
        for b, datb in enumerate(group.blocks):
            yield from block(datb, b % 2 == 0)
        yield close(group.conv.weight, group.conv.bias, PLACES, PLACES, PADDED, PADDED)
    yield norm(net.norm, PLACES, PADDED)
    yield close(net.conv_after_body.weight, net.conv_after_body.bias, PLACES, PLACES, PADDED, PADDED)
    first = net.conv_before_upsample[0]
    yield close(first.weight, first.bias, PLACES, feat, PADDED, FEAT)
    for step in net.upsample:
        if isinstance(step, torch.nn.Conv2d):
            yield close(step.weight, step.bias, feat, torch.arange(4 * FEAT), FEAT, 4 * FEAT)
    # (and a fourth number, that the height of each new place is drawn from, as SPAN's)
    bias = net.conv_last.bias + torch.tensor(MEAN)
    bright = torch.tensor(BRIGHT)
    weight = torch.cat([net.conv_last.weight, HIGH * torch.einsum("c,cimn->imn", bright, net.conv_last.weight)[None]])
    bias = torch.cat([bias, HIGH * (bright @ bias)[None]])
    yield close(weight, bias, feat, torch.arange(4), FEAT, COLOURS)


@torch.no_grad()
def write(net, path):
    found = [part.half() for part in parts(net)]
    groups, blocks = len(net.layers), len(net.layers[0].blocks)
    assert len(found) == 2 + groups * (blocks * PARTS + 1) + 6
    head = 8 + 12 + 8 * len(found)
    at = (head // 2 + ALIGN - 1) // ALIGN * ALIGN
    table, data = [], bytearray()
    for part in found:
        table.append((at, part.numel()))
        data += part.numpy().astype("<f2").tobytes()
        end = at + part.numel()
        padding = (end + ALIGN - 1) // ALIGN * ALIGN - end
        data += bytes(2 * padding)
        at = end + padding
    out = bytearray(b"dat 01  ")
    out += struct.pack("<III", groups, blocks, len(found))
    for begins, halves in table:
        out += struct.pack("<II", begins, halves)
    out += bytes(2 * table[0][0] - len(out))
    out += data
    pathlib.Path(path).write_bytes(bytes(out))
    print(f"{path}: {len(found)} parts, {len(out) / 1e6:.1f} MB")


def read(path):
    """The parts of a file `write` made, as floats."""
    kept = pathlib.Path(path).read_bytes()
    assert kept[:8] == b"dat 01  "
    groups, blocks, count = struct.unpack_from("<III", kept, 8)
    table = [struct.unpack_from("<II", kept, 20 + 8 * i) for i in range(count)]
    halves = np.frombuffer(kept, "<f2")
    return groups, blocks, [torch.from_numpy(halves[at:at + n].astype(np.float32)) for at, n in table]


# What follows does what the card does, with the file's numbers and nothing of DAT's own, to see that they say the same.


def gelu(x):
    return 0.5 * x * (1 + torch.erf(x / np.sqrt(2)))


def layer_norm(x, part):
    """Over the 180 numbers that are there; the rest stay nought."""
    gamma, beta = part[:PADDED], part[PADDED:]
    real = x[..., REAL]
    mean = real.mean(-1, keepdim=True)
    spread = ((real - mean) ** 2).mean(-1, keepdim=True)
    return (x - mean) / torch.sqrt(spread + EPS_NORM) * gamma + beta


def times(x, part, size_in, size_out):
    weights = part[: size_in * size_out].reshape(size_in, size_out)
    return x @ weights + part[size_in * size_out:]


def close_by(x, part, size_in, size_out):
    """x: height, width, size_in."""
    h, w, _ = x.shape
    weights = part[: 9 * size_in * size_out].reshape(9, size_in, size_out)
    around = F.pad(x, (0, 0, 1, 1, 1, 1))
    out = part[9 * size_in * size_out:].expand(h, w, size_out).clone()
    for by in range(9):
        out += around[by // 3: by // 3 + h, by % 3: by % 3 + w] @ weights[by]
    return out


def each_close(x, part):
    h, w, size = x.shape
    weights = part[: 9 * size].reshape(9, size)
    around = F.pad(x, (0, 0, 1, 1, 1, 1))
    out = part[9 * size:].expand(h, w, size).clone()
    for by in range(9):
        out += around[by // 3: by // 3 + h, by % 3: by % 3 + w] * weights[by]
    return out


def place_gate(part, given):
    first = part[: PADDED * SPATIAL_INNER + SPATIAL_INNER]
    second = part[PADDED * SPATIAL_INNER + SPATIAL_INNER:]
    inner = gelu(times(given, first, PADDED, SPATIAL_INNER))
    return inner @ second[:SPATIAL_INNER] + second[SPATIAL_INNER]


def channel_gate(part, given):
    first = part[: PADDED * CHANNEL_INNER + CHANNEL_INNER]
    second = part[PADDED * CHANNEL_INNER + CHANNEL_INNER:]
    return times(gelu(times(given, first, PADDED, CHANNEL_INNER)), second, CHANNEL_INNER, PADDED)


def windows(q, k, v, tables, rg, b):
    """The windows' attention, as dat.slang works it out: for each place, the places of its window and their regions."""
    h, w, _ = q.shape
    shifted = (rg % 2 == 0 and b > 0 and (b - 2) % 4 == 0) or (rg % 2 == 1 and b % 4 == 0)
    out = torch.zeros_like(q)
    at = 0
    for branch, (tall, wide) in enumerate(((8, 32), (32, 8))):
        biases = tables[at: at + 3 * (2 * tall - 1) * (2 * wide - 1)].reshape(3, 2 * tall - 1, 2 * wide - 1)
        at += biases.numel()
        shift = (tall // 2, wide // 2) if shifted else (0, 0)
        # Where each place is after the roll, its window and its region
        ys = (torch.arange(h, device=q.device) - shift[0]) % h
        xs = (torch.arange(w, device=q.device) - shift[1]) % w
        region = lambda r, size, step: torch.where(r < size - step[0], 0, torch.where(r < size - step[1], 1, 2))
        ry = region(ys, h, (tall, shift[0])) if shifted else torch.zeros_like(ys)
        rx = region(xs, w, (wide, shift[1])) if shifted else torch.zeros_like(xs)
        for head in range(3):
            c = (branch * 3 + head) * OWN
            for wy in range(h // tall):
                for wx in range(w // wide):
                    # The places of this window, by their rolled place
                    rows = torch.nonzero((ys >= wy * tall) & (ys < (wy + 1) * tall)).flatten()
                    cols = torch.nonzero((xs >= wx * wide) & (xs < (wx + 1) * wide)).flatten()
                    yy, xx = torch.meshgrid(rows, cols, indexing="ij")
                    yy, xx = yy.flatten(), xx.flatten()
                    qs, ks, vs = (t[yy, xx, c: c + OWN] for t in (q, k, v))
                    logits = qs @ ks.T
                    dy = ys[yy][:, None] - ys[yy][None, :] + tall - 1
                    dx = xs[xx][:, None] - xs[xx][None, :] + wide - 1
                    logits = logits + biases[head][dy, dx]
                    regions = ry[yy] * 3 + rx[xx]
                    logits = logits + torch.where(regions[:, None] != regions[None, :], -100.0, 0.0)
                    out[yy, xx, c: c + OWN] = torch.softmax(logits, -1) @ vs
    return out


def channels(q, k, v, temperatures):
    h, w, _ = q.shape
    out = torch.zeros_like(q)
    for head in range(HEADS):
        c = head * OWN
        qs, ks, vs = (t[..., c: c + HEAD].reshape(h * w, HEAD) for t in (q, k, v))
        qs = qs / qs.norm(dim=0).clamp_min(1e-12)
        ks = ks / ks.norm(dim=0).clamp_min(1e-12)
        weights = torch.softmax(qs.T @ ks * temperatures[head], -1)
        out[..., c: c + HEAD] = (vs @ weights.T).reshape(h, w, HEAD)
    return out


def attention(x, part, rg, b):
    _, qkv, proj, dwconv, channel, place, seventh = part[:7]
    both = times(x, qkv, PADDED, 3 * PADDED)
    q, k, v = both[..., :PADDED], both[..., PADDED:2 * PADDED], both[..., 2 * PADDED:]
    conv = gelu(each_close(v, dwconv))
    if b % 2 == 0:
        attended = windows(q, k, v, seventh, rg, b)
        by_channel = torch.sigmoid(channel_gate(channel, conv.mean((0, 1))))
        by_place = torch.sigmoid(place_gate(place, attended))[..., None]
        mixed = attended * by_channel + conv * by_place
    else:
        attended = channels(q, k, v, seventh)
        by_place = torch.sigmoid(place_gate(place, conv))[..., None]
        by_channel = torch.sigmoid(channel_gate(channel, attended.mean((0, 1))))
        mixed = attended * by_place + conv * by_channel
    return times(mixed, proj, PADDED, PADDED)


def forward_part(x, part):
    _, _, _, _, _, _, _, _, fc1, gate_norm, gate_conv, fc2 = part
    inner = gelu(times(x, fc1, PADDED, HIDDEN))
    first, second = inner[..., :PADDED], inner[..., PADDED:]
    second = each_close(layer_norm(second, gate_norm), gate_conv)
    return times(first * second, fc2, PADDED, PADDED)


def shuffled(x):
    h, w, size = x.shape
    return x.reshape(h, w, size // 4, 2, 2).permute(0, 3, 1, 4, 2).reshape(2 * h, 2 * w, size // 4)


@torch.no_grad()
def planned(groups, blocks, found, rgb):
    """rgb: height, width, 3 in 0..1, on the card's device. What the card is to make of it, 4 times as large."""
    found = [part.to(rgb.device) for part in found]
    h, w, _ = rgb.shape
    given = torch.zeros(h, w, COLOURS, device=rgb.device)
    given[..., :3] = rgb - torch.tensor(MEAN, device=rgb.device)
    shallow = close_by(given, found[0], COLOURS, PADDED)
    x = layer_norm(shallow, found[1])
    at = 2
    for rg in range(groups):
        start = x
        for b in range(blocks):
            part = found[at: at + PARTS]
            x = x + attention(layer_norm(x, part[0]), part, rg, b)
            x = x + forward_part(layer_norm(x, part[7]), part)
            at += PARTS
        x = start + close_by(x, found[at], PADDED, PADDED)
        at += 1
    x = close_by(layer_norm(x, found[at]), found[at + 1], PADDED, PADDED) + shallow
    x = F.leaky_relu(close_by(x, found[at + 2], PADDED, FEAT), 0.01)
    x = shuffled(close_by(x, found[at + 3], FEAT, 4 * FEAT))
    x = shuffled(close_by(x, found[at + 4], FEAT, 4 * FEAT))
    return close_by(x, found[at + 5], FEAT, COLOURS)[..., :3]


def check(net, path, count):
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "runs" / "py"))
    import dat_half

    groups, blocks, found = read(path)
    net = net.cuda()
    scores = []
    for name, rgb in dat_half.textures(count, 64):
        wrapped = np.pad(rgb, ((16, 16), (16, 16), (0, 0)), "wrap")
        right = dat_half.run(net, wrapped, "full")
        mine = planned(groups, blocks, found, torch.from_numpy(wrapped).cuda()).cpu().numpy()
        scores.append(dat_half.psnr(right.clip(0, 1), mine.clip(0, 1)))
        print(f"{name:28s} the file, done as the card does: {scores[-1]:6.2f} dB from DAT")
    print(f"mean {np.mean(scores):.2f} dB, worst {min(scores):.2f} dB")


# Pieces are so large at most, each with a margin that makes it a multiple of 32 (crate::dat)
PIECE = 128


def margined(side):
    every = (side + 32 + 31) // 32 * 32
    return every, (every - side) // 2


@torch.no_grad()
def picture(net, out):
    """A texture of 256 by 192 for the card to draw, and what DAT draws of it, piece by piece as the card does: its colours,
    and how high each new place is over what lies between the means of the old ones (as export_span.drawn)."""
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2] / "runs" / "py"))
    import dat_half
    import weigh
    from export_span import HIGHEST, MARGIN

    net = net.cuda()
    name, rgb = next(iter(dat_half.textures(1, 256)))
    rgb = (rgb[:192] * 255).round().astype(np.uint8)
    h, w, _ = rgb.shape
    told = np.full(len(weigh.CLUES), np.nan, "<f4")
    solid = np.full((h, w, 1), 255, np.uint8)
    out.mkdir(parents=True, exist_ok=True)
    (out / "picture.rgba").write_bytes(struct.pack("<2I", w, h) + told.tobytes() + np.dstack([rgb, solid]).tobytes())
    wrapped = np.pad(rgb / 255, ((MARGIN, MARGIN), (MARGIN, MARGIN), (0, 0)), "wrap").astype(np.float32)
    drawn = np.zeros((h * 4, w * 4, 3), np.float32)
    for y in range(0, h, PIECE):
        for x in range(0, w, PIECE):
            (high, top), (wide, left) = margined(min(PIECE, h - y)), margined(min(PIECE, w - x))
            down, across = high - 2 * top, wide - 2 * left
            part = wrapped[MARGIN + y - top: MARGIN + y - top + high, MARGIN + x - left: MARGIN + x - left + wide]
            big = dat_half.run(net, np.ascontiguousarray(part), "full")
            drawn[y * 4:(y + down) * 4, x * 4:(x + across) * 4] = big[top * 4:(top + down) * 4, left * 4:(left + across) * 4]
    color = torch.from_numpy(drawn).permute(2, 0, 1)[None]
    high = HIGH * torch.einsum("c,bchw->bhw", torch.tensor(BRIGHT), color)[:, None]
    by = MARGIN * 4
    high = F.pad(high, (by, by, by, by), mode="circular")
    means = F.avg_pool2d(high, 4)
    high = (high - F.interpolate(means, scale_factor=4, mode="bilinear", align_corners=False))[0, 0, by:-by, by:-by]
    np.savez(out / "right.npz", color=drawn.clip(0, 1), high=high.numpy())
    print(f"{name}: {out / 'picture.rgba'}, height spread {high.std():.4f} (at most {HIGHEST})")


def main():
    net = model(sys.argv[1])
    if sys.argv[2] == "picture":
        return picture(net, pathlib.Path(sys.argv[3]))
    if len(sys.argv) > 3 and sys.argv[3] == "check":
        check(net, sys.argv[2], int(sys.argv[4]) if len(sys.argv) > 4 else 3)
    else:
        write(net, sys.argv[2])


if __name__ == "__main__":
    main()
