import { describe, expect, it } from 'vitest';
import { buildLines, contextTail, fontStyleOf, isComplete, renderScale, uprightTurn, usableLines, type TextPiece } from './pdf-lines';

const piece = (text: string, x: number, y: number, width: number, extra: Partial<TextPiece> = {}): TextPiece => ({
  text,
  x,
  y,
  width,
  size: 20,
  angle: 0,
  ...extra
});

describe('buildLines', () => {
  it('keeps the pieces of a joined line for splitting at table rules', () => {
    const bold = { weight: 700, italic: false };
    const r = buildLines([
      piece('rw', 10, 100, 20, { font: bold }),
      piece('13', 50, 100, 20, { font: { weight: null, italic: null } }),
      piece('Register', 90, 100, 80)
    ]);
    expect(r.lines[0].text).toBe('rw 13 Register');
    // 片ごとの書式：表のセルへの分割後の書式の判定用。判定不可の項目は省略。
    expect(r.lines[0].parts).toEqual([
      { text: 'rw', x: 10, w: 20, size: 20, weight: 700, italic: false },
      { text: ' 13', x: 50, w: 20, size: 20 },
      { text: ' Register', x: 90, w: 80, size: 20 }
    ]);
    expect(buildLines([piece('alone', 10, 100, 50)]).lines[0].parts).toBeUndefined();
  });

  it('joins pieces on one baseline and adds the space a gap stands for', () => {
    const r = buildLines([piece('Hello', 10, 100, 50), piece('world', 70, 100, 50)]);
    expect(r.lines).toHaveLength(1);
    expect(r.lines[0].text).toBe('Hello world');
    const [x, y, w, h] = r.lines[0].bbox;
    expect(x).toBe(10);
    expect(w).toBe(110);
    expect(y).toBeCloseTo(100 - 20 * 0.88);
    expect(h).toBeCloseTo(20 * (0.88 + 0.24));
    expect(r.chars).toBe(10);
  });

  it('adds no space between Japanese pieces or touching pieces', () => {
    expect(buildLines([piece('日本語の', 0, 50, 80), piece('文章', 86, 50, 40)]).lines[0].text).toBe('日本語の文章');
    expect(buildLines([piece('Hel', 0, 50, 30), piece('lo', 30, 50, 20)]).lines[0].text).toBe('Hello');
  });

  it('starts a new line on a new baseline, an end of line or a far column', () => {
    const r = buildLines([
      piece('first', 0, 50, 50),
      piece('second', 0, 80, 60),
      piece('end', 70, 80, 30, { eol: true }),
      piece('next', 110, 80, 40),
      piece('column', 400, 80, 60)
    ]);
    expect(r.lines.map((l) => l.text)).toEqual(['first', 'second end', 'next', 'column']);
  });

  it('keeps superscripts and subscripts in their line', () => {
    const r = buildLines([
      piece('Mozilla', 0, 100, 70),
      piece('*', 71, 92, 6, { size: 12 }),
      piece('H', 90, 100, 15),
      piece('2', 105, 104, 6, { size: 12 }),
      piece('O', 111, 100, 15)
    ]);
    expect(r.lines.map((l) => l.text)).toEqual(['Mozilla* H2O']);
  });

  it('closes a line on an empty end-of-line piece', () => {
    const r = buildLines([piece('a', 0, 50, 10), piece('', 0, 0, 0, { eol: true }), piece('b', 12, 50, 10)]);
    expect(r.lines.map((l) => l.text)).toEqual(['a', 'b']);
  });

  it('counts vertical and rotated text apart and skips broken pieces', () => {
    const r = buildLines([
      piece('縦書き', 0, 0, 60, { vertical: true }),
      piece('rotated', 0, 0, 60, { angle: Math.PI / 2 }),
      piece('nan', NaN, 0, 10),
      piece('zero', 0, 0, 10, { size: 0 }),
      piece('ok', 0, 40, 20)
    ]);
    expect(r.lines.map((l) => l.text)).toEqual(['ok']);
    expect(r.otherChars).toBe(3 + 7);
  });

  it('counts unreadable characters', () => {
    expect(buildLines([piece('\ue001\ue002ab\ufffd', 0, 40, 50)]).badChars).toBe(3);
  });
});

describe('usableLines', () => {
  it('keeps a readable horizontal text layer', () => {
    const page = buildLines([piece('Readable text', 0, 40, 120)]);
    expect(usableLines(page)).toEqual(page.lines);
  });

  it('falls back to OCR for no text, garbled text or mostly vertical text', () => {
    expect(usableLines(buildLines([]))).toEqual([]);
    expect(usableLines(buildLines([piece('\ue001\ue002\ue003abc', 0, 40, 50)]))).toEqual([]);
    expect(
      usableLines(buildLines([piece('縦書きの本文です', 0, 0, 60, { vertical: true }), piece('p. 1', 0, 40, 30)]))
    ).toEqual([]);
  });
});

describe('renderScale', () => {
  it('fits the longest side and stays within bounds', () => {
    expect(renderScale(595, 842)).toBeCloseTo(2000 / 842);
    expect(renderScale(100, 100)).toBe(4);
    expect(renderScale(10000, 5000)).toBe(0.5);
    expect(renderScale(0, 0)).toBe(1);
  });
});

