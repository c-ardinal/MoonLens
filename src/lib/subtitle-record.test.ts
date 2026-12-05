import { describe, expect, it } from 'vitest';
import type { SubtitleLine } from './ipc';
import { durationLabel, timeLabel } from './subtitle-record';

const line = (seq: number, start_ms: number, end_ms: number, original: string, translated = ''): SubtitleLine => ({
  seq,
  start_ms,
  end_ms,
  original,
  translated
});

describe('timeLabel / durationLabel', () => {
  it('formats M:SS and H:MM:SS', () => {
    expect(timeLabel(0)).toBe('0:00');
    expect(timeLabel(59_999)).toBe('0:59');
    expect(timeLabel(61_000)).toBe('1:01');
    expect(timeLabel(3_600_000)).toBe('1:00:00');
    expect(timeLabel(3_725_000)).toBe('1:02:05');
    expect(timeLabel(-5)).toBe('0:00');
  });
  it('uses the latest end time as duration', () => {
    expect(durationLabel([line(0, 0, 4000, 'a'), line(1, 4000, 125_000, 'b')])).toBe('2:05');
    expect(durationLabel([])).toBe('0:00');
  });
});
