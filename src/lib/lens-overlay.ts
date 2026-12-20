/**
 * Pure helpers for the frozen-frame selector's in-place translation
 * overlay. Kept free of DOM / Tauri so they can be unit tested.
 */

import type { LensBlock } from './ipc';
import { sourceText, t } from './i18n';

/** Rect in image pixels (e.g. the part of an image shown on screen). */
export interface FrameRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface CssRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Normalised rect from two drag points (CSS px). */
export function dragRect(x0: number, y0: number, x1: number, y1: number): CssRect {
  return {
    left: Math.min(x0, x1),
    top: Math.min(y0, y1),
    width: Math.abs(x1 - x0),
    height: Math.abs(y1 - y0)
  };
}

/**
 * Convert a CSS-px selection to frame pixels. `scale` is frame px per
 * CSS px (frame width / viewport width), which also covers HiDPI.
 */
export function toFrameRect(r: CssRect, scale: number): FrameRect {
  const x = Math.max(0, Math.round(r.left * scale));
  const y = Math.max(0, Math.round(r.top * scale));
  return {
    x,
    y,
    w: Math.max(0, Math.round((r.left + r.width) * scale) - x),
    h: Math.max(0, Math.round((r.top + r.height) * scale) - y)
  };
}

/** Inverse of {@link toFrameRect}. */
export function toCssRect(r: FrameRect, scale: number): CssRect {
  return {
    left: r.x / scale,
    top: r.y / scale,
    width: r.w / scale,
    height: r.h / scale
  };
}

/**
 * Position of a block (bbox relative to the cropped selection) on screen
 * in CSS px. The box is padded slightly so the mask fully covers
 * anti-aliased glyph edges of the original text.
 */
/**
 * Padding (CSS px) the masking box adds around a block. A block filling a
 * table cell has none: its box already reaches the cell's ruled borders.
 */
export function padOf(block: LensBlock): number {
  return block.fills_cell ? 0 : 2;
}

/** 訳文の書式：原文の推定値（`style`）から算出、推定不可の場合は行の高さ・太字判定から。 */
export interface TextLook {
  /** 文字サイズの上限（CSS px）。 */
  maxFont: number;
  /** 短い訳文の拡大の上限（CSS px）。原文の文字サイズの推定値が有る場合は原文の大きさ。 */
  fillMax: number | undefined;
  /** CSS の font-weight。 */
  weight: number;
  /** 字幅の倍率（長体：1 未満）。 */
  stretch: number;
  italic: boolean;
}

/**
 * 原文に準拠した訳文の書式。`weight`：利用者の指定（null：原文準拠）。
 * 原文の細字（400 未満）は判読性のため 400。縦書きの原文は字幅・斜体の対象外。
 * 推定の文字サイズは行の高さ＋上下の余白まで（大文字のみの原文は墨の高さが 1em 未満のため、
 * 字面の大きな訳文（漢字・かな等）が描画範囲の上下で欠ける現象の防止）。
 */
export function textLook(block: LensBlock, scale: number, weight: number | null = null): TextLook {
  const s = block.style;
  const tallest = Math.max(0, ...(block.lines ?? []).map((l) => l[3]));
  const room = tallest > 0 ? tallest / scale + padOf(block) * 2 : Infinity;
  const maxFont = s ? Math.min(s.font_px / scale, room) : (block.line_height * 0.9) / scale;
  return {
    maxFont,
    fillMax: s ? maxFont : undefined,
    weight: weight ?? (s ? Math.max(400, s.weight) : block.bold ? 700 : 500),
    stretch: block.vertical ? 1 : (s?.stretch ?? 1),
    italic: !block.vertical && !!s?.italic
  };
}

/** canvas・CSS の font 指定（`font-style font-weight size family`）。 */
export function fontOf(look: TextLook, size: number, family: string): string {
  return `${look.italic ? 'italic ' : ''}${look.weight} ${size}px ${family}`;
}

export function blockCssRect(block: LensBlock, crop: FrameRect, scale: number, pad = padOf(block)): CssRect {
  const [bx, by, bw, bh] = block.bbox;
  return {
    left: (crop.x + bx) / scale - pad,
    top: (crop.y + by) / scale - pad,
    width: bw / scale + pad * 2,
    height: bh / scale + pad * 2
  };
}

/**
 * CSS `clip-path` that keeps the mask of a block off the pictures beside
 * its rows (see `row_limits`): each row's band ends at the row's limit.
 * Empty when no row is limited.
 */
export function maskClip(block: LensBlock, scale: number, pad = padOf(block)): string {
  const bands = maskBands(block, scale, pad);
  if (!bands.length) return '';
  const px = (n: number) => `${Math.round(n * 100) / 100}px`;
  const points = ['0px 0px'];
  for (const b of bands) points.push(`${px(b.right)} ${px(b.top)}`, `${px(b.right)} ${px(b.bottom)}`);
  points.push(`0px ${px(bands[bands.length - 1].bottom)}`);
  return `polygon(${points.join(', ')})`;
}

