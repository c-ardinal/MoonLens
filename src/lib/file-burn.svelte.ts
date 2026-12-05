// 字幕合成の進行状態：画面（ファイル翻訳）の切替・再表示でも保持。
// 購読はウィンドウ単位で 1 回のみ、完了・失敗の通知も画面の表示有無に依存しない。
import { t } from '$lib/i18n';
import { burnFileSubtitle, onFileBurn } from '$lib/ipc';
import { errorText } from '$lib/errors';
import { notify, notifyError } from '$lib/toast.svelte';
import type { FileBurnUpdate } from '$lib/file-subtitle';
import type { SubtitleExportContent } from '$lib/ipc';

let update = $state<FileBurnUpdate | null>(null);
/** 合成対象の再生時間（開始時点の値：合成中に別ファイルを開いた場合も不変）。 */
let total = $state<number | null>(null);
let listening = false;

function listen() {
  if (listening) return;
  listening = true;
  void onFileBurn((u) => {
    update = u;
    if (u.phase === 'done') notify(t('common:exported_file', { file: u.file }));
    if (u.phase === 'failed') notifyError(u.error ?? '');
  });
}

export const fileBurn = {
  get running() {
    return update?.phase === 'running';
  },
  /** 進行率（%）。不明時は null。 */
  get percent() {
    return update && total ? Math.min(100, Math.round((update.done_ms / total) * 100)) : null;
  },
  /** 画面の表示時に呼出（購読の開始、2 回目以降は無処理）。 */
  listen,
  /** 合成の開始（`file`：ファイルの通番、null は処理対象）。 */
  async start(file: number | null, content: SubtitleExportContent, durationMs: number | null) {
    listen();
    total = durationMs;
    try {
      await burnFileSubtitle(file, content);
    } catch (e) {
      notifyError(t('file-burn:failed', { e: errorText(e) }));
    }
  }
};
