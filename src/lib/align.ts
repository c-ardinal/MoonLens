/**
 * 原文・訳文の語句対応：表示単位（語句）の分割と、語句同士の対応付け。
 * 対応の算出（語のトークン単位）はバックエンド（`src-tauri/src/align`）。
 */

/** 文字列内の範囲（UTF-16 位置、終了は含まない）。 */
export interface Span {
  start: number;
  end: number;
}

/** 対応付けの単位とする原文・訳文の範囲の組（行・文単位）。 */
export interface PairRange {
  source: Span;
  target: Span;
}

/** バックエンドの対応：`[原文開始, 原文終了, 訳文開始, 訳文終了]`（組の部分文字列内の位置）。 */
export type TokenLink = [number, number, number, number];

const HIRAGANA_ONLY = /^[぀-ゟー]+$/;
const JAPANESE = /[぀-ヿ㐀-鿿]/;

type SegmenterCtor = new (
  locale?: string,
  options?: { granularity: 'word' | 'sentence' }
) => { segment(text: string): Iterable<{ segment: string; index: number; isWordLike?: boolean }> };

function segmenter(): SegmenterCtor | null {
  return (Intl as unknown as { Segmenter?: SegmenterCtor }).Segmenter ?? null;
}

/**
 * 語句単位：語（Intl.Segmenter の単語）。日本語は直後に続くひらがな（助詞・活用語尾等）を前の語へ結合し、
 * 文節相当（「英語を」「勉強しています」）へ拡張。
 */
export function phraseUnits(text: string, span: Span = { start: 0, end: text.length }): Span[] {
  const part = text.slice(span.start, span.end);
  const Seg = segmenter();
  const units: Span[] = [];
  if (!Seg) {
    for (const m of part.matchAll(/[\p{L}\p{N}]+/gu)) {
      const start = span.start + (m.index ?? 0);
      units.push({ start, end: start + m[0].length });
    }
    return units;
  }
  const ja = JAPANESE.test(part);
  for (const s of new Seg(ja ? 'ja' : undefined, { granularity: 'word' }).segment(part)) {
    if (!s.isWordLike) continue;
    const start = span.start + s.index;
    const end = start + s.segment.length;
    const prev = units[units.length - 1];
    if (ja && prev && prev.end === start && HIRAGANA_ONLY.test(s.segment)) prev.end = end;
    else units.push({ start, end });
  }
  return units;
}

function lineSpans(text: string): Span[] {
  const out: Span[] = [];
  let start = 0;
  for (const line of text.split('\n')) {
    out.push({ start, end: start + line.length });
    start += line.length + 1;
  }
  return out;
}

function sentenceSpans(text: string): Span[] {
  const Seg = segmenter();
  if (!Seg) return [{ start: 0, end: text.length }];
  return Array.from(new Seg(undefined, { granularity: 'sentence' }).segment(text), (s) => ({
    start: s.index,
    end: s.index + s.segment.length
  }));
}

const blank = (text: string, s: Span) => !text.slice(s.start, s.end).trim();

/**
 * 対応付けの組：行数が一致すれば行単位（行単位の翻訳と同一）、次に文の数が一致すれば文単位、
 * それ以外は全体で 1 組。空の行・文は除外。
 */
export function pairRanges(source: string, target: string): PairRange[] {
  for (const split of [lineSpans, sentenceSpans]) {
    const a = split(source).filter((s) => !blank(source, s));
    const b = split(target).filter((s) => !blank(target, s));
    if (a.length > 1 && a.length === b.length) return a.map((s, i) => ({ source: s, target: b[i] }));
  }
  if (!source.trim() || !target.trim()) return [];
  return [{ source: { start: 0, end: source.length }, target: { start: 0, end: target.length } }];
}

const overlaps = (u: Span, start: number, end: number) => u.start < end && start < u.end;

/**
 * 語句同士の対応：トークンの対応（組内の位置）を、重なる語句の組へ変換。
 * 戻り値は `[原文の語句番号, 訳文の語句番号]`（重複無し）。
 */
export function unitLinks(
  sourceUnits: Span[],
  targetUnits: Span[],
  pair: PairRange,
  links: TokenLink[]
): [number, number][] {
  const out = new Set<string>();
  const result: [number, number][] = [];
  for (const [a0, a1, b0, b1] of links) {
    const sa = pair.source.start + a0;
    const sb = pair.source.start + a1;
    const ta = pair.target.start + b0;
    const tb = pair.target.start + b1;
    sourceUnits.forEach((u, i) => {
      if (!overlaps(u, sa, sb)) return;
      targetUnits.forEach((v, j) => {
        if (!overlaps(v, ta, tb)) return;
        const key = `${i}:${j}`;
        if (out.has(key)) return;
        out.add(key);
        result.push([i, j]);
      });
    });
  }
  return result;
}

/** 表示用の分割：語句（`unit` は語句番号）と語句以外（`unit` は -1）。 */
export function pieces(text: string, units: Span[]): { text: string; unit: number }[] {
  const out: { text: string; unit: number }[] = [];
  let at = 0;
  units.forEach((u, i) => {
    if (u.start > at) out.push({ text: text.slice(at, u.start), unit: -1 });
    out.push({ text: text.slice(u.start, u.end), unit: i });
    at = u.end;
  });
  if (at < text.length) out.push({ text: text.slice(at), unit: -1 });
  return out;
}
