/**
 * ファイル翻訳の状態の表示（図標・数値）：ファイル一覧の行・対象欄で共用。
 */
import { Captions, FileText } from 'lucide-svelte';
import { t } from './i18n';
import type { MenuDetail } from './context-menu';
import type { EntryCount, EntryMark, EntryState } from './file-list';
import { statusMark } from './status';

const MARK_TITLES: Record<EntryMark, string> = {
  done: 'file-subtitle:phase_done',
  running: 'file-subtitle:phase_running',
  queued: 'file-subtitle:queued',
  failed: 'file-subtitle:phase_failed'
};

/** 状態の図標（失敗：内容を説明へ）。 */
export function markDetail(mark: EntryMark | null, note?: string): MenuDetail | null {
  if (!mark) return null;
  return statusMark(mark, mark === 'failed' && note ? note : t(MARK_TITLES[mark]));
}

/** 件数（翻訳済みのページ数・字幕の件数、一時停止：点滅）。 */
export function countDetail(count: EntryCount | null, paused = false): MenuDetail | null {
  if (!count) return null;
  const motion = paused ? ('blink' as const) : undefined;
  if (count.kind === 'pages') {
    return { icon: FileText, text: `${count.done}/${count.total}`, title: t('file:batch_progress', { done: count.done, total: count.total }), motion };
  }
  return { icon: Captions, text: String(count.n), title: t('file-subtitle:cues_n', { n: count.n }), motion };
}

/** 一覧の行の補足：状態の図標・件数の 2 列。 */
export function entryDetail(state: EntryState): (MenuDetail | null)[] {
  return [markDetail(state.mark, state.note), countDetail(state.count, state.paused)];
}
