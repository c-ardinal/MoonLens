/**
 * 訳文の表示形式（ウィンドウ翻訳・ファイル翻訳の共通部品）。描画：`AsideText.svelte`。
 *
 * - `overlay`：原文の位置へ訳文を重畳（従来の表示、既定値）。
 * - `below`：段落の直下の空白へ訳文帯を配置。他の原文・訳文帯と重複する位置は不可とし、
 *   上側・右側・左側の順に代替位置を探索。全位置で不可の段落は退避先（外部表示・余白欄）へ。
 * - `balloon`：ポインター位置の段落を強調し、空白側へ吹出しで訳文を表示。
 * - `outside`：範囲上へは描画せず、テキスト表示（外部）のみ。
 */

import type { CssRect } from './lens-overlay';

export type DisplayMode = 'overlay' | 'below' | 'balloon' | 'outside';

/** 直下表示の有効化（利用者の判断で無効化、2026-11-30。処理は保持）。 */
export const BELOW_ENABLED = false;

/** label は文言のキー ID（表示時は `t()` で取得）。 */
const ALL_DISPLAY_MODES: { value: DisplayMode; label: string }[] = [
  { value: 'overlay', label: 'lens-display:overlay' },
  { value: 'below', label: 'lens-display:below' },
  { value: 'balloon', label: 'lens-display:balloon' },
  { value: 'outside', label: 'lens-display:outside' }
];

/** 選択可能な表示形式（無効化中の形式を除外。保存値の無効な形式は既定値へ）。 */
export const DISPLAY_MODES = ALL_DISPLAY_MODES.filter((m) => BELOW_ENABLED || m.value !== 'below');

export const DEFAULT_DISPLAY: DisplayMode = 'overlay';

export function parseDisplay(v: unknown, fallback: DisplayMode = DEFAULT_DISPLAY): DisplayMode {
  return DISPLAY_MODES.some((m) => m.value === v) ? (v as DisplayMode) : fallback;
}

export interface Size {
  width: number;
  height: number;
}

/** 2 矩形の重複（接触は非重複）。 */
export function overlaps(a: CssRect, b: CssRect): boolean {
  return (
    a.left < b.left + b.width &&
    b.left < a.left + a.width &&
    a.top < b.top + b.height &&
    b.top < a.top + a.height
  );
}

function inside(r: CssRect, area: Size): boolean {
  return r.left >= 0 && r.top >= 0 && r.left + r.width <= area.width && r.top + r.height <= area.height;
}

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

/** 段落の周囲の候補位置：直下・直上・右側・左側の順。 */
function candidates(src: CssRect, size: Size, area: Size, gap: number): CssRect[] {
  const x = clamp(src.left, 0, Math.max(0, area.width - size.width));
  const y = clamp(src.top, 0, Math.max(0, area.height - size.height));
  return [
    { left: x, top: src.top + src.height + gap, ...size },
    { left: x, top: src.top - gap - size.height, ...size },
    { left: src.left + src.width + gap, top: y, ...size },
    { left: src.left - gap - size.width, top: y, ...size }
  ];
}

/**
 * 訳文帯の配置。各段落の帯を直下・直上・右側・左側の順に試行し、領域内かつ
 * 全原文（`obstacles`、自段落を含む）・配置済の帯と非重複の最初の位置を採用。
 * 配置不可の段落は `null`。
 */
export function placeBands(
  items: { source: CssRect; size: Size }[],
  obstacles: CssRect[],
  area: Size,
  gap = 2
): (CssRect | null)[] {
  const taken: CssRect[] = [];
  return items.map(({ source, size }) => {
    const spot = candidates(source, size, area, gap).find(
      (r) => inside(r, area) && !obstacles.some((o) => overlaps(r, o)) && !taken.some((o) => overlaps(r, o))
    );
    if (!spot) return null;
    taken.push(spot);
    return spot;
  });
}

/**
 * 余白欄（領域外の右側の列）への退避：各帯を段落の高さへ揃え、重複時は下へ順送り。
 * 下端が `maxHeight` を超過する場合は上へ順送り（合計の高さが超過する場合のみ下端を超過）。
 * `items` は段落の上端の昇順を前提としない（内部で整列）。
 */
export function stackInColumn(
  items: { source: CssRect; size: Size }[],
  left: number,
  gap = 4,
  maxHeight = Infinity
): CssRect[] {
  const order = items.map((_, i) => i).sort((a, b) => items[a].source.top - items[b].source.top);
  const tops: number[] = new Array(items.length);
  let floor = -Infinity;
  for (const i of order) {
    tops[i] = Math.max(items[i].source.top, floor);
    floor = tops[i] + items[i].size.height + gap;
  }
  let ceiling = maxHeight;
  for (const i of [...order].reverse()) {
    tops[i] = Math.max(0, Math.min(tops[i], ceiling - items[i].size.height));
    ceiling = tops[i] - gap;
  }
  // 上送りで先頭が 0 へ到達した場合：上から順に再配置（重複の解消を優先、下端は超過）
  floor = -Infinity;
  for (const i of order) {
    tops[i] = Math.max(tops[i], floor);
    floor = tops[i] + items[i].size.height + gap;
  }
  return items.map((it, i) => ({ left, top: tops[i], ...it.size }));
}

/**
 * 吹出しの配置：段落の周囲（直下・直上・右側・左側）で原文と非重複の位置を優先。
 * 全位置で重複する場合は領域内の直下・直上（段落自体は非遮蔽）、最終的に領域内へ収容。
 */
export function placeBalloon(anchor: CssRect, size: Size, obstacles: CssRect[], area: Size, gap = 6): CssRect {
  const list = candidates(anchor, size, area, gap);
  const free = list.find((r) => inside(r, area) && !obstacles.some((o) => overlaps(r, o)));
  if (free) return free;
  const fits = list.find((r) => inside(r, area) && !overlaps(r, anchor));
  if (fits) return fits;
  return {
    left: clamp(anchor.left, 0, Math.max(0, area.width - size.width)),
    top: clamp(anchor.top + anchor.height + gap, 0, Math.max(0, area.height - size.height)),
    ...size
  };
}

/** 座標を含む段落の番号（該当なし：-1）。 */
export function hitIndex(rects: CssRect[], x: number, y: number): number {
  return rects.findIndex((r) => x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height);
}

/** 訳文帯の幅：段落の幅（下限 `min`）、領域の幅が上限。 */
export function bandWidth(source: CssRect, area: Size, min = 160): number {
  return Math.max(1, Math.min(Math.max(source.width, min), area.width));
}

/** 訳文帯の文字サイズ（CSS px）：原文の行高の 7 割、12〜20 px。 */
export function bandFont(lineHeightCss: number): number {
  const v = Math.round(lineHeightCss * 0.7);
  return Number.isFinite(v) ? clamp(v, 12, 20) : 14;
}

/** 余白欄の幅（ファイル翻訳の直下表示、画像の右側）：枠の幅の 3 割、160〜360 px。 */
export function marginWidth(roomWidth: number): number {
  return Math.round(clamp(roomWidth * 0.3, 160, 360));
}

/** ファイル翻訳の表示形式（外部相当は認識結果の一覧が常設のため対象外）。 */
export const FILE_DISPLAY_MODES = DISPLAY_MODES.filter((m) => m.value !== 'outside');
