/**
 * ファイル字幕：進行状況の表示用の純粋関数（Svelte・IPC へ非依存）。
 */
import { timeLabel } from './subtitle-record';

export type FileSubtitlePhase = 'idle' | 'queued' | 'running' | 'done' | 'cancelled' | 'failed';

/** ジョブの状態（`file_subtitle::Status`）。 */
export interface FileSubtitleStatus {
  phase: FileSubtitlePhase;
  /** フォルダーを除外したファイル名。 */
  name: string;
  /** 音声トラックの再生時間。コンテナーに記載の無い場合は null。 */
  duration_ms: number | null;
  /** 処理済みの位置。 */
  done_ms: number;
  /** 字幕の確定済みの位置（未完の文は開始位置で保留）。再生画面の待機の基準。 */
  ready_ms: number;
  /** 生成済みの字幕数。 */
  cues: number;
  error: string | null;
  /** 処理対象の通番（一覧への追加時に採番、待機・処理・終了で不変）。変化時は別ファイル（字幕は 0 件から）。 */
  file: number;
  /** 順番待ちのファイル（処理順）。 */
  queued: FileSubtitleQueued[];
  /** 一覧の終了済みのファイル（開始不可のファイルを含む、古い順）。 */
  finished: FileSubtitleFinished[];
}

/** 順番待ちのファイル（`file_subtitle::Queued`）。 */
export interface FileSubtitleQueued {
  file: number;
  name: string;
}

/** 一覧の終了済みのファイル（`file_subtitle::Finished`）。 */
export interface FileSubtitleFinished {
  name: string;
  /** ファイルの通番（字幕の再表示・出力・再開用）。 */
  file: number;
  phase: 'done' | 'cancelled' | 'failed';
  cues: number;
  error: string | null;
  duration_ms: number | null;
  done_ms: number;
}

/** 開始済みのジョブ（生成中・完了・中止・失敗）。 */
export type FileSubtitleJob = FileSubtitleStatus & { phase: Exclude<FileSubtitlePhase, 'idle'> };

export const isJob = (status: FileSubtitleStatus): status is FileSubtitleJob => status.phase !== 'idle';

export interface FileSubtitleCue {
  start_ms: number;
  end_ms: number;
  original: string;
  /** 翻訳失敗時は空文字。 */
  translated: string;
}

/** 状態の変化（`moonlens://file-subtitle`）。`cue` は当該変化で追加の字幕。 */
export interface FileSubtitleUpdate {
  status: FileSubtitleStatus;
  cue: FileSubtitleCue | null;
}

export const IDLE: FileSubtitleStatus = {
  phase: 'idle',
  name: '',
  duration_ms: null,
  done_ms: 0,
  ready_ms: 0,
  cues: 0,
  error: null,
  file: 0,
  queued: [],
  finished: []
};

/**
 * 表示対象のファイルの状態：`file` が処理対象（または null）は現在の状態、
 * 以外は終了済みの記録（一覧外は null）。
 */
export function statusOf(status: FileSubtitleStatus, file: number | null): FileSubtitleJob | null {
  if (file == null || file === status.file) return isJob(status) ? status : null;
  const waiting = status.queued.find((x) => x.file === file);
  if (waiting) {
    return {
      ...status,
      phase: 'queued',
      name: waiting.name,
      file,
      duration_ms: null,
      done_ms: 0,
      ready_ms: 0,
      cues: 0,
      error: null
    };
  }
  const f = status.finished.find((x) => x.file === file);
  if (!f) return null;
  return {
    ...status,
    phase: f.phase,
    name: f.name,
    file,
    duration_ms: f.duration_ms,
    done_ms: f.done_ms,
    ready_ms: f.done_ms,
    cues: f.cues,
    error: f.error
  };
}

/** 進行率（0〜1）。再生時間不明の場合は null、完了時は 1。 */
export function progressRatio(status: FileSubtitleStatus): number | null {
  if (status.phase === 'done') return 1;
  if (!status.duration_ms) return null;
  return Math.min(1, Math.max(0, status.done_ms / status.duration_ms));
}

/** 処理済みの位置と全体の再生時間（例：`12:34 / 1:02:03`）。再生時間不明の場合は位置のみ。 */
export function positionLabel(status: FileSubtitleStatus): string {
  const done = timeLabel(status.done_ms);
  return status.duration_ms ? `${done} / ${timeLabel(status.duration_ms)}` : done;
}

/**
 * 状態の変化を字幕の全件へ反映。取りこぼし（購読の開始前の追加等）は件数の不一致で検知し、
 * 全件の再取得（`reload`）を要求。
 */
export function applyUpdate(
  cues: FileSubtitleCue[],
  update: FileSubtitleUpdate
): { cues: FileSubtitleCue[]; reload: boolean } {
  const expected = update.status.cues;
  if (update.cue && cues.length + 1 === expected) return { cues: [...cues, update.cue], reload: false };
  // 変化無しは同一の配列（再描画の抑止）
  return { cues, reload: cues.length !== expected };
}

/** 状態の文言のキー ID。 */
export const PHASE_LABELS: Record<Exclude<FileSubtitlePhase, 'idle'>, string> = {
  queued: 'file-subtitle:queued',
  running: 'file-subtitle:phase_running',
  done: 'file-subtitle:phase_done',
  cancelled: 'file-subtitle:phase_cancelled',
  failed: 'file-subtitle:phase_failed'
};

/** 字幕合成の進行（`file_subtitle::BurnUpdate`）。 */
export interface FileBurnUpdate {
  phase: 'running' | 'done' | 'cancelled' | 'failed';
  /** 処理済みの映像の位置。 */
  done_ms: number;
  /** 出力ファイル名。 */
  file: string;
  error: string | null;
}
