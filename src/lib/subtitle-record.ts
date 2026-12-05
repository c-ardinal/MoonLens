/** 音声翻訳の記録：時刻表示。純粋関数のみ。 */
import type { SubtitleLine } from './ipc';

/** 経過時間の表示。1 時間未満は M:SS、以上は H:MM:SS。 */
export function timeLabel(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = String(total % 60).padStart(2, '0');
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${s}` : `${m}:${s}`;
}

/** 記録全体の長さ（最終行の終了時刻）。 */
export function durationLabel(lines: readonly SubtitleLine[]): string {
  return timeLabel(lines.reduce((max, l) => Math.max(max, l.end_ms), 0));
}
