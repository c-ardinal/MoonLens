import { describe, expect, it } from 'vitest';
import { offsetsOf, visibleRange } from './virtual-list';

describe('virtual list', () => {
  const offsets = offsetsOf([10, 20, 30, 40]);
  it('stacks rows', () => {
    expect(offsets).toEqual([0, 10, 30, 60, 100]);
  });
  it('picks the rows overlapping the window', () => {
    expect(visibleRange(offsets, 0, 15)).toEqual({ start: 0, end: 2 });
    expect(visibleRange(offsets, 31, 59)).toEqual({ start: 2, end: 3 });
    expect(visibleRange(offsets, -500, 5)).toEqual({ start: 0, end: 1 });
    expect(visibleRange(offsets, 95, 500)).toEqual({ start: 3, end: 4 });
    expect(visibleRange(offsets, 500, 900)).toEqual({ start: 3, end: 4 });
    expect(visibleRange(offsetsOf([]), 0, 100)).toEqual({ start: 0, end: 0 });
  });
});
