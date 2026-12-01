/**
 * ファイル翻訳の左右の比率（種類別、保存先：config.toml の `appearance.file_split`）。
 */
import { getSettings, onSettingsChanged, setFileSplit } from './ipc';
import { FILE_SPLIT_DEFAULTS, clampSplit, readFileSplit, type FileSplitKind } from './split';

/** 保存の待機時間（キー操作の連続入力を 1 回の保存へ集約）。 */
const SAVE_DELAY_MS = 400;

class FileSplitStore {
  ratios = $state<Record<FileSplitKind, number>>({ ...FILE_SPLIT_DEFAULTS });
  #started = false;
  #timers = new Map<FileSplitKind, ReturnType<typeof setTimeout>>();

  /** 設定値の取得・変更の追従を開始（初回のみ）。 */
  start() {
    if (this.#started) return;
    this.#started = true;
    getSettings()
      .then((s) => this.#apply(readFileSplit(s)))
      .catch(() => {});
    onSettingsChanged((s) => this.#apply(readFileSplit(s))).catch(() => {});
  }

  /** 比率の変更（画面へ即時反映、保存は入力の停止後）。 */
  set(kind: FileSplitKind, ratio: number) {
    const r = clampSplit(ratio, FILE_SPLIT_DEFAULTS[kind]);
    this.ratios[kind] = r;
    clearTimeout(this.#timers.get(kind));
    this.#timers.set(
      kind,
      setTimeout(() => {
        this.#timers.delete(kind);
        setFileSplit(kind, r).catch(() => {});
      }, SAVE_DELAY_MS)
    );
  }

  /** 保存待ちの種類は画面側の値を優先（保存前の設定変更通知による巻戻りを回避）。 */
  #apply(next: Record<FileSplitKind, number>) {
    for (const k of Object.keys(next) as FileSplitKind[]) {
      if (!this.#timers.has(k)) this.ratios[k] = next[k];
    }
  }
}

export const fileSplit = new FileSplitStore();
