import { describe, expect, it } from 'vitest';
import { breakLines, flowColumns, flowLayout, tokenize, wordCap, writesVertically } from './flow-layout';

// Monospace stand-in: CJK = 1 em, everything else = 0.5 em.
const measure = (t: string) =>
  Array.from(t).reduce((w, c) => w + (/[\u3000-鿿＀-￯]/.test(c) ? 1 : 0.5), 0);

const rows = (n: number, pitch = 28, h = 20, left = 0, width = 400) =>
  Array.from({ length: n }, (_, i) => ({ left, top: i * pitch, width, height: h }));

describe('tokenize', () => {
  it('keeps closing punctuation and small kana off the line start', () => {
    const t = tokenize('北風は「強い」。ちょっと');
    expect(t.some((x) => x.startsWith('。'))).toBe(false);
    expect(t.some((x) => x.startsWith('」'))).toBe(false);
    expect(t.some((x) => x.startsWith('ょ'))).toBe(false);
    expect(t.some((x) => x.endsWith('「'))).toBe(false);
    expect(t.join('')).toBe('北風は「強い」。ちょっと');
  });

  it('splits Latin text into words and spaces', () => {
    expect(tokenize('Hello big world').filter((x) => x.trim())).toEqual(['Hello', 'big', 'world']);
  });
});

describe('breakLines', () => {
  it('wraps at word boundaries and drops trailing spaces', () => {
    const lines = breakLines(tokenize('aaaa bbbb cccc'), () => 9 * 0.5, measure);
    expect(lines).toEqual(['aaaa bbbb', 'cccc']);
  });

  it('splits a token wider than the line', () => {
    const lines = breakLines(['abcdefgh'], () => 2, measure);
    expect(lines).toEqual(['abcd', 'efgh']);
  });

  it('uses each line’s own width', () => {
    const lines = breakLines(tokenize('あいうえおかきくけこ'), (i) => (i === 0 ? 3 : 10), measure);
    expect(lines[0]).toBe('あいう');
  });
});

describe('flowLayout', () => {
  it('puts the translation on the source rows at the largest fitting size', () => {
    // 400 / 18 = 22 chars per row: 110 chars fill the 5 rows exactly.
    const r = flowLayout('あ'.repeat(110), {
      width: 400,
      height: 132,
      rows: rows(5),
      align: 'left',
      maxFont: 18,
      measure
    });
    expect(r.overflow).toBe(false);
    expect(r.fontSize).toBe(18);
    expect(r.lines.map((l) => l.top)).toEqual([0, 28, 56, 84, 112]);
    expect(r.lines.every((l) => l.height === 20)).toBe(true);
  });

  it('keeps a first-line indent', () => {
    const src = rows(3);
    src[0] = { ...src[0], left: 24, width: 376 };
    const r = flowLayout('あ'.repeat(40), {
      width: 400,
      height: 76,
      rows: src,
      align: 'left',
      maxFont: 16,
      measure
    });
    expect(r.lines[0].left).toBe(24);
    expect(r.lines[0].width).toBe(376);
    expect(r.lines[1].left).toBe(0);
  });

  it('shrinks the font before leaving the source rows', () => {
    // 50 chars over 2 rows of 400 px: 16 px keeps both rows.
    const r = flowLayout('あ'.repeat(50), {
      width: 400,
      height: 40,
      rows: rows(2, 20, 20),
      align: 'left',
      maxFont: 18,
      measure
    });
    expect(r.overflow).toBe(false);
    expect(r.fontSize).toBe(16);
    expect(r.lines.map((l) => l.top)).toEqual([0, 20]);
  });

  it('spreads the lines when the rows would cost much of the font size', () => {
    // 2 widely spaced rows: 100 chars need 8 px on them, 11.5 px spread out.
    const r = flowLayout('あ'.repeat(100), {
      width: 400,
      height: 48,
      rows: rows(2, 28, 20),
      align: 'left',
      maxFont: 18,
      measure
    });
    expect(r.overflow).toBe(true);
    expect(r.fontSize).toBe(11.5);
    expect(r.lines.length).toBe(3);
  });

  it('spreads over the box when a single-line source gets a long translation', () => {
    const r = flowLayout('あ'.repeat(30), {
      width: 100,
      height: 60,
      rows: [{ left: 0, top: 20, width: 100, height: 20 }],
      align: 'left',
      maxFont: 18,
      measure
    });
    expect(r.lines.length).toBeGreaterThan(1);
    expect(r.overflow).toBe(true);
    const last = r.lines[r.lines.length - 1];
    expect(last.top + last.height).toBeLessThanOrEqual(60.5);
  });

  it('uses the whole box as one row without row data', () => {
    const r = flowLayout('Hi', { width: 100, height: 20, rows: [], align: 'center', maxFont: 14, measure });
    expect(r.lines).toEqual([{ text: 'Hi', left: 0, top: 0, width: 100, height: 20, textWidth: 14 }]);
    expect(r.fontSize).toBe(14);
  });
});

