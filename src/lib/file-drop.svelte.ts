/**
 * メインウィンドウへのファイルのドロップ：全画面で受付、ファイル翻訳で処理。
 */

/** ドラッグ中の表示と、ファイル翻訳での処理待ちのファイル。 */
export const fileDrop = $state<{ dragging: boolean; pending: string[] | null }>({
  dragging: false,
  pending: null
});

/** ドロップの状態変化（Tauri の `DragDropEvent`）。 */
export type DropEvent =
  | { type: 'enter' | 'over'; paths?: string[] }
  | { type: 'leave' }
  | { type: 'drop'; paths: string[] };

/**
 * ドロップの状態変化を反映。ファイルのドロップ時は処理待ちへ追加し、`open` で
 * ファイル翻訳を表示（表示中の場合は不要）。
 */
export function applyDrop(e: DropEvent, open: () => void): void {
  if (e.type === 'enter' || e.type === 'over') fileDrop.dragging = true;
  else if (e.type === 'leave') fileDrop.dragging = false;
  else if (e.type === 'drop') {
    fileDrop.dragging = false;
    if (e.paths.length === 0) return;
    fileDrop.pending = [...(fileDrop.pending ?? []), ...e.paths];
    open();
  }
}

/** 処理待ちのファイルを取出し（以後は空）。 */
export function takeDropped(): string[] | null {
  const paths = fileDrop.pending;
  fileDrop.pending = null;
  return paths;
}

/** メインウィンドウでドロップを購読。購読の解除関数を返却。 */
export async function watchFileDrop(open: () => void): Promise<() => void> {
  const { getCurrentWebview } = await import('@tauri-apps/api/webview');
  const webview = getCurrentWebview();
  if (webview.label !== 'main') return () => {};
  return webview.onDragDropEvent((e) => applyDrop(e.payload, open));
}
