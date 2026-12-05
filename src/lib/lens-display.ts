/**
 * 訳文の表示形式（ウィンドウ翻訳・ファイル翻訳の共通部品）。描画：`AsideText.svelte`。
 *
 * - `overlay`：原文の位置へ訳文を重畳（従来の表示、既定値）。
 * - `ruby`：原文の各行の行間（直下、余白不足時は直上）へ小型の訳文。段落の訳文を語句の境界で行単位へ分配。
 *   余白が文字サイズの下限未満の段落は吹出し（ポインター位置）へ退避。
 * - `below`：段落の直下の空白へ訳文帯を配置。他の原文・訳文帯と重複する位置は不可とし、
 *   上側・右側・左側の順に代替位置を探索。全位置で不可の段落は退避先（外部表示・余白欄）へ。
 * - `balloon`：ポインター位置の段落を強調し、空白側へ吹出しで訳文を表示。
 * - `outside`：範囲上へは描画せず、テキスト表示（外部）のみ。
 */

import type { LensBlock } from './ipc';
import type { CssRect } from './lens-overlay';
import { phraseUnits } from './align';

export type DisplayMode = 'overlay' | 'ruby' | 'below' | 'balloon' | 'outside';

/** 直下表示の有効化（利用者の判断で無効化、2026-11-30。処理は保持）。 */
export const BELOW_ENABLED = false;

