/**
 * ファイル翻訳の共通のファイル一覧（画像・PDF・音声・動画）：対象欄のドロップダウンの項目。
 * 画像・PDF は画面側の一覧、音声・動画は本体側の字幕生成の状態から作成（Svelte・IPC へ非依存）。
 */
import { t } from './i18n';
import { isJob, type FileSubtitlePhase, type FileSubtitleStatus } from './file-subtitle';

/** 音声・動画の段階の図標（一時停止：表示なし）。 */
export const MEDIA_MARKS: Record<FileSubtitlePhase, EntryMark | null> = {
  idle: null,
  queued: 'queued',
  running: 'running',
  done: 'done',
  cancelled: null,
  failed: 'failed'
};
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

/** 項目の状態の図標（未指定：一時停止・未翻訳、表示なし）。 */
export type EntryMark = 'done' | 'running' | 'queued' | 'failed';

/** 項目の件数（翻訳済みのページ数・字幕の件数）。 */
export type EntryCount = { kind: 'pages'; done: number; total: number } | { kind: 'cues'; n: number };

/** 項目の状態（図標・件数、文字は失敗の理由のみ）。 */
export interface EntryState {
  mark: EntryMark | null;
  count: EntryCount | null;
  /** 失敗の内容（図標の説明）。 */
  note?: string;
  /** 一時停止（件数の点滅）。 */
  paused?: boolean;
}

export type FileEntry =
  | ({ id: string; kind: 'sheet'; name: string; file: SheetFile } & EntryState)
  | ({ id: string; kind: 'media'; name: string; file: number; phase: FileSubtitlePhase } & EntryState);

export const sheetEntryId = (path: string) => `sheet:${path}`;
export const mediaEntryId = (file: number) => `media:${file}`;

/** 画像・PDF の状態。 */
export function sheetState(f: SheetFile): EntryState {
  const count: EntryCount | null = f.pages > 1 ? { kind: 'pages', done: f.translated, total: f.pages } : null;
  if (f.failed > 0) return { mark: 'failed', count, note: t('file:batch_failed', { n: f.failed }) };
  if (f.translated >= f.pages) return { mark: 'done', count };
  return f.held ? { mark: null, count, paused: true } : { mark: 'running', count };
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
    ...sheetState(f),
    file: f
  }));
  status.finished.forEach((f) => {
    const count: EntryCount = { kind: 'cues', n: f.cues };
    out.push({
      id: mediaEntryId(f.file),
      kind: 'media',
      name: f.name,
      mark: MEDIA_MARKS[f.phase],
      // 開始不可（失敗・字幕なし）：件数なし、理由（音声トラックなし等）は図標の説明
      count: f.phase === 'failed' && f.cues === 0 ? null : count,
      note: f.error ?? undefined,
      paused: f.phase === 'cancelled',
      file: f.file,
      phase: f.phase
    });
  });
  if (isJob(status) && status.phase === 'running') {
    out.push({
      id: mediaEntryId(status.file),
      kind: 'media',
      name: status.name,
      mark: 'running',
      count: { kind: 'cues', n: status.cues },
      file: status.file,
      phase: 'running'
    });
  }
  status.queued.forEach((q) =>
    out.push({
      id: mediaEntryId(q.file),
      kind: 'media',
      name: q.name,
      mark: 'queued',
      count: null,
      file: q.file,
      phase: 'queued'
    })
  );
  return out;
}
