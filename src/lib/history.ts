/**
 * History page helpers: kind labels and the kind filter.
 *
 * `kind` values come from `pipeline::history_kind` in the backend. Rows
 * written before those existed use `translate` for every translation, so
 * they count as window translations. One-off (`capture`) and continuous
 * (`lens`, and `live` from before the two were merged) window
 * translations share one tab. `subtitle` (a timed record) and the older
 * `transcript` / `asr` rows share the audio tab.
 */
import type { HistoryEntry } from './ipc';
import { t } from './i18n';

export type HistoryFilter = 'all' | 'window' | 'image' | 'text' | 'qr' | 'audio';

/** 絞込みタブ。label は文言のキー ID（表示時は `t()` で取得）。 */
export const HISTORY_FILTERS: { value: HistoryFilter; label: string }[] = [
  { value: 'all', label: 'history:all' },
  { value: 'window', label: 'common:window' },
  { value: 'image', label: 'common:image' },
  { value: 'text', label: 'common:text' },
  { value: 'qr', label: 'QR' },
  { value: 'audio', label: 'common:audio' }
];

const KIND_LABELS: Record<string, string> = {
  capture: 'common:window_translation',
  translate: 'common:window_translation',
  lens: 'history:window_continuous',
  live: 'history:window_continuous',
  image: 'common:image_translation',
  text: 'common:text_translation',
  qr: 'history:qr_code',
  ocr: 'common:text_recognition',
  explain: 'common:explain',
  summarize: 'history:summary',
  subtitle: 'common:audio_translation',
  transcript: 'common:audio_translation',
  asr: 'common:audio_translation'
};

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
    image: 0,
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

/** 詳細の日時表示（例：2026/11/27 06:02）。`created` は UNIX 秒。 */
export function dateLabel(created: number): string {
  return new Date(created * 1000).toLocaleString('ja-JP', {
    year: 'numeric',
    month: 'numeric',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit'
  });
}

/** 「両文コピー」の文字列：原文・訳文の順に空行区切り。字幕記録は行単位で原文・訳文を交互に配置。 */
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
