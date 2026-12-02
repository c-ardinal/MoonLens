/**
 * History page helpers: kind labels and the kind filter.
 *
 * `kind` values come from `pipeline::history_kind` in the backend. Rows
 * written before those existed use `translate` for every translation, so
 * they count as window translations. One-off (`capture`) and continuous
 * (`lens`, and `live` from before the two were merged) window
 * translations share one tab and one label. `image` rows (images of ファイル翻訳), `document` (a PDF, one row per file) and
 * `file_subtitle` (video / audio file subtitles) are the file tab. `subtitle` (a timed record) and the older
 * `transcript` / `asr` rows share the audio tab.
 */
import type { HistoryEntry } from './ipc';
import { t } from './i18n';

export type HistoryFilter = 'all' | 'window' | 'file' | 'text' | 'qr' | 'audio';

/** 絞込みタブ。label は文言のキー ID（表示時は `t()` で取得）。 */
export const HISTORY_FILTERS: { value: HistoryFilter; label: string }[] = [
  { value: 'all', label: 'history:all' },
  { value: 'window', label: 'common:window' },
  { value: 'file', label: 'common:file' },
  { value: 'text', label: 'common:text' },
  { value: 'qr', label: 'QR' },
  { value: 'audio', label: 'common:audio' }
];

const KIND_LABELS: Record<string, string> = {
  capture: 'common:window_translation',
  translate: 'common:window_translation',
  lens: 'common:window_translation',
  live: 'common:window_translation',
  image: 'common:file_translation',
  file_subtitle: 'common:file_translation',
  document: 'common:file_translation',
  text: 'common:text_translation',
  qr: 'history:qr_code',
  ocr: 'common:text_recognition',
  explain: 'common:explain',
  summarize: 'history:summary',
  subtitle: 'common:audio_translation',
  transcript: 'common:audio_translation',
  asr: 'common:audio_translation'
};

/** 時刻付きの記録（音声翻訳・ファイル翻訳の字幕）を持つ種別。SRT 出力の対象。 */
export const hasTimedRecord = (kind: string): boolean => kind === 'subtitle' || kind === 'file_subtitle';

/** 行単位の記録（字幕・文書の段落）を持つ種別。 */
export const hasRecord = (kind: string): boolean => hasTimedRecord(kind) || kind === 'document';

/** ファイル翻訳で再表示可能な履歴：ファイル翻訳の画像・文書・音声・動画（翻訳元のファイルの記録あり）。 */
export const reopenable = (e: { kind: string; image_path: string | null }): boolean =>
  !!e.image_path && (e.kind === 'image' || e.kind === 'document' || e.kind === 'file_subtitle');

/** Display label for a history row's kind (unknown kinds as is). */
export function kindLabel(kind: string): string {
  return kind in KIND_LABELS ? t(KIND_LABELS[kind]) : kind;
}

/** Filter a kind belongs to; `null` for kinds no tab covers. */
export function filterOf(kind: string): Exclude<HistoryFilter, 'all'> | null {
  switch (kind) {
    case 'capture':
    case 'translate':
    case 'lens':
    case 'live':
      return 'window';
    case 'subtitle':
    case 'transcript':
    case 'asr':
      return 'audio';
    case 'image':
    case 'file_subtitle':
    case 'document':
      return 'file';
    case 'text':
    case 'qr':
      return kind;
    default:
      return null;
  }
}

export function applyFilter(entries: HistoryEntry[], filter: HistoryFilter): HistoryEntry[] {
  if (filter === 'all') return entries;
  return entries.filter((e) => filterOf(e.kind) === filter);
}

/** Row count per filter, for the tab badges. */
export function countByFilter(entries: HistoryEntry[]): Record<HistoryFilter, number> {
  const counts: Record<HistoryFilter, number> = {
    all: entries.length,
    window: 0,
    file: 0,
    text: 0,
    qr: 0,
    audio: 0
  };
  for (const e of entries) {
    const f = filterOf(e.kind);
    if (f) counts[f] += 1;
  }
  return counts;
}

/** Keep the selection when it is still visible, else select the first row. */
export function nextSelection(visible: HistoryEntry[], selected: number | null): number | null {
  if (selected !== null && visible.some((e) => e.id === selected)) return selected;
  return visible[0]?.id ?? null;
}

/** 相対時刻（例：3分前）。`created` は UNIX 秒、`now` はミリ秒。 */
export function relativeLabel(created: number, now = Date.now()): string {
  const delta = Math.max(0, now / 1000 - created);
  if (delta < 60) return t('history:n_s_ago', { n: Math.floor(delta) });
  if (delta < 3600) return t('history:n_m_ago', { n: Math.floor(delta / 60) });
  if (delta < 86_400) return t('history:n_h_ago', { n: Math.floor(delta / 3600) });
  return t('history:n_d_ago', { n: Math.floor(delta / 86_400) });
}

/** 「併記」のコピーの文字列：原文・訳文の順に空行区切り。字幕記録は行単位で原文・訳文を交互に配置。 */
export function bothText(
  entry: Pick<HistoryEntry, 'source_text' | 'result_text'>,
  lines?: { original: string; translated: string }[]
): string {
  if (lines?.length) {
    return lines
      .map((l) => [l.original, l.translated].filter(Boolean).join('\n'))
      .filter(Boolean)
      .join('\n\n');
  }
  return [entry.source_text, entry.result_text].filter(Boolean).join('\n\n');
}

/** Shift＋クリックの範囲選択：表示順で起点〜対象の id。起点が表示外なら対象のみ。 */
export function rangeIds(visible: Pick<HistoryEntry, 'id'>[], anchor: number | null, target: number): number[] {
  const to = visible.findIndex((e) => e.id === target);
  if (to < 0) return [];
  const from = anchor === null ? -1 : visible.findIndex((e) => e.id === anchor);
  if (from < 0) return [target];
  const [a, b] = from <= to ? [from, to] : [to, from];
  return visible.slice(a, b + 1).map((e) => e.id);
}

/** Ctrl＋クリックの追加・解除。 */
export function toggleId(ids: number[], id: number): number[] {
  return ids.includes(id) ? ids.filter((x) => x !== id) : [...ids, id];
}

/** 選択中の項目（表示順、表示外は除外）。選択なしは `fallback` の 1 件。 */
export function selectedEntries(visible: HistoryEntry[], ids: number[], fallback: HistoryEntry | null): HistoryEntry[] {
  const picked = visible.filter((e) => ids.includes(e.id));
  return picked.length > 0 ? picked : fallback ? [fallback] : [];
}
