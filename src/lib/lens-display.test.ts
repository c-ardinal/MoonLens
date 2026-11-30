import { describe, expect, it } from 'vitest';
import {
  bandFont,
  bandWidth,
  hitIndex,
  overlaps,
  parseDisplay,
  placeBalloon,
  placeBands,
  stackInColumn
} from './lens-display';

const r = (left: number, top: number, width: number, height: number) => ({ left, top, width, height });
const area = { width: 400, height: 300 };

describe('parseDisplay', () => {
  it('keeps known modes and falls back otherwise', () => {
    expect(parseDisplay('balloon')).toBe('balloon');
    // 無効化中の形式：保存値は既定値へ
    expect(parseDisplay('below')).toBe('overlay');
    expect(parseDisplay('diagonal')).toBe('overlay');
    expect(parseDisplay(undefined, 'balloon')).toBe('balloon');
  });
});

describe('placeBands', () => {
  it('puts the band directly below the paragraph when the space is empty', () => {
    const src = r(10, 10, 200, 20);
    const [spot] = placeBands([{ source: src, size: { width: 200, height: 18 } }], [src], area);
    expect(spot).toEqual(r(10, 32, 200, 18));
  });

  it('never covers another paragraph: moves above, then beside', () => {
    const a = r(10, 40, 200, 20);
    const next = r(10, 64, 200, 20);
    const [spot] = placeBands([{ source: a, size: { width: 200, height: 18 } }], [a, next], area);
    // Below would cover `next`: above is free.
    expect(spot).toEqual(r(10, 20, 200, 18));
  });

  it('uses the right side when above and below are taken', () => {
    const a = r(10, 40, 150, 20);
    const obstacles = [a, r(0, 0, 400, 38), r(0, 62, 400, 200)];
    // Only beside the paragraph is free, and only to its right.
    obstacles[1] = r(0, 0, 170, 38);
    obstacles[2] = r(0, 62, 170, 200);
    const [spot] = placeBands([{ source: a, size: { width: 150, height: 18 } }], obstacles, area);
    expect(spot).toEqual(r(162, 40, 150, 18));
  });

  it('returns null when no spot is free, and bands do not overlap each other', () => {
    const a = r(0, 0, 400, 300);
    expect(placeBands([{ source: a, size: { width: 100, height: 20 } }], [a], area)).toEqual([null]);

    const p = r(10, 10, 100, 20);
    const q = r(10, 10, 100, 20);
    const [s1, s2] = placeBands(
      [
        { source: p, size: { width: 100, height: 18 } },
        { source: q, size: { width: 100, height: 18 } }
      ],
      [p],
      area
    );
    expect(s1 && s2 && overlaps(s1, s2)).toBe(false);
  });

  it('keeps bands inside the area', () => {
    const src = r(350, 10, 40, 20);
    const [spot] = placeBands([{ source: src, size: { width: 160, height: 18 } }], [src], area);
    expect(spot!.left + spot!.width).toBeLessThanOrEqual(area.width);
  });
});

describe('stackInColumn', () => {
  it('aligns with the paragraph and pushes down on overlap', () => {
    const out = stackInColumn(
      [
        { source: r(0, 50, 10, 10), size: { width: 100, height: 40 } },
        { source: r(0, 10, 10, 10), size: { width: 100, height: 60 } }
      ],
      420
    );
    expect(out[1]).toEqual(r(420, 10, 100, 60));
    expect(out[0]).toEqual(r(420, 74, 100, 40));
  });

  it('moves bands up to stay above the bottom of the area', () => {
    const items = [
      { source: r(0, 250, 10, 10), size: { width: 100, height: 40 } },
      { source: r(0, 280, 10, 10), size: { width: 100, height: 40 } }
    ];
    const out = stackInColumn(items, 420, 4, 300);
    expect(out[1].top + out[1].height).toBeLessThanOrEqual(300);
    expect(out[0].top + out[0].height + 4).toBeLessThanOrEqual(out[1].top);
  });

  it('runs past the bottom only when the bands do not fit at all', () => {
    const items = [0, 1, 2].map((i) => ({ source: r(0, i * 10, 10, 10), size: { width: 100, height: 60 } }));
    const out = stackInColumn(items, 420, 4, 100);
    expect(out[0].top).toBe(0);
    expect(out[1].top).toBe(64);
    expect(out[2].top).toBe(128);
  });
});

describe('placeBalloon', () => {
  it('avoids the source text when a free side exists', () => {
    const anchor = r(10, 10, 200, 40);
    const other = r(10, 56, 200, 40);
    const spot = placeBalloon(anchor, { width: 180, height: 40 }, [anchor, other], area);
    expect(overlaps(spot, anchor)).toBe(false);
    expect(overlaps(spot, other)).toBe(false);
  });

  it('stays in the area and off its own paragraph when everything else is text', () => {
    const anchor = r(10, 10, 100, 20);
    const all = r(0, 0, 400, 300);
    const spot = placeBalloon(anchor, { width: 120, height: 30 }, [anchor, all], area);
    expect(overlaps(spot, anchor)).toBe(false);
    expect(spot.top + spot.height).toBeLessThanOrEqual(area.height);
  });
});

