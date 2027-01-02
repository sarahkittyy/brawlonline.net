"""Makes sound.bns, the channel's music, from a track. Only needed for another track; needs numpy and ffmpeg.

    python3 sound.py track.opus sound.bns [check.wav]

The Wii Menu plays it once from the start and then goes round from LOOP. What it takes is a BNS: DSP ADPCM, 8 bytes for
14 samples, here two channels at 24 kHz (the track has nothing above 12). check.wav: what a Wii makes of it, three times round.

The track is Project M's title theme, In the Wake of Legends, in Project+'s version. Its first 8 bars end on the chord
that leads back to their start, and bars 9 to 16 begin with the same chord and note. So the music runs on into bar 9
and fades from there to bar 1 within that first note: no cut is heard, and the reverb goes on over it."""
from __future__ import annotations

import struct
import subprocess
import sys
import wave
from pathlib import Path

import numpy as np

RATE, FRAME = 24000, 14
START = 0.030                                    # seconds; the track's first note comes at 0.05
LENGTH = 32 * 60 / 126                           # 8 bars at 126 a minute
FADE = 0.03, 0.40                                # after bar 9's start: within its first note
GAIN = 10 ** (1.5 / 20)                          # the peaks of Brawl's own channel sound


def cut(track: str) -> tuple[np.ndarray, int]:
    """The samples (2 rows), and where they go round to."""
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", track, "-map", "0:a", "-ar", str(RATE), "-ac", "2", "-f", "f32le", "-"],
                         check=True, stdout=subprocess.PIPE).stdout
    x = np.frombuffer(raw, "<f4").reshape(-1, 2).T.astype(float)[:, round(START * RATE):]
    size = round(LENGTH * RATE / FRAME) * FRAME  # whole frames: 0.3 ms longer
    loop = -(-round(FADE[1] * RATE) // FRAME) * FRAME
    t = np.clip((np.arange(loop) / RATE - FADE[0]) / (FADE[1] - FADE[0]), 0, 1) * np.pi / 2
    out = x[:, :size + loop].copy()
    out[:, size:] = x[:, size:size + loop] * np.cos(t) + x[:, :loop] * np.sin(t)
    return np.clip(np.round(out * GAIN * 32767), -32768, 32767).astype(np.int64), loop


def coefficients(x: np.ndarray) -> np.ndarray:
    """Eight pairs that predict a sample from the two before it: each frame's best pair, grouped."""
    p = np.concatenate([[0, 0], x]).astype(float)
    n = len(x) // FRAME
    a, b, y = (p[o:o + n * FRAME].reshape(n, FRAME) for o in (1, 0, 2))
    aa, ab, bb, ay, by, yy = ((u * v).sum(1) for u, v in ((a, a), (a, b), (b, b), (a, y), (b, y), (y, y)))
    det = aa * bb - ab * ab
    ok = det > 1e-6 * (aa * bb + 1)
    best = np.stack([(ay * bb - by * ab)[ok] / det[ok], (by * aa - ay * ab)[ok] / det[ok]], 1)
    c = best[np.argsort(best[:, 0])][np.linspace(0, len(best) - 1, 18).astype(int)[1:-1:2]]
    for _ in range(40):
        u, v = c[:, :1], c[:, 1:]
        err = (yy + u * u * aa + v * v * bb + 2 * u * v * ab - 2 * u * ay - 2 * v * by) / (yy + 1)
        near = err.argmin(0)
        for k in range(8):
            w = (near == k) / (yy + 1)
            m = np.array([[(w * aa).sum(), (w * ab).sum()], [(w * ab).sum(), (w * bb).sum()]])
            if np.linalg.det(m) > 1e-9:
                c[k] = np.linalg.solve(m, [(w * ay).sum(), (w * by).sum()])
    return np.clip(np.round(c * 2048), -32768, 32767).astype(np.int64)


def encode(x: np.ndarray, c: np.ndarray) -> tuple[bytes, np.ndarray]:
    """Every pair and scale tried for each frame, the closest kept. Also what it decodes to."""
    pair, scale = (v.ravel() for v in np.meshgrid(np.arange(8), np.arange(12), indexing="ij"))
    c1, c2, step = c[pair, 0], c[pair, 1], 1 << scale
    out, heard, h1, h2 = bytearray(), np.zeros(len(x), np.int64), 0, 0
    for at in range(0, len(x), FRAME):
        a, b = np.full(len(pair), h1), np.full(len(pair), h2)
        err, nibbles, got = np.zeros(len(pair)), [], []
        for s in x[at:at + FRAME]:
            guess = c1 * a + c2 * b
            q = np.clip(((s << 11) - guess + (step << 10)) // (step << 11), -8, 7)
            a, b = np.clip((q * (step << 11) + 1024 + guess) >> 11, -32768, 32767), a
            err += (a - s) ** 2
            nibbles.append(q)
            got.append(a)
        k = err.argmin()
        q = [int(v[k]) & 15 for v in nibbles]
        out.append(int(pair[k]) << 4 | int(scale[k]))
        out += bytes(q[i] << 4 | q[i + 1] for i in range(0, FRAME, 2))
        heard[at:at + FRAME] = [v[k] for v in got]
        h1, h2 = int(a[k]), int(b[k])
    return bytes(out), heard


def main(track: str, out: str, check: str | None = None) -> None:
    x, loop = cut(track)
    count, records, data, heard = x.shape[1], b"", b"", []
    for row in x:
        c = coefficients(row)
        coded, h = encode(row, c)
        # A channel's record: the pairs, gain, then header and two samples before the start, and before the loop's.
        records += struct.pack(">16h8H", *c.ravel(), 0, coded[0], 0, 0, coded[loop // FRAME * 8],
                               int(h[loop - 1]) & 0xFFFF, int(h[loop - 2]) & 0xFFFF, 0)
        data += coded + bytes(-len(coded) % 32)
        heard.append(h)
        noise = ((h - row) ** 2).mean()
        print(f"signal to noise {10 * np.log10((row.astype(float) ** 2).mean() / noise):.1f} dB")
    each = len(data) // 2
    info = struct.pack(">BBBBHHIIII", 0, 1, 2, 0, RATE, 0, loop, count, 0x18, 0) + struct.pack(">II", 0x20, 0x2C)
    info += struct.pack(">III", 0, 0x38, 0) + struct.pack(">III", each, 0x68, 0) + records
    info = b"INFO" + struct.pack(">I", 8 + len(info)) + info
    data = b"DATA" + struct.pack(">I", 8 + len(data)) + data
    head = struct.pack(">4sHHIHHIIII", b"BNS ", 0xFEFF, 0x0100, 32 + len(info) + len(data), 32, 2, 32, len(info), 32 + len(info), len(data))
    Path(out).write_bytes(head + info + data)
    print(f"{out}: {len(head + info + data)} bytes, {count / RATE:.2f} s, round from {loop / RATE:.2f}")
    if check:
        h = np.stack(heard)
        with wave.open(check, "wb") as w:
            w.setparams((2, 2, RATE, 0, "NONE", ""))
            w.writeframes(np.concatenate([h, h[:, loop:], h[:, loop:]], 1).T.astype("<i2").tobytes())


if __name__ == "__main__":
    main(*sys.argv[1:])
