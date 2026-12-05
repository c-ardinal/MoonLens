/**
 * 状態の図標（ノンバーバル表示の共通定義）：図標・動き・色。説明は呼出し側の文言（ホバー表示・読上げ）。
 * 描画は `StatusDetail.svelte`。
 */
import { Check, CircleX, Hourglass, LoaderCircle, Pause, Radio, TriangleAlert } from 'lucide-svelte';
import type { MenuDetail } from './context-menu';

export type StatusKind = 'done' | 'running' | 'queued' | 'paused' | 'failed' | 'cancelled' | 'live';

const KINDS: Record<StatusKind, Omit<MenuDetail, 'title'>> = {
  done: { icon: Check },
  running: { icon: LoaderCircle, motion: 'spin' },
  queued: { icon: Hourglass, motion: 'wait' },
  paused: { icon: Pause },
  failed: { icon: TriangleAlert, tone: 'danger' },
  cancelled: { icon: CircleX },
  live: { icon: Radio, motion: 'live' }
};

/** 状態の図標（`text`：数値等の併記）。 */
export function statusMark(kind: StatusKind, title: string, text?: string): MenuDetail {
  return { ...KINDS[kind], title, text };
}
