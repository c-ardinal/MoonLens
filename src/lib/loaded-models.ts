// 読込済みモデルの一覧（設定 › 開発者）の表示内容。
import type { LoadedModel, ModelDevice, ModelState } from './ipc';

/** 更新間隔（ミリ秒）。 */
export const LOADED_MODELS_INTERVAL_MS = 1000;

/** 用途の文言キー。 */
export const ROLE_LABEL: Record<LoadedModel['role'], string> = {
  translation: 'loaded-models:role_translation',
  general: 'loaded-models:role_general',
  speech: 'loaded-models:role_speech',
  ocr: 'loaded-models:role_ocr',
  align: 'loaded-models:role_align'
};

/** 文言キーと埋込み値。 */
export interface TextRef {
  key: string;
  values?: Record<string, string | number>;
}

/**
 * 実行デバイスの表記。
 * GPU＋層数：全層 GPU は「GPU（名称）n/m 層」、一部は末尾へ「＋CPU」。CPU のみは実行環境名を併記。
 */
export function deviceText(d: ModelDevice): TextRef {
  if (d.gpu != null) {
    if (d.layers == null) return { key: 'loaded-models:device_gpu', values: { gpu: d.gpu } };
    const [n, m] = d.layers;
    return {
      key: n < m ? 'loaded-models:device_gpu_partial' : 'loaded-models:device_gpu_layers',
      values: { gpu: d.gpu, n, m }
    };
  }
  return d.runtime != null
    ? { key: 'loaded-models:device_cpu_runtime', values: { runtime: d.runtime } }
    : { key: 'loaded-models:device_cpu' };
}

/** 分表記（1 分未満は 0 分、切捨て）。 */
const minutes = (secs: number) => Math.floor(secs / 60);

/** 状態の表記：主表記と補足（未使用時の自動解放までの残り時間）。 */
export function stateText(s: ModelState): { main: TextRef; sub: TextRef | null } {
  switch (s.kind) {
    case 'busy':
      return { main: { key: 'loaded-models:state_busy' }, sub: null };
    case 'waiting':
      return { main: { key: 'loaded-models:state_waiting' }, sub: null };
    case 'releasing':
      return { main: { key: 'loaded-models:state_releasing' }, sub: null };
    case 'idle':
      return {
        main: { key: 'loaded-models:state_idle', values: { n: minutes(s.idle_secs) } },
        sub:
          s.release_in_secs == null
            ? null
            : { key: 'loaded-models:release_in', values: { n: Math.ceil(s.release_in_secs / 60) } }
      };
  }
}

/** 一括解放の対象（解放予約を除外）。 */
export const releasable = (models: LoadedModel[]) => models.filter((m) => m.state.kind !== 'releasing');

/** 合計：メモリ・GPU メモリ（取得不可のモデルは 0 扱い）。 */
export const totals = (models: LoadedModel[]) => ({
  ram: models.reduce((n, m) => n + m.ram_bytes, 0),
  vram: models.reduce((n, m) => n + (m.vram?.bytes ?? 0), 0)
});
