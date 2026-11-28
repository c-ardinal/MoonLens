/**
 * 外部リンク（ライセンス本文・配布ページ等）を既定のブラウザーで表示。
 * WebView 内の `target="_blank"` は新規ウィンドウ要求が破棄され無反応のため、
 * クリックを横取りしてバックエンドの opener 経由で表示。失敗時は通知を表示。
 */

import { errorText } from '$lib/errors';
import { openExternalUrl } from '$lib/ipc';
import { show } from '$lib/toast.svelte';

export function externalLink(node: HTMLAnchorElement) {
  const onclick = (e: MouseEvent) => {
    e.preventDefault();
    openExternalUrl(node.href).catch((err) => show({ text: errorText(err), kind: 'error' }));
  };
  node.addEventListener('click', onclick);
  return { destroy: () => node.removeEventListener('click', onclick) };
}
