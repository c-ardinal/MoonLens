/**
 * ファイル翻訳の共通のファイル一覧（画像・PDF・音声・動画）：対象欄のドロップダウンの項目。
 * 画像・PDF は画面側の一覧、音声・動画は本体側の字幕生成の状態から作成（Svelte・IPC へ非依存）。
 */
import { t } from './i18n';
import { PHASE_LABELS, isJob, type FileSubtitlePhase, type FileSubtitleStatus } from './file-subtitle';
import type { ContextItem, MenuAction } from './context-menu';

/** 対象欄のファイル一覧（`FileBar`）：ファイル名のドロップダウンで切替。 */
export interface FileChoice {
  items: ContextItem[];
  /** 一覧全体の操作（ドロップダウンの上端）。 */
  header?: { label: string; actions: MenuAction[] };
  /** 表示中の項目の ID（一覧外の表示：未指定）。 */
  current?: string;
  /** 表示中の項目の番号（1 始まり）と一覧の件数。 */
  at?: number;
  count: number;
}

/** 画像・PDF のファイル（PDF は全ページで 1 件）。 */
export interface SheetFile {
  path: string;
  name: string;
  /** 先頭のページの一覧上の番号。 */
  first: number;
  pages: number;
  /** 翻訳済みのページ数。 */
  translated: number;
  /** 翻訳に失敗したページ数。 */
  failed: number;
  /** 利用者の中止（一括翻訳の対象外、表示中のページのみ翻訳）。 */
  held?: boolean;
}

export type FileEntry =
  | { id: string; kind: 'sheet'; name: string; state: string; file: SheetFile }
  | { id: string; kind: 'media'; name: string; state: string; file: number; phase: FileSubtitlePhase };

export const sheetEntryId = (path: string) => `sheet:${path}`;
export const mediaEntryId = (file: number) => `media:${file}`;

/** 画像・PDF の状態の表示。 */
function sheetState(f: SheetFile): string {
  // 中止：未翻訳のページの残存時のみ（全ページの翻訳後は完了の表示）
  const stopped = f.held && f.translated < f.pages ? `・${t('file-subtitle:phase_cancelled')}` : '';
  return sheetProgress(f) + stopped;
}

function sheetProgress(f: SheetFile): string {
  if (f.pages > 1) {
    const progress = t('file:batch_progress', {
      done: f.translated,
      total: f.pages
    });
    return f.failed > 0 ? `${progress}・${t('file:batch_failed', { n: f.failed })}` : progress;
  }
  if (f.translated > 0) return t('file:item_translated');
  return f.failed > 0 ? t('file-subtitle:phase_failed') : t('file:item_untranslated');
}

/**
 * 一覧の項目：画像・PDF（取込順）、音声・動画（終了済み、処理中、待機中の順）。
 * 全項目を選択可（開始不可・待機中のファイルは状態と操作のみ表示）。
 */
export function fileEntries(sheets: SheetFile[], status: FileSubtitleStatus): FileEntry[] {
  const out: FileEntry[] = sheets.map((f) => ({
    id: sheetEntryId(f.path),
    kind: 'sheet',
    name: f.name,
    state: sheetState(f),
    file: f
  }));
  status.finished.forEach((f) => {
    const cues = t('file-subtitle:cues_n', { n: f.cues });
    out.push({
      id: mediaEntryId(f.file),
      kind: 'media',
      name: f.name,
      // 開始不可（失敗・字幕なし）：理由（音声トラックなし等）を表示
      state: f.phase === 'failed' && f.cues === 0 && f.error ? f.error : `${t(PHASE_LABELS[f.phase])}・${cues}`,
      file: f.file,
      phase: f.phase
    });
  });
  if (isJob(status) && status.phase === 'running') {
    out.push({
      id: mediaEntryId(status.file),
      kind: 'media',
      name: status.name,
      state: `${t(PHASE_LABELS.running)}・${t('file-subtitle:cues_n', { n: status.cues })}`,
      file: status.file,
      phase: 'running'
    });
  }
  status.queued.forEach((q) =>
    out.push({
      id: mediaEntryId(q.file),
      kind: 'media',
      name: q.name,
      state: t(PHASE_LABELS.queued),
      file: q.file,
      phase: 'queued'
    })
  );
  return out;
}