describe('contextTail', () => {
  it('takes translated blocks from the end, oldest first, within the limit', () => {
    const blocks = [
      { source: 'a'.repeat(50), translation: 'A' },
      { source: 'same', translation: 'same', same_language: true },
      { source: 'b'.repeat(50), translation: 'B' },
      { source: 'pending', translation: null },
      { source: 'c'.repeat(50), translation: 'C' }
    ];
    expect(contextTail(blocks, 120)).toEqual([
      ['b'.repeat(50), 'B'],
      ['c'.repeat(50), 'C']
    ]);
    expect(contextTail(blocks).map((p) => p[1])).toEqual(['A', 'B', 'C']);
  });

  it('keeps at least the last block even when it is long', () => {
    expect(contextTail([{ source: 'x'.repeat(5000), translation: 'X' }], 100)).toHaveLength(1);
  });
});

describe('isComplete', () => {
  it('needs every block translated or kept as the same language', () => {
    expect(isComplete({ blocks: [{ translation: 'A' }, { translation: null, same_language: true }] })).toBe(true);
    expect(isComplete({ blocks: [] })).toBe(true);
    expect(isComplete({ blocks: [{ translation: 'A' }, { translation: null }] })).toBe(false);
    expect(isComplete({ blocks: [{}] })).toBe(false);
  });
});

describe('uprightTurn', () => {
  const long = 'RA1/AN1/CPS1/C12IN1-';
  it('turns a page whose text mostly reads bottom to top a quarter clockwise', () => {
    const r = uprightTurn([
      piece('PIC16F/LF1826/27', 0, 0, 100),
      piece(long, 0, 0, 100, { angle: -Math.PI / 2 }),
      piece(long, 0, 0, 100, { angle: -Math.PI / 2 })
    ]);
    expect(r).toBe(90);
  });
  it('turns top to bottom text three quarters and upside-down text half', () => {
    expect(uprightTurn([piece(long, 0, 0, 100, { angle: Math.PI / 2 })])).toBe(270);
    expect(uprightTurn([piece(long, 0, 0, 100, { angle: Math.PI })])).toBe(180);
  });
  it('keeps pages that are mostly level, sparse, slanted or vertical-font', () => {
    expect(uprightTurn([piece(long, 0, 0, 100), piece(long, 0, 0, 100, { angle: -Math.PI / 2 })])).toBe(0);
    expect(uprightTurn([piece('Fig. 1', 0, 0, 100, { angle: -Math.PI / 2 })])).toBe(0);
    expect(uprightTurn([piece(long, 0, 0, 100, { angle: -Math.PI / 4 })])).toBe(0);
    expect(uprightTurn([piece('縦書きの本文の文字列が二十字以上ある段落の例', 0, 0, 100, { angle: -Math.PI / 2, vertical: true })])).toBe(0);
  });
});

describe('fontStyleOf', () => {
  it('reads the weight and slant from the font name', () => {
    expect(fontStyleOf('AAAAAA+LiberationSans')).toEqual({ weight: 400, italic: false });
    expect(fontStyleOf('BAAAAA+LiberationSans-Bold')).toEqual({ weight: 700, italic: false });
    expect(fontStyleOf('CAAAAA+LiberationSans-Italic')).toEqual({ weight: 400, italic: true });
    expect(fontStyleOf('Times-BoldItalic')).toEqual({ weight: 700, italic: true });
    expect(fontStyleOf('MinionPro-SemiboldIt')).toEqual({ weight: 600, italic: true });
    expect(fontStyleOf('NotoSansJP-Black')).toEqual({ weight: 900, italic: false });
    expect(fontStyleOf('Roboto-Light')).toEqual({ weight: 300, italic: false });
  });
  it('reads TeX font names', () => {
    expect(fontStyleOf('CMBX12')).toEqual({ weight: 700, italic: false });
    expect(fontStyleOf('CMTI10')).toEqual({ weight: 400, italic: true });
    expect(fontStyleOf('CMR10')).toEqual({ weight: 400, italic: false });
  });
  it('leaves names without style information to the image estimate', () => {
    expect(fontStyleOf('F1')).toEqual({ weight: null, italic: null });
    expect(fontStyleOf('Type3')).toEqual({ weight: null, italic: null });
    expect(fontStyleOf(undefined)).toEqual({ weight: null, italic: null });
  });
});

describe('buildLines fonts', () => {
  const piece = (text: string, x: number, font?: { weight: number | null; italic: boolean | null }, size = 10) => ({
    text,
    x,
    y: 100,
    width: text.length * 5,
    size,
    angle: 0,
    font
  });
  it('gives each line its font size and the font of most of its letters', () => {
    const { lines } = buildLines([
      piece('Mostly bold words', 0, { weight: 700, italic: false }),
      piece('x', 90, { weight: 400, italic: true })
    ]);
    expect(lines[0]).toMatchObject({ size: 10, weight: 700, italic: false });
  });
  it('leaves out small pieces measured against the finished line, whatever their order', () => {
    const { lines } = buildLines([
      piece('123', 0, { weight: 700, italic: false }, 7),
      piece('x', 20, { weight: 400, italic: true })
    ]);
    expect(lines).toHaveLength(1);
    expect(lines[0]).toMatchObject({ size: 10, weight: 400, italic: true });
  });
  it('counts pieces without a font name as unknown', () => {
    const { lines } = buildLines([piece('*', 0, { weight: 700, italic: true }), piece('long body text', 10)]);
    expect(lines[0].weight).toBeUndefined();
    expect(lines[0].italic).toBeUndefined();
  });
  it('omits what the font name does not tell', () => {
    const { lines } = buildLines([piece('Unknown font', 0, { weight: null, italic: null })]);
    expect(lines[0].size).toBe(10);
    expect(lines[0].weight).toBeUndefined();
    expect(lines[0].italic).toBeUndefined();
  });
});
