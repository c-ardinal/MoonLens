import { describe, expect, it } from 'vitest';
import {
  IDLE,
  positionLabel,
  progressRatio,
  applyUpdate,
  type FileSubtitleCue,
  statusOf,
  type FileSubtitleStatus
} from './file-subtitle';

const running = (over: Partial<FileSubtitleStatus>): FileSubtitleStatus => ({
  ...IDLE,
  phase: 'running',
  ...over
});

describe('progressRatio', () => {
  it('is the share of the audio that is done', () => {
    expect(progressRatio(running({ duration_ms: 60_000, done_ms: 15_000 }))).toBe(0.25);
  });

  it('is unknown without a duration', () => {
    expect(progressRatio(running({ duration_ms: null, done_ms: 15_000 }))).toBeNull();
  });

  it('never passes 1 when the track is longer than the container says', () => {
    expect(progressRatio(running({ duration_ms: 60_000, done_ms: 61_000 }))).toBe(1);
  });

  it('is 1 once done, even without a duration', () => {
    expect(progressRatio({ ...IDLE, phase: 'done' })).toBe(1);
  });
});

describe('positionLabel', () => {
  it('shows the position and the length', () => {
    expect(positionLabel(running({ duration_ms: 3_723_000, done_ms: 754_000 }))).toBe('12:34 / 1:02:03');
  });

  it('shows the position alone without a duration', () => {
    expect(positionLabel(running({ done_ms: 754_000 }))).toBe('12:34');
  });
});

describe('applyUpdate', () => {
  const cue = (n: number): FileSubtitleCue => ({ start_ms: n * 1000, end_ms: n * 1000 + 900, original: `${n}`, translated: '' });
  const update = (cues: number, added: FileSubtitleCue | null) => ({ status: running({ cues }), cue: added });

  it('appends the subtitle the update carries', () => {
    const next = applyUpdate([cue(0)], update(2, cue(1)));
    expect(next).toEqual({ cues: [cue(0), cue(1)], reload: false });
  });

  it('keeps the subtitles on a progress update', () => {
    const cues = [cue(0)];
    expect(applyUpdate(cues, update(1, null))).toEqual({ cues, reload: false });
    expect(applyUpdate(cues, update(1, null)).cues).toBe(cues);
  });

  it('asks for all subtitles when some were missed', () => {
    expect(applyUpdate([], update(3, cue(2))).reload).toBe(true);
    expect(applyUpdate([cue(0)], update(3, null)).reload).toBe(true);
  });

  it('asks for all subtitles when a new file started', () => {
    expect(applyUpdate([cue(0), cue(1)], update(0, null)).reload).toBe(true);
  });
});

describe('statusOf', () => {
  const ended = { name: 'a.mp4', file: 1, phase: 'done' as const, cues: 3, error: null, duration_ms: 60_000, done_ms: 60_000 };
  const status = running({ name: 'b.mp4', file: 2, cues: 1, finished: [ended] });

  it('is the live status for the job file or none', () => {
    expect(statusOf(status, null)).toBe(status);
    expect(statusOf(status, 2)).toBe(status);
  });

  it('is the record of an ended file', () => {
    expect(statusOf(status, 1)).toMatchObject({ phase: 'done', name: 'a.mp4', file: 1, cues: 3, done_ms: 60_000 });
  });

  it('is the waiting state of a queued file', () => {
    const waiting = { ...status, queued: [{ file: 3, name: 'c.mp4' }] };
    expect(statusOf(waiting, 3)).toMatchObject({ phase: 'queued', name: 'c.mp4', file: 3, cues: 0, done_ms: 0 });
  });

  it('is null for a file no longer listed or before any job', () => {
    expect(statusOf(status, 9)).toBeNull();
    expect(statusOf(IDLE, null)).toBeNull();
  });
});
