/**
 * 情報ボタン（`InfoButton`）の表示項目。常時表示の対象外の補足情報：使用モデル・言語・所要時間等。
 */
import { t } from './i18n';
import { languageAutonym } from './lens-overlay';
import type { HistoryEntry, SubtitleRecord } from './ipc';

export interface InfoRow {
  label: string;
  value: string;
}

const modelRow = (model: string | null | undefined): InfoRow[] =>
  model ? [{ label: t('common:translation_model'), value: model }] : [];

/** 言語の組（言語名は自称、自動判定の原文は「自動判定」）。 */
export function languagePair(source: string, target: string): string {
  const from = !source || source === 'auto' ? t('common:detect') : languageAutonym(source);
  return t('common:language_pair', { source: from, target: languageAutonym(target) });
}

/** 履歴詳細：翻訳モデル・言語（記録のみ）・対面会話。 */
export function historyInfo(
  entry: Pick<HistoryEntry, 'model'>,
  record?: Pick<SubtitleRecord, 'source_language' | 'target_language' | 'conversation'> | null
): InfoRow[] {
  const rows = modelRow(entry.model);
  if (record) {
    rows.push({ label: t('common:language'), value: languagePair(record.source_language, record.target_language) });
    if (record.conversation) rows.push({ label: t('common:mode'), value: t('subtitle:conversation') });
  }
  return rows;
}

/** 翻訳結果（テキスト翻訳・ファイル翻訳）：翻訳モデル・所要時間。 */
export function resultInfo(model: string | null | undefined, latencyMs: number | null | undefined): InfoRow[] {
  const rows = modelRow(model);
  if (latencyMs != null) rows.push({ label: t('common:elapsed'), value: t('common:n_ms', { n: latencyMs.toLocaleString() }) });
  return rows;
}
