import { describe, expect, it } from 'vitest';
import { flowPlan, paintsBlock, placeWithCap, rowsOf } from './block-flow';
import { flowLayout } from './flow-layout';
import { textLook } from './lens-overlay';
import type { LensBlock } from './ipc';

const block = (over: Partial<LensBlock> = {}): LensBlock => ({
  bbox: [10, 20, 100, 40],
  line_height: 16,
  source: 'src',
  translation: 'tr',
  colors: null,
  ...over
});
const measure = (t: string) => t.length * 0.5;

describe('paintsBlock', () => {
  it('paints translated blocks, and untranslated ones only while translating', () => {
    expect(paintsBlock(block(), false)).toBe(true);
    expect(paintsBlock(block({ translation: null }), true)).toBe(true);
    expect(paintsBlock(block({ translation: null }), false)).toBe(false);
  });
  it('leaves out blocks in the target language and blocks without an area', () => {
    expect(paintsBlock(block({ same_language: true }), true)).toBe(false);
    expect(paintsBlock(block({ bbox: [0, 0, 0, 10] }), true)).toBe(false);
    expect(paintsBlock(block({ bbox: [0, 0, 10, 0] }), true)).toBe(false);
  });
});

describe('rowsOf', () => {
  it('places the source rows in the padded box at the drawing scale', () => {
    const b = block({ lines: [[10, 20, 80, 20], [10, 40, 100, 20]], row_limits: [90] });
    expect(rowsOf(b, 2, 2)).toEqual([
      { left: 2, top: 2, width: 40, height: 10, limit: 42 },
      { left: 2, top: 12, width: 50, height: 10 }
    ]);
  });
});

describe('flowPlan', () => {
  it('lays a horizontal block out over its rows with the look and room given', () => {
    const b = block({ lines: [[10, 20, 100, 40]] });
    const look = textLook(b, 1);
    const plan = flowPlan({ block: b, text: 'hello', scale: 1, look, measure, grow: 30 });
    expect(plan.flow).toBe(flowLayout);
    expect(plan.options).toMatchObject({ width: 104, height: 44, align: 'left', grow: 30, maxFont: look.maxFont });
    expect(plan.options.rows).toHaveLength(1);
  });
  it('writes across the centre of a vertical block when the text is not Japanese or Chinese', () => {
    const b = block({ vertical: true, lines: [[10, 20, 20, 40]] });
    const plan = flowPlan({ block: b, text: 'hello', scale: 1, look: textLook(b, 1), measure, grow: 30 });
    expect(plan.options).toMatchObject({ rows: [], align: 'center', grow: 0 });
  });
});

describe('placeWithCap', () => {
  it('lays the text out again only under a smaller shared size', () => {
    const b = block({ lines: [[10, 20, 100, 40]] });
    const plan = flowPlan({ block: b, text: 'hi', scale: 1, look: textLook(b, 1), measure, grow: 0 });
    const fit = plan.flow('hi', plan.options);
    expect(placeWithCap('hi', plan, fit, undefined)).toBe(fit);
    expect(placeWithCap('hi', plan, fit, fit.fontSize + 1)).toBe(fit);
    expect(placeWithCap('hi', plan, fit, fit.fontSize - 4).fontSize).toBeLessThanOrEqual(fit.fontSize - 4);
  });
});
