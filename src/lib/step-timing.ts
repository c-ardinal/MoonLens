// 履歴詳細の処理時間の内訳（開発者機能）。翻訳 1 回の工程別の所要時間。
import type { StepTiming } from './ipc';

/** 工程の種別：撮影・文字認識・QR 解析・翻訳（処理順）。 */
export type StepKind = 'capture' | 'ocr' | 'decode' | 'translate';

/** 表示行：工程と所要時間（ms）、合計に対する割合（0〜1）。 */
export interface StepRow {
  kind: StepKind;
  ms: number;
  share: number;
}

const ORDER: [StepKind, keyof StepTiming][] = [
  ['capture', 'capture_ms'],
  ['ocr', 'ocr_ms'],
  ['decode', 'decode_ms'],
  ['translate', 'translate_ms']
];

/** 経由した工程の行（処理順）と合計。全工程が未記録の場合は null。 */
export function stepRows(timing: StepTiming | null | undefined): { rows: StepRow[]; total: number } | null {
  if (!timing) return null;
  const steps = ORDER.flatMap(([kind, key]) => {
    const ms = timing[key];
    return ms == null ? [] : [{ kind, ms }];
  });
  if (steps.length === 0) return null;
  const total = steps.reduce((n, s) => n + s.ms, 0);
  return { rows: steps.map((s) => ({ ...s, share: total > 0 ? s.ms / total : 0 })), total };
}

/** 所要時間の表記：整数の ms、3 桁区切り。 */
export const stepMs = (ms: number) => `${Math.round(ms).toLocaleString('en-US')} ms`;