describe('flowLayout grow', () => {
  it('lets a short label run to the right instead of shrinking', () => {
    const base = { width: 60, height: 20, rows: [], align: 'left' as const, maxFont: 16, measure };
    expect(flowLayout('メインページ', base).fontSize).toBe(10);
    const grown = flowLayout('メインページ', { ...base, grow: 60 });
    expect(grown.fontSize).toBe(16);
    expect(grown.lines[0].textWidth).toBe(96);
    expect(grown.lines[0].width).toBe(60);
  });
});

describe('flowLayout overflow', () => {
  it('keeps a readable pitch when nothing fits', () => {
    const r = flowLayout('あ'.repeat(100), { width: 100, height: 20, rows: [], align: 'left', maxFont: 14, measure });
    expect(r.fontSize).toBe(7);
    for (const [a, b] of r.lines.slice(1).map((l, i) => [r.lines[i], l])) {
      expect(b.top - a.top).toBeGreaterThanOrEqual(7 * 1.15 - 1e-9);
    }
  });
});

describe('flowLayout beside a picture', () => {
  it('ends the rows beside the picture at the picture', () => {
    // Two rows beside a picture that starts at x = 200, two rows below it.
    const r = flowLayout('あ'.repeat(50), {
      width: 400,
      height: 104,
      rows: rows(4).map((row, i) => (i < 2 ? { ...row, width: 190, limit: 200 } : row)),
      align: 'left',
      maxFont: 20,
      measure
    });
    expect(r.overflow).toBe(false);
    expect(r.fontSize).toBe(20);
    expect(r.lines.map((l) => l.text.length)).toEqual([10, 10, 20, 10]);
    expect(r.lines.map((l) => l.width)).toEqual([200, 200, 400, 400]);
  });

  it('keeps spread lines clear of the picture', () => {
    const r = flowLayout('あ'.repeat(40), {
      width: 400,
      height: 48,
      rows: rows(2).map((row) => ({ ...row, width: 190, limit: 200 })),
      align: 'left',
      maxFont: 20,
      measure
    });
    expect(r.lines.every((l) => l.textWidth <= 200.01)).toBe(true);
  });
});

