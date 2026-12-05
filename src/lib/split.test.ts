import { describe, expect, it } from 'vitest';
import {
  FILE_SPLIT_DEFAULTS,
  SPLIT_MAX,
  SPLIT_MIN,
  clampSplit,
  mediaSplitKind,
  readFileSplit,
  splitAt,
  splitByKey,
  splitRange
} from './split';

describe('clampSplit', () => {
  it('keeps the range and rounds to two decimals', () => {
    expect(clampSplit(0.4567)).toBe(0.46);
    expect(clampSplit(0)).toBe(SPLIT_MIN);
    expect(clampSplit(1)).toBe(SPLIT_MAX);
    expect(clampSplit(Number.NaN, 0.6)).toBe(0.6);
  });
});

describe('splitAt', () => {
  const box = { left: 100, width: 1016 };
  it('puts the handle centre under the pointer', () => {
    // 左側 600 px ＋ 境界 16 px の中心
    expect(splitAt(100 + 600 + 8, box, 16)).toBe(0.6);
  });
  it('is the same share at any width', () => {
    expect(splitAt(50 + 300 + 8, { left: 50, width: 516 }, 16)).toBe(0.6);
  });
  it('keeps the minimum widths', () => {
    // 右側の最小 256 px：比率の上限 = 1 - 256 / 1000
    expect(splitAt(1100, box, 16, 0, 256)).toBe(0.74);
    expect(splitAt(100, box, 16, 300, 0)).toBe(0.3);
  });
  it('falls back to the share range when the minimums cannot both fit', () => {
    expect(splitAt(1100, { left: 100, width: 316 }, 16, 200, 200)).toBe(SPLIT_MAX);
  });
});

describe('splitByKey', () => {
  it('moves by a step, Shift by a large step', () => {
    expect(splitByKey(0.6, 'ArrowLeft')).toBe(0.58);
    expect(splitByKey(0.6, 'ArrowRight', true)).toBe(0.7);
    expect(splitByKey(0.6, 'Home')).toBe(SPLIT_MIN);
    expect(splitByKey(0.6, 'End')).toBe(SPLIT_MAX);
    expect(splitByKey(0.79, 'ArrowRight')).toBe(SPLIT_MAX);
    expect(splitByKey(0.6, 'Enter')).toBeNull();
  });
});

describe('splitRange', () => {
  it('rounds inwards so both minimum widths stay', () => {
    // 領域 1000 px（境界除く）、左 456 px・右 256 px
    expect(splitRange(1016, 16, 456, 256)).toEqual({ lo: 0.46, hi: 0.74 });
  });
  it('falls back to the share range when the minimums cannot both fit', () => {
    expect(splitRange(316, 16, 200, 200)).toEqual({ lo: SPLIT_MIN, hi: SPLIT_MAX });
  });
});

describe('splitByKey within a range', () => {
  const range = { lo: 0.5, hi: 0.7 };
  it('starts from the shown position and keeps the range', () => {
    // 保存値 0.2 でも表示は 0.5：→ で即時に 0.52
    expect(splitByKey(0.2, 'ArrowRight', false, range)).toBe(0.52);
    expect(splitByKey(0.2, 'ArrowLeft', false, range)).toBe(0.5);
    expect(splitByKey(0.6, 'Home', false, range)).toBe(0.5);
    expect(splitByKey(0.6, 'End', false, range)).toBe(0.7);
    expect(splitByKey(0.69, 'ArrowRight', true, range)).toBe(0.7);
  });
});

describe('readFileSplit', () => {
  it('reads each kind and falls back to the defaults', () => {
    expect(readFileSplit({})).toEqual(FILE_SPLIT_DEFAULTS);
    expect(readFileSplit({ appearance: { file_split: { pdf: 0.3, video: 'x', audio: 2 } } })).toEqual({
      ...FILE_SPLIT_DEFAULTS,
      pdf: 0.3,
      audio: SPLIT_MAX
    });
  });
});

describe('mediaSplitKind', () => {
  it('uses the audio extensions first, then whether there is a picture', () => {
    expect(mediaSplitKind('a.MP3', true)).toBe('audio');
    expect(mediaSplitKind('a.mp4', null)).toBe('video');
    expect(mediaSplitKind('a.webm', false)).toBe('audio');
    expect(mediaSplitKind('a.webm', true)).toBe('video');
  });
});