/** One row's part of a block's mask, in CSS px from the mask's corner. */
export interface MaskBand {
  top: number;
  bottom: number;
  right: number;
}

/**
 * The bands {@link maskClip} is made of: per row, from the left edge to
 * the row's limit. Empty when no row is limited (the mask is the whole
 * rectangle).
 */
export function maskBands(block: LensBlock, scale: number, pad = padOf(block)): MaskBand[] {
  const rows = block.lines ?? [];
  const limits = block.row_limits ?? [];
  if (rows.length < 2 || limits.length !== rows.length) return [];
  const [bx, by, bw, bh] = block.bbox;
  const width = bw / scale + pad * 2;
  const height = bh / scale + pad * 2;
  const rights = limits.map((l) => Math.min(width, (l - bx) / scale + pad * 2));
  if (rights.every((r) => r >= width - 0.5)) return [];
  const mid = (i: number) => ((rows[i][1] + rows[i][3] + rows[i + 1][1]) / 2 - by) / scale + pad;
  return rows.map((_, i) => ({
    top: i === 0 ? 0 : mid(i - 1),
    bottom: i === rows.length - 1 ? height : mid(i),
    right: rights[i]
  }));
}

/** How the overlay hides the source text of a block and writes over it. */
export interface BlockPaint {
  /** Box fill; transparent when the erase picture hides the text. */
  background: string;
  /** Translation colour. */
  color: string;
  /** `clip-path` of the box. */
  clip: string;
  /** Erase picture and its place inside the box (CSS px). */
  erase: { src: string; rect: CssRect } | null;
  /** Outline colour of the translation; null for none. */
  outline: string | null;
}

/**
 * Paint of a block. On a plain background the box is filled with the
 * background colour. On a picture or gradient (`erase`) the box stays
 * transparent, the erase picture repaints only the text pixels and the
 * translation gets an outline where the background varies.
 */
export function blockPaint(block: LensBlock, scale: number, pad = padOf(block)): BlockPaint {
  const color = rgb(block.colors?.foreground, '#111');
  const e = block.erase;
  if (!e) {
    return {
      background: rgb(block.colors?.background, 'rgba(255,255,255,0.96)'),
      color,
      clip: maskClip(block, scale, pad) || 'none',
      erase: null,
      outline: null
    };
  }
  const [bx, by] = block.bbox;
  const [x, y, w, h] = e.rect;
  const fg = block.colors?.foreground ?? [17, 17, 17];
  const light = 0.299 * fg[0] + 0.587 * fg[1] + 0.114 * fg[2] > 140;
  return {
    background: 'transparent',
    color,
    clip: 'none',
    erase: {
      src: e.image,
      rect: {
        left: (x - bx) / scale + pad,
        top: (y - by) / scale + pad,
        width: w / scale,
        height: h / scale
      }
    },
    outline: e.outline ? (light ? 'rgba(0,0,0,0.85)' : 'rgba(255,255,255,0.9)') : null
  };
}

/**
 * Distribute a partially streamed translation of `"p1\n\np2\n\n…"` over
 * `n` blocks. Paragraphs that have not arrived yet stay null. With a
 * single block everything streamed so far belongs to it.
 */
export function splitStreaming(text: string, n: number): (string | null)[] {
  const out: (string | null)[] = new Array(n).fill(null);
  if (n === 0) return out;
  const trimmed = text.replace(/^\s+/, '');
  if (!trimmed) return out;
  if (n === 1) {
    out[0] = trimmed.trim();
    return out;
  }
  const parts = trimmed.split(/\n[ \t]*\n/);
  for (let i = 0; i < Math.min(n, parts.length); i++) {
    const p = parts[i].trim();
    if (p) out[i] = p;
  }
  // More paragraphs than blocks means the translator split a paragraph;
  // fold the overflow into the last block rather than dropping text.
  if (parts.length > n) {
    out[n - 1] = parts
      .slice(n - 1)
      .map((p) => p.trim())
      .filter(Boolean)
      .join(' ');
  }
  return out;
}

/**
 * Room (image px) a single-row block may take to its right when its
 * translation is longer than the source: up to its own width again
 * (at least eight line heights),
 * stopping short of the next block on the same row and of `limitRight`
 * (the right edge of the captured area, in the blocks' coordinates).
 * Multi-row blocks keep their width so paragraphs keep their margins, and
 * vertical text its columns. A block in a table cell stays inside it.
 */