describe('flowLayout fill', () => {
  const centre = (l: { top: number; height: number }) => l.top + l.height / 2;

  it('fills the whole source block with a shorter translation', () => {
    // 60 chars would take 3 of the 5 rows at 18 px.
    const r = flowLayout('あ'.repeat(60), {
      width: 400,
      height: 132,
      rows: rows(5),
      align: 'left',
      maxFont: 18,
      measure
    });
    expect(r.overflow).toBe(false);
    expect(r.fontSize).toBeGreaterThan(18);
    expect(r.fontSize).toBeLessThanOrEqual(18 * 1.25);
    expect(r.lines.map((l) => l.text).join('')).toBe('あ'.repeat(60));
    // First line on the first row, last line on the last row.
    expect(centre(r.lines[0])).toBeCloseTo(10);
    expect(centre(r.lines[r.lines.length - 1])).toBeCloseTo(4 * 28 + 10);
    // Even pitch, never tighter than 1.4 × the font.
    const pitch = r.lines.slice(1).map((l, i) => l.top - r.lines[i].top);
    for (const p of pitch) {
      expect(p).toBeCloseTo(pitch[0]);
      expect(p).toBeGreaterThanOrEqual(r.fontSize * 1.4 - 1e-6);
    }
  });

  it('enlarges a group member no further than the size the group shares', () => {
    const r = flowLayout('あ'.repeat(60), {
      width: 400,
      height: 132,
      rows: rows(5),
      align: 'left',
      maxFont: 16,
      fillMax: 16,
      measure
    });
    expect(r.fontSize).toBe(16);
    expect(r.lines.map((l) => l.text).join('')).toBe('あ'.repeat(60));
  });

  it('does not spread a much shorter translation further than 2.5 × the font', () => {
    // 20 chars at 22.5 px take 2 lines; spreading them over 5 rows would
    // leave 112 px between them.
    const r = flowLayout('あ'.repeat(20), {
      width: 400,
      height: 132,
      rows: rows(5),
      align: 'left',
      maxFont: 18,
      measure
    });
    expect(r.fontSize).toBe(22.5);
    expect(r.lines.length).toBe(2);
    expect(centre(r.lines[0])).toBeCloseTo(10);
    expect(r.lines[1].top - r.lines[0].top).toBeCloseTo(56.25);
  });

  it('keeps a filled paragraph beside a picture clear of it and running to the last row', () => {
    // 10 rows: 6 beside a picture from x = 200, 4 full width below it
    // (the article with a floated picture). The translation needs fewer
    // lines than the source.
    const src = rows(10, 22, 16).map((row, i) => (i < 6 ? { ...row, width: 190, limit: 200 } : row));
    const r = flowLayout('あ'.repeat(130), {
      width: 400,
      height: 9 * 22 + 16,
      rows: src,
      align: 'left',
      maxFont: 14,
      measure
    });
    expect(r.overflow).toBe(false);
    expect(r.lines.map((l) => l.text).join('')).toBe('あ'.repeat(130));
    expect(centre(r.lines[r.lines.length - 1])).toBeCloseTo(9 * 22 + 8);
    for (const l of r.lines) {
      // Lines whose text reaches up to the picture's rows end at the picture.
      if (centre(l) - r.fontSize * 0.6 < 5 * 22 + 16 + 3) expect(l.textWidth).toBeLessThanOrEqual(200.01);
    }
  });

  it('ends an indented line overlapping a picture row at the picture', () => {
    // 3 indented full-width rows, then 5 rows beside a picture at x = 200.
    const src = rows(8, 22, 16).map((row, i) =>
      i < 3 ? { ...row, left: 40, width: 360 } : { ...row, width: 190, limit: 200 }
    );
    const r = flowLayout('あ'.repeat(85), {
      width: 400,
      height: 7 * 22 + 16,
      rows: src,
      align: 'left',
      maxFont: 14,
      measure
    });
    for (const l of r.lines) {
      if (centre(l) + r.fontSize * 0.6 > 3 * 22 - 3) expect(l.left + l.textWidth).toBeLessThanOrEqual(200.01);
    }
  });

  it('puts the last line on the last row when rows differ in width', () => {
    // 2 full-width rows, then 8 rows beside a picture at x = 200.
    const src = rows(10, 22, 16).map((row, i) => (i < 2 ? row : { ...row, width: 190, limit: 200 }));
    const r = flowLayout('あ'.repeat(111), {
      width: 400,
      height: 9 * 22 + 16,
      rows: src,
      align: 'left',
      maxFont: 14,
      measure
    });
    expect(r.lines.map((l) => l.text).join('')).toBe('あ'.repeat(111));
    expect(centre(r.lines[r.lines.length - 1])).toBeCloseTo(9 * 22 + 8);
  });

  it('lays out a long paragraph quickly', () => {
    const r0 = performance.now();
    flowLayout('あ'.repeat(2700), {
      width: 400,
      height: 99 * 22 + 16,
      rows: rows(100, 22, 16),
      align: 'left',
      maxFont: 14,
      measure
    });
    expect(performance.now() - r0).toBeLessThan(300);
  });

  it('tries more lines before settling for a short layout', () => {
    // 2 rows beside a picture at x = 120, then 6 full-width rows.
    const src = rows(8, 22, 16).map((row, i) => (i < 2 ? { ...row, width: 110, limit: 120 } : row));
    const r = flowLayout('あ'.repeat(58), {
      width: 400,
      height: 7 * 22 + 16,
      rows: src,
      align: 'left',
      maxFont: 14,
      measure
    });
    expect(r.lines.map((l) => l.text).join('')).toBe('あ'.repeat(58));
    expect(centre(r.lines[r.lines.length - 1])).toBeCloseTo(7 * 22 + 8);
  });

  it('does not enlarge a character past a narrow row beside a picture', () => {
    // The first row leaves 16 px before a picture.
    const src = rows(8, 22, 16).map((row, i) => (i === 0 ? { ...row, width: 16, limit: 16 } : row));
    const r = flowLayout('あ'.repeat(70), {
      width: 400,
      height: 7 * 22 + 16,
      rows: src,
      align: 'left',
      maxFont: 14,
      measure
    });
    expect(r.lines.every((l) => l.textWidth <= l.width + 0.01)).toBe(true);
  });
});

