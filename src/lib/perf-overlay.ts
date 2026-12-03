// 性能表示（設定 › 開発者）の表示内容。メインウィンドウ左下へ常時表示。
import type { PerfSample } from './ipc';
import { formatBytes } from './model-setup';

/** 更新間隔（ミリ秒）。 */
export const PERF_INTERVAL_MS = 1000;

/** 行の種別：本体・モデル・WebView・GPU。 */
export type PerfRowKind = 'app' | 'model' | 'webview' | 'gpu';

/** 表示行：負荷（％、該当なしは null）と容量。 */
export interface PerfRow {
  kind: PerfRowKind;
  load: number | null;
  bytes: number;
}

/** 容量表記（0 は 0 MB）。 */
export const perfBytes = (n: number) => (n > 0 ? formatBytes(n) : '0 MB');

/** 負荷表記：整数の％。 */
export const perfPercent = (n: number) => `${Math.round(Math.min(100, Math.max(0, n)))}%`;

/**
 * 表示行への変換。列：負荷・容量。
 * 本体の負荷＝本体プロセスの CPU 負荷。GPU 行は OS の非対応時（値なし）は省略。
 */
export function perfRows(s: PerfSample): PerfRow[] {
  const rows: PerfRow[] = [
    { kind: 'app', load: s.cpu_percent, bytes: s.app_bytes },
    { kind: 'model', load: null, bytes: s.model_bytes },
    { kind: 'webview', load: null, bytes: s.webview_bytes }
  ];
  if (s.gpu_percent != null || s.vram_bytes != null) {
    rows.push({ kind: 'gpu', load: s.gpu_percent, bytes: s.vram_bytes ?? 0 });
  }
  return rows;
}
