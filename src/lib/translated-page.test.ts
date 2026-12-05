import { describe, expect, it } from 'vitest';
import type { CaptureFlowResult, LensBlock } from './ipc';
import { pageLayout } from './translated-page';

const block = (over: Partial<LensBlock>): LensBlock => ({
  bbox: [100, 100, 200, 20],
  line_height: 20,
  source: 'Hello',
  translation: 'こんにちは',
  colors: { background: [255, 255, 255], foreground: [0, 0, 0] },
  lines: [[100, 100, 200, 20]],
  ...over
});
const result = (blocks: LensBlock[]): CaptureFlowResult =>
  ({ blocks, image_size: [1000, 800] }) as unknown as CaptureFlowResult;
const measure = () => (t: string) => t.length * 0.6;

describe('pageLayout', () => {
  it('places translated blocks in the image pixels, padded like the overlay', () => {
    const [l] = pageLayout(result([block({})]), 1, measure);
    expect(l.rect).toEqual({ left: 98, top: 98, width: 204, height: 24 });
    expect(l.paint.background).toBe('rgb(255, 255, 255)');
    expect(l.layout.lines.map((x) => x.text).join('')).toBe('こんにちは');
  });

  it('scales to a smaller canvas', () => {
    const [l] = pageLayout(result([block({})]), 2, measure);
    expect(l.rect).toEqual({ left: 48, top: 48, width: 104, height: 14 });
  });

  it('leaves out untranslated, same-language and empty blocks', () => {
    const ls = pageLayout(
      result([
        block({ translation: null }),
        block({ same_language: true }),
        block({ translation: '  ' }),
        block({ bbox: [0, 0, 0, 0] }),
        block({ translation: '訳' })
      ]),
      1,
      measure
    );
    expect(ls).toHaveLength(1);
    expect(ls[0].layout.lines[0].text).toBe('訳');
  });

  it('gives a label group one font size', () => {
    const ls = pageLayout(
      result([
        block({ bbox: [0, 0, 100, 20], lines: [[0, 0, 100, 20]], translation: 'ab', size_group: 1 }),
        block({ bbox: [0, 100, 100, 20], lines: [[0, 100, 100, 20]], translation: 'abcdefghijkl', size_group: 1 })
      ]),
      1,
      measure
    );
    expect(ls[0].layout.fontSize).toBe(ls[1].layout.fontSize);
  });

  it('centres a horizontal translation of a vertical source', () => {
    const [l] = pageLayout(result([block({ vertical: true, translation: 'Hello' })]), 1, measure);
    expect(l.align).toBe('center');
  });
});