/** label・help（概要、ツールチップの本文）は文言のキー ID（表示時は `t()` で取得）。 */
const ALL_DISPLAY_MODES: { value: DisplayMode; label: string; help: string }[] = [
  { value: 'overlay', label: 'lens-display:overlay', help: 'lens-display:overlay_help' },
  { value: 'ruby', label: 'lens-display:ruby', help: 'lens-display:ruby_help' },
  { value: 'below', label: 'lens-display:below', help: 'lens-display:below_help' },
  { value: 'balloon', label: 'lens-display:balloon', help: 'lens-display:balloon_help' },
  { value: 'outside', label: 'lens-display:outside', help: 'lens-display:outside_help' }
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

/**
 * 訳文を `weights`（原文の各行の幅等）の比で分割。分割位置は語句の境界（`phraseUnits`：日本語は文節相当）
 * のうち目標位置へ最近接の位置。句読点の直後は優先（距離を半分として評価）。空の区間は可（短い訳文）。
 */
export function splitByWeights(text: string, weights: number[]): string[] {
  const n = weights.length;
  const body = text.trim();
  if (n <= 1) return [body];
  const total = weights.reduce((a, b) => a + Math.max(0, b), 0) || n;
  // 境界の候補：語句の先頭（先頭の語句を除外）。行頭禁則の文字の直前は不可
  const breaks = phraseUnits(body)
    .map((u) => u.start)
    .filter((b) => b > 0 && !/^[,.;:!?、。，．！？）」』】ー]/.test(body.slice(b)));
  // 語句の先頭の直前の句読点・空白は前の区間へ（候補位置を句読点の直後へ移動）
  const after = (b: number) => {
    let i = b;
    while (i > 0 && /\s/.test(body[i - 1])) i--;
    return i;
  };
  const strong = (b: number) => /[,.;:!?、。，．！？）」』】]/.test(body[after(b) - 1] ?? '');
  const cuts: number[] = [];
  let acc = 0;
  let floor = 0;
  for (let k = 0; k < n - 1; k++) {
    acc += Math.max(0, weights[k]);
    const target = (acc / total) * body.length;
    let best = -1;
    let bestCost = Infinity;
    for (const b of breaks) {
      if (b < floor) continue;
      const cost = Math.abs(b - target) * (strong(b) ? 0.5 : 1);
      if (cost < bestCost) {
        best = b;
        bestCost = cost;
      }
    }
    const cut = best < 0 ? Math.max(floor, Math.min(body.length, Math.round(target))) : best;
    cuts.push(cut);
    floor = cut;
  }
  const out: string[] = [];
  let begin = 0;
  for (const c of [...cuts, body.length]) {
    out.push(body.slice(begin, c).trim());
    begin = c;
  }
  return out;
}

export interface RubyLayout {
  /** 文字サイズ（CSS px）。 */
  font: number;
  /** 各行の訳文の配置（原文の行と同順）。 */
  slots: CssRect[];
}

/**
 * 行間ルビの配置。各行の直下（不可時は直上）の余白へ配置し、文字サイズは段落内で統一
 * （余白の最小値の 85%、原文の行高の 60% が上限）。下限 `minFont` 未満は null（吹出しへ退避）。
 * `lines`：原文の行（上から順）。`obstacles`：他の段落（全配置の非重複の判定）。
 */
export function placeRuby(
  lines: CssRect[],
  obstacles: CssRect[],
  area: Size,
  minFont = 10
): RubyLayout | null {
  if (!lines.length) return null;
  const lineHeight = Math.min(...lines.map((l) => l.height));
  const cap = lineHeight * 0.6;
  // 行の外側の余白：横方向に重なる他の段落・領域の端までの距離
  const spanX = (l: CssRect, o: CssRect) => o.left < l.left + l.width && l.left < o.left + o.width;
  // 自段落：全行を包含する矩形のみ（近接する他段落の余白付き矩形は行と交差しても包含せず、障害物として維持）
  const contains = (o: CssRect, l: CssRect) =>
    o.left <= l.left + 0.5 &&
    o.top <= l.top + 0.5 &&
    o.left + o.width >= l.left + l.width - 0.5 &&
    o.top + o.height >= l.top + l.height - 0.5;
  const isOwn = (o: CssRect) => lines.every((l) => contains(o, l));
  const others = obstacles.filter((o) => !isOwn(o));
  const roomBelow = (l: CssRect) =>
    Math.min(
      area.height - (l.top + l.height),
      ...others.filter((o) => spanX(l, o) && o.top >= l.top + l.height).map((o) => o.top - (l.top + l.height))
    );
  const roomAbove = (l: CssRect) =>
    Math.min(l.top, ...others.filter((o) => spanX(l, o) && o.top + o.height <= l.top).map((o) => l.top - (o.top + o.height)));
  const gaps = lines.slice(1).map((l, i) => l.top - (lines[i].top + lines[i].height));
  // 各行の余白：行間（段落内）と他の段落・領域の端までの距離の最小値（不揃いな行幅の段落の行間の他段落にも対応）
  const roomOf = (dir: 'below' | 'above') =>
    lines.map((l, i) =>
      dir === 'below'
        ? Math.min(i < gaps.length ? gaps[i] : Infinity, roomBelow(l))
        : Math.min(i > 0 ? gaps[i - 1] : Infinity, roomAbove(l))
    );
  const layout = (dir: 'below' | 'above'): RubyLayout | null => {
    const room = roomOf(dir);
    const font = Math.floor(Math.min(cap, ...room.map((g) => (g * 0.85) / 1.15)) * 10) / 10;
    if (!(font >= minFont)) return null;
    const h = font * 1.15;
    const slots = lines.map((l, i) => {
      // 余白内で原文側へ寄せる（行との間隔は余白の 10%、最大 2px）
      const pad = Math.min(2, room[i] * 0.1);
      return {
        left: l.left,
        top: dir === 'below' ? l.top + l.height + pad : l.top - pad - h,
        width: l.width,
        height: h
      };
    });
    // 最終確認：全配置が他の段落と非重複
    return slots.some((sl) => others.some((o) => overlaps(sl, o))) ? null : { font, slots };
  };
  const below = layout('below');
  const above = layout('above');
  if (below && above) return below.font >= above.font ? below : above;
  return below ?? above;
}

/** 段落の原文の行（CSS px、`origin` は描画先の原点の画素位置）。縦書き・行情報なしは null。 */
export function blockLines(block: LensBlock, scale: number, origin = { x: 0, y: 0 }): CssRect[] | null {
  if (block.vertical || !block.lines?.length) return null;
  return block.lines
    .map(([x, y, w, h]) => ({
      left: (origin.x + x) / scale,
      top: (origin.y + y) / scale,
      width: w / scale,
      height: h / scale
    }))
    .sort((a, b) => a.top - b.top);
}