export function growRoom(blocks: LensBlock[], i: number, limitRight: number): number {
  const b = blocks[i];
  const [x, y, w, h] = b.bbox;
  // セルを満たす段落は伸長なし（bbox = セル）。
  if ((b.lines?.length ?? 1) > 1 || b.vertical || b.fills_cell || w <= 0) return 0;
  // 範囲の右端（ウィンドウ・画像の端）から文字 1 字分の手前まで：文字が端へ接触・欠損しない余白。
  let right = Math.min(limitRight - h, x + w + Math.max(w, h * 8));
  // セル内の段落はセルの右端（罫線）の手前まで。
  if (b.cell) right = Math.min(right, b.cell[0] + b.cell[2] - h * 0.2);
  blocks.forEach((o, j) => {
    const [ox, oy, ow, oh] = o.bbox;
    if (j === i || ow <= 0) return;
    if (ox >= x + w - 1 && oy < y + h && oy + oh > y) right = Math.min(right, ox - h * 0.4);
  });
  return Math.max(0, right - (x + w));
}

/**
 * Label group of a block (labels set in one font, see `size_group`), or
 * null. The height hint is part of the key: blocks of different
 * readings may carry the same group number.
 */
export function sizeGroupKey(b: LensBlock): string | null {
  return b.size_group == null ? null : `${b.size_group}:${b.line_height}`;
}

/** A painted box's group and the font size its translation fits at. */
export interface FittedSize {
  group: string | null;
  fit: number;
}

/**
 * One font size per label group, by box key: the smallest size a member
 * fits at, so every translation of the group fits at it. A member that
 * only fits far smaller (a much longer translation) is left out of the
 * group's size and keeps its own, so it does not shrink the rest.
 */
export function groupFontCaps(sizes: Map<string, FittedSize>): Map<string, number> {
  const groups = new Map<string, [string, number][]>();
  for (const [key, { group, fit }] of sizes) {
    if (group == null) continue;
    const members = groups.get(group) ?? [];
    members.push([key, fit]);
    groups.set(group, members);
  }
  const caps = new Map<string, number>();
  for (const members of groups.values()) {
    if (members.length < 2) continue;
    const fits = members.map(([, f]) => f).sort((a, b) => a - b);
    const median = fits[Math.floor(fits.length / 2)];
    const cap = Math.min(...fits.filter((f) => f >= median * 0.7));
    for (const [key] of members) caps.set(key, cap);
  }
  return caps;
}

/** The same sizes for the same boxes. */
export function sameCaps(a: Record<string, number>, b: Record<string, number>): boolean {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((k) => a[k] === b[k]);
}

export const rgb = (c: [number, number, number] | null | undefined, fallback: string) =>
  c ? `rgb(${c[0]}, ${c[1]}, ${c[2]})` : fallback;

/**
 * Where to put the action bar: below the selection if there is room,
 * otherwise above it, otherwise inside its bottom edge. Horizontally it
 * is clamped to the viewport.
 */
export function toolbarPosition(
  sel: CssRect,
  bar: { width: number; height: number },
  viewport: { width: number; height: number },
  gap = 10
): { left: number; top: number } {
  let top = sel.top + sel.height + gap;
  if (top + bar.height > viewport.height - gap) {
    top = sel.top - bar.height - gap;
    if (top < gap) top = Math.max(gap, sel.top + sel.height - bar.height - gap);
  }
  let left = sel.left + sel.width / 2 - bar.width / 2;
  left = Math.min(Math.max(gap, left), Math.max(gap, viewport.width - bar.width - gap));
  return { left, top };
}

/** Text for "copy all": translations (or sources) in reading order. */
export function joinedText(blocks: LensBlock[], which: 'translation' | 'source'): string {
  return blocks
    .map((b) => (which === 'translation' ? (b.translation ?? b.source) : b.source))
    .filter(Boolean)
    .join('\n\n');
}

/**
 * Apply a partially streamed translation to the blocks that were sent
 * to the translator. `streaming` lists the blocks of the current
 * request in order (a long capture is translated in parts). Without it,
 * blocks already in the target language or served from the translation
 * cache were left out of the request, so paragraphs map onto the
 * remaining blocks in order.
 */
export function applyStreaming(
  blocks: LensBlock[],
  text: string,
  streaming?: number[]
): LensBlock[] {
  const pending =
    streaming ??
    blocks.map((b, i) => (b.same_language || b.from_cache ? -1 : i)).filter((i) => i >= 0);
  const parts = splitStreaming(text, pending.length);
  const out = blocks.slice();
  pending.forEach((bi, k) => {
    if (parts[k] != null) out[bi] = { ...out[bi], translation: parts[k] };
  });
  return out;
}

/** Easy Japanese: a target-only variant of Japanese (PLaMo's `ja-easy`). */
export const EASY_JAPANESE = 'ja-easy';