describe('flowColumns', () => {
  // Three source columns 20 px wide, right to left, 200 px long, at a
  // 30 px pitch, in a box 80 x 200.
  const cols = [50, 20, -10].map((left) => ({ left: left + 10, top: 0, width: 20, height: 200 }));

  it('runs the text down the source columns, right to left', () => {
    const text = '吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。';
    const r = flowColumns(text, { width: 80, height: 200, rows: cols, align: 'left', maxFont: 18, measure });
    expect(r.vertical).toBe(true);
    expect(r.overflow).toBe(false);
    expect(r.lines.map((l) => l.text).join('')).toBe(text);
    // Each line sits on a column: same left edge and width, from the top.
    r.lines.forEach((l, i) => {
      expect(l.left).toBeCloseTo(cols[i].left);
      expect(l.width).toBeCloseTo(cols[i].width);
      expect(l.top).toBeCloseTo(0);
      expect(l.textWidth).toBeLessThanOrEqual(l.height + 0.01);
    });
  });

  it('shrinks the font when the text needs more room than the columns', () => {
    const text = '庆历四年春，滕子京谪守巴陵郡。越明年，政通人和，百废具兴。乃重修岳阳楼，增其旧制。';
    const r = flowColumns(text, { width: 80, height: 200, rows: cols, align: 'left', maxFont: 18, measure });
    expect(r.fontSize).toBeLessThan(18);
    expect(r.lines.map((l) => l.text).join('')).toBe(text);
  });
});

describe('flowColumns overflow', () => {
  it('keeps no column left of the box when the text does not fit', () => {
    const r = flowColumns('漢'.repeat(200), {
      width: 24,
      height: 44,
      rows: [{ left: 2, top: 2, width: 20, height: 40 }],
      align: 'left',
      maxFont: 18,
      measure
    });
    expect(r.lines.length).toBeGreaterThan(0);
    expect(r.lines.every((l) => l.left >= -l.width / 2)).toBe(true);
  });
});

describe('writesVertically', () => {
  it('is true for Japanese and Chinese, false for other scripts', () => {
    expect(writesVertically('ありがとう。君のおかげだ')).toBe(true);
    expect(writesVertically('谢谢你。')).toBe(true);
    expect(writesVertically('2026年11月29日')).toBe(true);
    expect(writesVertically('Thank you. You saved the village')).toBe(false);
    expect(writesVertically('고마워요')).toBe(false);
    expect(writesVertically('')).toBe(false);
  });
});

describe('wordCap', () => {
  it('is the font at which the longest word fits', () => {
    // "traveler" = 8 × 0.5 em.
    expect(wordCap('Wait, traveler', 40, measure)).toBe(10);
    expect(wordCap('', 40, measure)).toBe(Infinity);
  });
});