describe('helpers', () => {
  it('hitIndex finds the paragraph under a point', () => {
    const rects = [r(0, 0, 10, 10), r(20, 0, 10, 10)];
    expect(hitIndex(rects, 25, 5)).toBe(1);
    expect(hitIndex(rects, 15, 5)).toBe(-1);
  });

  it('bandWidth and bandFont stay in range', () => {
    expect(bandWidth(r(0, 0, 50, 10), area)).toBe(160);
    expect(bandWidth(r(0, 0, 900, 10), area)).toBe(400);
    expect(bandFont(10)).toBe(12);
    expect(bandFont(100)).toBe(20);
    expect(bandFont(NaN)).toBe(14);
  });
});

describe('file display', () => {
  it('reserves a bounded margin and offers no outside mode', async () => {
    const { marginWidth, FILE_DISPLAY_MODES } = await import('./lens-display');
    expect(marginWidth(100)).toBe(160);
    expect(marginWidth(1000)).toBe(300);
    expect(marginWidth(5000)).toBe(360);
    expect(FILE_DISPLAY_MODES.map((m) => m.value)).toEqual(['overlay', 'ruby', 'balloon']);
  });
});

describe('ruby', () => {
  it('splits a translation by line weights at word boundaries', async () => {
    const { splitByWeights } = await import('./lens-display');
    expect(splitByWeights('one two three four', [1, 1])).toEqual(['one two', 'three four']);
    const ja = splitByWeights('オフライン翻訳はデータを手元に保持する。', [1, 1]);
    expect(ja.join('')).toBe('オフライン翻訳はデータを手元に保持する。');
    expect(ja).toHaveLength(2);
    expect(splitByWeights('short', [1, 1, 1]).join('')).toBe('short');
    // 句点は前の行へ
    const kin = splitByWeights('データを自分のPC内に保持する。モデルを手元で動作させる。', [27, 28]);
    for (const part of kin.slice(1)) expect(part.startsWith('。')).toBe(false);
  });

  it('places a line of ruby in each line gap with one font size', async () => {
    const { placeRuby } = await import('./lens-display');
    const lines = [r(10, 10, 300, 20), r(10, 50, 200, 20)];
    const out = placeRuby(lines, lines, area)!;
    expect(out.slots).toHaveLength(2);
    expect(out.font).toBeGreaterThanOrEqual(10);
    expect(out.font).toBeLessThanOrEqual(12);
    // 行間（30〜50）内、原文の行と非重複
    expect(out.slots[0].top).toBeGreaterThanOrEqual(30);
    expect(out.slots[0].top + out.slots[0].height).toBeLessThanOrEqual(50);
    for (const s of out.slots) for (const l of lines) expect(overlaps(s, l)).toBe(false);
  });

  it('falls back (null) when the line gaps are too tight', async () => {
    const { placeRuby } = await import('./lens-display');
    const lines = [r(10, 10, 300, 18), r(10, 32, 300, 18)];
    expect(placeRuby(lines, lines, area)).toBeNull();
  });

  it('uses the space above when the paragraph below is too close', async () => {
    const { placeRuby } = await import('./lens-display');
    const line = r(10, 100, 300, 20);
    const next = r(10, 122, 300, 20);
    const out = placeRuby([line], [line, next], area)!;
    expect(out.slots[0].top + out.slots[0].height).toBeLessThanOrEqual(100);
    expect(overlaps(out.slots[0], next)).toBe(false);
  });

  it('keeps ruby of adjacent paragraphs apart when earlier slots are obstacles', async () => {
    const { placeRuby } = await import('./lens-display');
    const box = { width: 400, height: 112 };
    const a = r(10, 50, 200, 20);
    const b = r(10, 90, 200, 20);
    const first = placeRuby([a], [a, b], box)!;
    expect(first.slots).toHaveLength(1);
    // 未確保では重複（下側の余白のみ、上側は先行段落のルビ）
    const naive = placeRuby([b], [a, b], box)!;
    expect(overlaps(naive.slots[0], first.slots[0])).toBe(true);
    // 確保済のルビを障害物へ追加：重複せず、余白不足として吹出しへ退避
    expect(placeRuby([b], [a, b, ...first.slots], box)).toBeNull();
  });

  it('keeps ruby in a ragged line gap off another paragraph', async () => {
    const { placeRuby } = await import('./lens-display');
    const box = { width: 400, height: 120 };
    const lines = [r(10, 30, 100, 20), r(10, 90, 300, 20)];
    const other = r(148, 58, 104, 24);
    // 直上は行間の他段落へ重複：直下も領域の下端で余白不足 → 吹出しへ退避
    expect(placeRuby(lines, [...lines, other], box)).toBeNull();
    // 下端に余白あり：直下へ配置、他段落と非重複
    const out = placeRuby(lines, [...lines, other], { width: 400, height: 140 })!;
    expect(out.slots[0].top).toBeGreaterThanOrEqual(50);
    for (const s of out.slots) expect(overlaps(s, other)).toBe(false);
  });

  it('keeps a close neighbouring paragraph as an obstacle', async () => {
    const { placeRuby } = await import('./lens-display');
    const pad = (x: ReturnType<typeof r>) => r(x.left - 2, x.top - 2, x.width + 4, x.height + 4);
    const a = r(10, 50, 200, 20);
    const b = r(10, 71, 200, 20);
    const out = placeRuby([a], [pad(a), pad(b)], { width: 400, height: 110 });
    // 直下は隣接段落と重複：直上へ配置
    expect(out).not.toBeNull();
    for (const s of out!.slots) expect(overlaps(s, b)).toBe(false);
    expect(out!.slots[0].top + out!.slots[0].height).toBeLessThanOrEqual(50);
  });
});
