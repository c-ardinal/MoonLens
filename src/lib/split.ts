/**
 * 左右分割の境界：比率の計算（Svelte・IPC へ非依存）。比率＝左側の幅 ÷（全体の幅 − 境界の幅）。
 */
import type { Settings } from './ipc';

/** 比率の範囲（本体側 `FileSplit::MIN`・`MAX` と同値）。 */
export const SPLIT_MIN = 0.2;
export const SPLIT_MAX = 0.8;
/** キー操作の 1 回の変化量（Shift 併用時は `SPLIT_STEP_LARGE`）。 */
export const SPLIT_STEP = 0.02;
export const SPLIT_STEP_LARGE = 0.1;

/** 範囲内へ補正（2 桁へ丸め）。非数は `fallback`。 */
export function clampSplit(ratio: number, fallback = 0.5): number {
  if (!Number.isFinite(ratio)) return fallback;
  return Math.round(Math.min(SPLIT_MAX, Math.max(SPLIT_MIN, ratio)) * 100) / 100;
}

/** 比率の可動範囲（左右の最小幅の確保を反映）。 */
export type SplitRange = { lo: number; hi: number };
export const FULL_RANGE: SplitRange = { lo: SPLIT_MIN, hi: SPLIT_MAX };

/**
 * 左右の最小幅（px）を確保する比率の範囲（2 桁、内側へ丸め）。`width`：分割領域の幅、`handle`：境界の幅。
 * 最小幅の確保が不可能な狭い幅は比率の範囲のみ。
 */
export function splitRange(width: number, handle: number, minStart = 0, minEnd = 0): SplitRange {
  const room = width - handle;
  if (room <= 0) return FULL_RANGE;
  const lo = Math.ceil(Math.max(SPLIT_MIN, minStart / room) * 100 - 1e-9) / 100;
  const hi = Math.floor(Math.min(SPLIT_MAX, 1 - minEnd / room) * 100 + 1e-9) / 100;
  return lo <= hi ? { lo, hi } : FULL_RANGE;
}

const within = (r: number, { lo, hi }: SplitRange) => Math.min(hi, Math.max(lo, r));

/**
 * ポインター位置の比率。境界の中心をポインターへ合わせ、左右の最小幅（px）を確保。
 * `left`・`width`：分割領域の左端・幅、`handle`：境界の幅。
 */
export function splitAt(
  x: number,
  box: { left: number; width: number },
  handle: number,
  minStart = 0,
  minEnd = 0
): number {
  const room = box.width - handle;
  if (room <= 0) return 0.5;
  return clampSplit(within((x - box.left - handle / 2) / room, splitRange(box.width, handle, minStart, minEnd)));
}

/**
 * キー操作による比率の変更（表示上の比率＝範囲内へ補正した値が起点）。対象外のキーは `null`。
 */
export function splitByKey(ratio: number, key: string, large = false, range: SplitRange = FULL_RANGE): number | null {
  const step = large ? SPLIT_STEP_LARGE : SPLIT_STEP;
  const from = within(ratio, range);
  switch (key) {
    case 'ArrowLeft':
      return clampSplit(within(from - step, range));
    case 'ArrowRight':
      return clampSplit(within(from + step, range));
    case 'Home':
      return range.lo;
    case 'End':
      return range.hi;
    default:
      return null;
  }
}

/** ファイル翻訳の種類（比率の保存単位）。 */
export type FileSplitKind = 'image' | 'pdf' | 'video' | 'audio';
export const FILE_SPLIT_KINDS: readonly FileSplitKind[] = ['image', 'pdf', 'video', 'audio'];

/** 既定の比率（本体側 `FileSplit::default`・`default.toml` と同値）。 */
export const FILE_SPLIT_DEFAULTS: Readonly<Record<FileSplitKind, number>> = {
  image: 0.6,
  pdf: 0.6,
  video: 0.66,
  audio: 0.66
};

/** 設定値（`appearance.file_split`）から全種類の比率を取得。欠落・不正値は既定値。 */
export function readFileSplit(s: Settings | null | undefined): Record<FileSplitKind, number> {
  const raw = s?.appearance?.file_split;
  const out = { ...FILE_SPLIT_DEFAULTS };
  for (const k of FILE_SPLIT_KINDS) {
    const v = raw?.[k];
    if (typeof v === 'number') out[k] = clampSplit(v, FILE_SPLIT_DEFAULTS[k]);
  }
  return out;
}

/** 音声ファイルの拡張子（ファイル選択の対象のうち映像の無い形式）。 */
const AUDIO_EXT = /\.(mp3|m4a|aac|wav|flac|oga|aiff?|caf)$/i;

/**
 * 動画・音声の種類。音声の拡張子は音声（カバー画像付きを含む）、以外は映像の有無
 * （`hasVideo`：再生画面の読込後に判明、読込前は `null`＝動画扱い）。
 */
export function mediaSplitKind(name: string, hasVideo: boolean | null): 'video' | 'audio' {
  if (AUDIO_EXT.test(name.trim())) return 'audio';
  return hasVideo === false ? 'audio' : 'video';
}
