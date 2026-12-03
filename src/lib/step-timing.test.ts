import { describe, expect, it } from 'vitest';
import { stepMs, stepRows } from './step-timing';

const none = { capture_ms: null, ocr_ms: null, decode_ms: null, translate_ms: null };

describe('step timing rows', () => {
  it('lists the steps taken in processing order with their share of the total', () => {
    const r = stepRows({ ...none, translate_ms: 600, capture_ms: 100, ocr_ms: 300 });
    expect(r?.total).toBe(1000);
    expect(r?.rows).toEqual([
      { kind: 'capture', ms: 100, share: 0.1 },
      { kind: 'ocr', ms: 300, share: 0.3 },
      { kind: 'translate', ms: 600, share: 0.6 }
    ]);
  });

  it('leaves out steps not taken, and rows without any', () => {
    expect(stepRows({ ...none, translate_ms: 250 })?.rows.map((s) => s.kind)).toEqual(['translate']);
    expect(stepRows({ ...none, decode_ms: 3 })?.rows.map((s) => s.kind)).toEqual(['decode']);
    expect(stepRows(none)).toBeNull();
    expect(stepRows(null)).toBeNull();
    expect(stepRows(undefined)).toBeNull();
  });

  it('keeps zero-length steps without dividing by zero', () => {
    expect(stepRows({ ...none, ocr_ms: 0 })).toEqual({ rows: [{ kind: 'ocr', ms: 0, share: 0 }], total: 0 });
  });

  it('formats whole milliseconds with digit grouping', () => {
    expect(stepMs(12.4)).toBe('12 ms');
    expect(stepMs(12345)).toBe('12,345 ms');
  });
});