/**
 * 言語名の自称（選択肢の表記、表示言語に非依存）。言語コード → 言語名。
 * `zh`：簡体・繁体の指定無しの中国語（地域付き指定の解決用）。
 */
const AUTONYMS: Record<string, string> = {
  ja: '日本語', // i18n-ignore 言語名の自称
  'ja-easy': 'やさしい日本語', // i18n-ignore 言語名の自称
  en: 'English',
  'zh-Hans': '简体中文', // i18n-ignore 言語名の自称
  'zh-Hant': '繁體中文', // i18n-ignore 言語名の自称
  zh: '中文', // i18n-ignore 言語名の自称
  ko: '한국어',
  fr: 'Français',
  de: 'Deutsch',
  es: 'Español',
  pt: 'Português',
  it: 'Italiano',
  ru: 'Русский',
  vi: 'Tiếng Việt',
  th: 'ไทย',
  id: 'Bahasa Indonesia'
};

/**
 * Target languages offered in the selector's toolbar. label は文言のキー ID
 * （表示時は `t()`／`languageLabel`）、name は言語名の自称（{@link languageAutonym}）。 `targetOnly`
 * entries are ways of writing a language, not languages a source text
 * or a glossary entry can be in: see {@link SOURCE_LANGUAGES}.
 */
export const LANGUAGES: { code: string; label: string; name: string; targetOnly?: boolean }[] = [
  { code: 'ja', label: 'language:japanese', name: AUTONYMS.ja },
  { code: EASY_JAPANESE, label: 'language:easy_japanese', name: AUTONYMS['ja-easy'], targetOnly: true },
  { code: 'en', label: 'language:english', name: AUTONYMS.en },
  { code: 'zh-Hans', label: 'language:chinese_simplified', name: AUTONYMS['zh-Hans'] },
  { code: 'zh-Hant', label: 'language:chinese_traditional', name: AUTONYMS['zh-Hant'] },
  { code: 'ko', label: 'language:korean', name: AUTONYMS.ko },
  { code: 'fr', label: 'language:french', name: AUTONYMS.fr },
  { code: 'de', label: 'language:german', name: AUTONYMS.de },
  { code: 'es', label: 'language:spanish', name: AUTONYMS.es },
  { code: 'pt', label: 'language:portuguese', name: AUTONYMS.pt },
  { code: 'it', label: 'language:italian', name: AUTONYMS.it },
  { code: 'ru', label: 'language:russian', name: AUTONYMS.ru },
  { code: 'vi', label: 'language:vietnamese', name: AUTONYMS.vi },
  { code: 'th', label: 'language:thai', name: AUTONYMS.th },
  { code: 'id', label: 'language:indonesian', name: AUTONYMS.id }
];

/** Languages a text can be written in (source pickers, glossary rows). */
export const SOURCE_LANGUAGES = LANGUAGES.filter((l) => !l.targetOnly);

/**
 * The language a target is written in: itself, or the base language of
 * a target-only variant (`ja-easy` → `ja`).
 */
export function writtenLanguage(code: string): string {
  const hit = LANGUAGES.find((l) => l.code === code);
  return hit?.targetOnly ? code.split('-')[0] : code;
}

/** 言語名のキー ID。地域付きの指定（en-US 等）は主言語で解決、未知の言語は空文字。 */
function languageKey(code: string | null | undefined): string {
  if (!code) return '';
  const exact = LANGUAGES.find((l) => l.code.toLowerCase() === code.toLowerCase());
  if (exact) return exact.label;
  const primary = code.split(/[-_]/)[0].toLowerCase();
  if (primary === 'zh') return 'language:chinese';
  return LANGUAGES.find((l) => l.code === primary)?.label ?? '';
}

/** 言語名の自称（表示言語に非依存、例：English・日本語）。地域付きの指定は主言語で解決、未知の言語は指定値のまま。 */
export function languageAutonym(code: string | null | undefined): string {
  if (!code) return '';
  const exact = LANGUAGES.find((l) => l.code.toLowerCase() === code.toLowerCase());
  if (exact) return exact.name;
  return AUTONYMS[code.split(/[-_]/)[0].toLowerCase()] ?? code;
}

/** 言語名（表示言語）。未知の言語は指定値のまま。 */
export function languageLabel(code: string | null | undefined): string {
  const key = languageKey(code);
  return key ? t(key) : (code ?? '');
}

/** 言語名（日本語、LLM プロンプト用）。未知の言語は空文字。 */
export function languageName(code: string | null | undefined): string {
  const key = languageKey(code);
  return key ? sourceText(key) : '';
}

/** True when every block was already in the target language. */
export function allSameLanguage(blocks: LensBlock[]): boolean {
  return blocks.length > 0 && blocks.every((b) => b.same_language);
}
