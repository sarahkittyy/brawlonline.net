"""Pictures in few colours, for the plugin's art: RGB5A3 texels to a palette and each texel's place in
it (online_button_art.py, rank_badge_art.py). Standard library only (CI's plugin job has no Pillow)."""
from __future__ import annotations

import heapq
from collections import Counter


def rgb5a3(r: int, g: int, b: int, a: int) -> int:
    if a >= 0xF0:
        return 0x8000 | ((r >> 3) << 10) | ((g >> 3) << 5) | (b >> 3)
    return ((a >> 5) << 12) | ((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4)


def shown(c: int) -> tuple[float, float, float, float]:
    """What a texel puts on the screen: its light in red, green and blue, and how much it covers."""
    if c & 0x8000:
        return (c >> 10 & 31) * 255 / 31, (c >> 5 & 31) * 255 / 31, (c & 31) * 255 / 31, 255.0
    a = (c >> 12 & 7) * 255 / 7
    return (c >> 8 & 15) * a / 15, (c >> 4 & 15) * a / 15, (c & 15) * a / 15, a


def texel(s: tuple) -> int:
    """`shown` back to the nearest RGB5A3 texel."""
    a = round(s[3] * 7 / 255)
    if a <= 0:
        return 0
    steps = 31 if a == 7 else 15
    r, g, b = (min(steps, round(v * steps / s[3])) for v in s[:3])
    return 0x8000 | r << 10 | g << 5 | b if a == 7 else a << 12 | r << 8 | g << 4 | b


def few_colours(words: list[int], most: int) -> tuple[list[int], list[int]]:
    """(palette of `most` colours or fewer, its commonest first; each texel's place in it). Exact when the picture has no
    more; else the two colours whose joining changes the picture least are joined until it does (Ward's)."""
    words = [w if w & 0xF000 else 0 for w in words]   # (clear is clear)
    count = Counter(words)
    groups = {i: (count[w], shown(w), [w]) for i, w in enumerate(sorted(count))}

    def cost(a, b) -> float:
        return a[0] * b[0] / (a[0] + b[0]) * sum((x - y) ** 2 for x, y in zip(a[1], b[1]))

    heap = []
    if len(groups) > most:
        heap = [(cost(groups[i], groups[j]), i, j) for i in groups for j in groups if i < j]
        heapq.heapify(heap)
    new = len(groups)
    while len(groups) > most:
        _, i, j = heapq.heappop(heap)
        if i not in groups or j not in groups:
            continue
        a, b = groups.pop(i), groups.pop(j)
        n = a[0] + b[0]
        joined = (n, tuple((x * a[0] + y * b[0]) / n for x, y in zip(a[1], b[1])), a[2] + b[2])
        for k, g in groups.items():
            heapq.heappush(heap, (cost(g, joined), k, new))
        groups[new] = joined
        new += 1
    ranked = sorted(groups.values(), key=lambda g: (-g[0], g[2]))
    place = {w: k for k, g in enumerate(ranked) for w in g[2]}
    return [g[2][0] if len(g[2]) == 1 else texel(g[1]) for g in ranked], [place[w] for w in words]
