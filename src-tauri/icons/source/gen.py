"""MoonLens アプリアイコンの生成。

図案：八芒陣（外環・ルーン帯・正方形 2 枚の八芒）＋中央の三日月。外周の枠線なし。配色は本体（琥珀）と共通。
ドット絵のため、寸法単位の格子（16〜64）へ直接描画し、拡大は整数倍のみ（補間なし）。

使用法：python3 src-tauri/icons/source/gen.py（要 Pillow・NumPy）
出力先：src-tauri/icons/
"""
import math
from pathlib import Path

import numpy as np
from PIL import Image

BLACK, FAINT, MID, AMBER, CREAM = '#0b0805', '#8a5f24', '#c98a2e', '#ffb547', '#ffe0a6'
# src/lib/pixel/glyphs.ts の MINI_RUNES と同一。
MINI_RUNES = [['.#.', '###', '.#.', '#.#', '.#.'], ['#.#', '.#.', '###', '.#.', '#.#'],
              ['###', '#..', '##.', '#..', '#.#'], ['.#.', '#.#', '.#.', '.#.', '###'],
              ['#.#', '###', '#.#', '.#.', '.#.'], ['..#', '.##', '#.#', '.##', '..#']]
BAYER = np.array([[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]])
# 格子寸法 → 魔法陣の半径
RADIUS = {16: 8, 20: 10, 24: 12, 32: 16, 40: 19, 48: 23, 64: 30}


def rgba(hex_):
    return [int(hex_[i:i + 2], 16) for i in (1, 3, 5)] + [255]


class Canvas:
    def __init__(self, n):
        self.n = n
        self.a = np.zeros((n, n, 4), np.uint8)
        self.iy, self.ix = np.mgrid[0:n, 0:n]
        self.x, self.y = self.ix + .5, self.iy + .5

    def put(self, mask, col):
        self.a[mask] = rgba(col)

    def dist(self, cx, cy):
        return np.hypot(self.x - cx, self.y - cy)

    def disc(self, cx, cy, r):
        return self.dist(cx, cy) < r

    def ring(self, cx, cy, r, w):
        d = self.dist(cx, cy)
        return (d < r) & (d >= r - w)

    def diamond(self, cx, cy, r):
        return (np.abs(self.x - cx) + np.abs(self.y - cy)) < r

    def tile(self):
        """角丸の地（枠線なし）。"""
        n, r = self.n, self.n * .2
        m = np.ones((n, n), bool)
        for cx, cy, sx, sy in ((r, r, -1, -1), (n - r, r, 1, -1), (r, n - r, -1, 1), (n - r, n - r, 1, 1)):
            corner = ((self.x - cx) * sx > 0) & ((self.y - cy) * sy > 0)
            m &= ~(corner & (self.dist(cx, cy) >= r))
        return m

    def glyph(self, rows, x0, y0, col):
        for j, row in enumerate(rows):
            for i, ch in enumerate(row):
                if ch == '#':
                    self.a[y0 + j, x0 + i] = rgba(col)


def crescent(c, cx, cy, r):
    """左側が明部の三日月。"""
    return c.disc(cx, cy, r) & ~c.disc(cx + r * .42, cy - r * .231, r * .92)


def draw(n):
    """八芒陣：外環（＋ルーン帯）・正方形 2 枚の八芒・中央の月。格子寸法に応じ段階的に簡略化。"""
    c = Canvas(n)
    h = n / 2
    R = RADIUS[n]
    c.put(c.tile(), BLACK)
    if n >= 64:
        c.put(c.ring(h, h, R, 2), AMBER)
        for i in range(12):
            a = -math.pi / 2 + (i + .5) * math.pi / 6
            gx, gy = h + (R - 6) * math.cos(a), h + (R - 6) * math.sin(a)
            c.glyph(MINI_RUNES[i % len(MINI_RUNES)], round(gx - 1.5), round(gy - 2.5), MID)
        c.put(c.ring(h, h, R - 10, 1), MID)
        q = R - 11
    elif n >= 32:
        c.put(c.ring(h, h, R, 2 if n >= 48 else 1), AMBER)
        q = R - (4 if n >= 48 else 2)
        if n >= 48:
            c.put(c.ring(h, h, R - 3, 1), FAINT)
    else:
        c.put(c.ring(h, h, R, 1), AMBER)
        q = R - 1
    if n >= 24:  # 八芒：正方形＋菱形
        t = 1 if n < 64 else 1.5
        hs = q / math.sqrt(2)
        sq = (np.abs(c.x - h) < hs) & (np.abs(c.y - h) < hs)
        sq_in = (np.abs(c.x - h) < hs - t) & (np.abs(c.y - h) < hs - t)
        dm = c.diamond(h, h, q) & ~c.diamond(h, h, q - t * 1.5)
        c.put((sq & ~sq_in) | dm, MID if n >= 32 else FAINT)
        mr = hs - t - (1 if n >= 32 else 0)
    else:
        mr = R - 2
    if n >= 48:  # 月の暗部：網点
        dark = c.disc(h, h, mr) & ~crescent(c, h, h, mr)
        c.put(c.disc(h, h, mr + 1), BLACK)
        c.put(dark & (BAYER[c.iy % 4, c.ix % 4] < 5), FAINT)
    else:
        c.put(c.disc(h, h, mr + (1 if n >= 24 else 0)), BLACK)
    c.put(crescent(c, h, h, mr), CREAM)
    return Image.fromarray(c.a, 'RGBA')


def scaled(n, k, pad_to=None):
    im = draw(n)
    im = im.resize((n * k, n * k), Image.NEAREST)
    if pad_to:
        out = Image.new('RGBA', (pad_to, pad_to))
        out.paste(im, ((pad_to - im.width) // 2,) * 2)
        return out
    return im


def main():
    out = Path(__file__).resolve().parent.parent
    # Windows / Linux：余白なし。
    full = {n: scaled(n, 1) for n in RADIUS}
    full.update({128: scaled(64, 2), 256: scaled(64, 4), 512: scaled(64, 8)})
    full[32].save(out / '32x32.png')
    full[128].save(out / '128x128.png')
    full[256].save(out / '128x128@2x.png')
    full[512].save(out / 'icon.png')
    # Windows の小・大アイコン寸法（100/125/150/200 %：16/20/24/32・32/40/48/64）を全部収録。
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    full[256].save(out / 'icon.ico', sizes=[(s, s) for s in sizes], append_images=[full[s] for s in sizes[:-1]])
    # macOS：図案 75 %、周囲は余白。
    mac = [scaled(64, 12, 1024), scaled(64, 6, 512), scaled(64, 3, 256), scaled(48, 2, 128),
           scaled(48, 1, 64), scaled(24, 1, 32)]
    mac[0].save(out / 'icon.icns', append_images=mac[1:])


if __name__ == '__main__':
    main()
