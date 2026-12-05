/**
 * ファイル翻訳の PDF：テキスト層の文字列片から行の組立（文書の読込器・Svelte・IPC へ非依存）。
 *
 * 文字列片は描画画像の画素座標（読込器の変換行列の適用後）。行は OCR の行と同一の形式
 * （`bbox` = `[x, y, w, h]`）で本体側の配置（段落の判定）へ引渡し。
 */

/** テキスト層の文字列片（描画画像の画素座標）。 */
export interface TextPiece {
  text: string;
  /** ベースラインの始点。 */
  x: number;
  y: number;
  /** 進行方向の幅。 */
  width: number;
  /** 文字の高さ（フォントサイズ）。 */
  size: number;
  /** 進行方向の角度（ラジアン、0：左→右の横書き）。 */
  angle: number;
  /** 縦書きのフォント。 */
  vertical?: boolean;
  /** 片の直後の改行。 */
  eol?: boolean;
  /** フォント名から判定した太さ・斜体（`fontStyleOf`）。 */
  font?: FontStyle;
}

/** フォント名から判定した書体の太さ・斜体。null：判定不可（画像からの推定値を使用）。 */
export interface FontStyle {
  weight: number | null;
  italic: boolean | null;
}

/** 本体側へ引渡す行（`bbox` = `[x, y, w, h]`）。 */
export interface PageLine {
  text: string;
  bbox: [number, number, number, number];
  /** 行を構成する文字列片（2 片以上の行のみ）。本体側で表の罫線の位置での分割に使用。 */
  parts?: LinePart[];
  /** 文字サイズ（描画画像の画素、行内の最大）。 */
  size?: number;
  /** 行の主体（文字数の最多）のフォントの太さ・斜体。判定不可の項目は省略。 */
  weight?: number;
  italic?: boolean;
}

/** 太さの表記（フォント名の語、TeX の書体名の接頭辞）と CSS の font-weight。先頭から順に照合。 */
const WEIGHTS: [RegExp, number][] = [
  [/thin|hairline/, 100],
  [/extra ?light|ultra ?light/, 200],
  [/light/, 300],
  [/semi ?bold|demi ?bold|demi\b/, 600],
  [/extra ?bold|ultra ?bold/, 800],
  [/black|heavy/, 900],
  [/bold|^cmb|^cmssbx/, 700],
  [/medium/, 500],
  [/regular|roman|book|normal|plain|^cmr|^cmss|^cmtt/, 400]
];
const ITALIC = /italic|oblique|slanted|^cmti|^cmsl|^cmmi|-(semi|demi|extra|ultra)?(bold|light|medium|black|heavy|book)?it$/;
/** 書体の情報を含まないフォント名（PDF 内部の連番・Type 3 等）。 */
const OPAQUE = /^(f|t|tt|c|r)\d+$|^type ?3|^font\d*$/;

/**
 * フォント名（例：`ABCDEF+Times-BoldItalic`、`CMBX10`）から太さ・斜体を判定。
 * 部分埋込みの接頭辞（6 文字＋`+`）は除外。書体の情報を含まない名前は判定不可（null）。
 */
export function fontStyleOf(name: string | undefined): FontStyle {
  const n = (name ?? '').replace(/^[A-Z]{6}\+/, '').toLowerCase().replace(/[_\s]+/g, ' ').trim();
  if (!n || OPAQUE.test(n)) return { weight: null, italic: null };
  const weight = WEIGHTS.find(([re]) => re.test(n))?.[1] ?? 400;
  return { weight, italic: ITALIC.test(n) };
}

/** 行の文字列片：連結時の空白を含む文字列と横方向の範囲（`x`〜`x + w`）。 */
export interface LinePart {
  text: string;
  x: number;
  w: number;
  /** 片の文字サイズ・太さ・斜体（表の罫線での分割後のセルごとの書式の判定用）。判定不可の項目は省略。 */
  size?: number;
  weight?: number;
  italic?: boolean;
}

/** 文字列片から行の構成片を作成。 */
function partOf(p: TextPiece, text: string): LinePart {
  const part: LinePart = { text, x: p.x, w: Math.max(p.width, 0), size: p.size };
  if (p.font?.weight != null) part.weight = p.font.weight;
  if (p.font?.italic != null) part.italic = p.font.italic;
  return part;
}

/** 文字の上端・下端（ベースライン基準、文字の高さの比）。 */
const ASCENT = 0.88;
const DESCENT = 0.24;
/** 同一行の判定：ベースラインの差の上限（文字の高さの比）。 */
const SAME_BASELINE = 0.4;
/** 同一行の判定：直前の片との間隔の上限（超過：段組・表の別の欄）。 */
const MAX_GAP = 2.5;
/** 片の重なりの許容（直前の片の終端より左の開始）。 */
const MAX_OVERLAP = 0.5;
/** 空白の補完：片の間隔の下限。 */
const SPACE_GAP = 0.2;
/** 横書きの判定：角度の許容。 */
const MAX_ANGLE = 0.1;

/** 空白を挿入しない文字（漢字・仮名・全角の記号等）。 */
const NO_SPACE = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\u3000-\u303f\uff00-\uffef]/u;

/** 片の連結時の空白の要否。 */
function needsSpace(before: string, after: string): boolean {
  const a = before.at(-1) ?? '';
  const b = after[0] ?? '';
  if (!a || !b || /\s/.test(a) || /\s/.test(b)) return false;
  return !NO_SPACE.test(a) && !NO_SPACE.test(b);
}

/** 上付き・下付きの判定：行の文字より小さく、行の上端・下端の付近に収まる片。 */
function inScript(line: Building, size: number, top: number, bottom: number): boolean {
  const slack = line.size * 0.35;
  return size < line.size * 0.85 && top >= line.top - slack && bottom <= line.bottom + slack;
}

interface Building {
  text: string;
  left: number;
  right: number;
  top: number;
  bottom: number;
  baseline: number;
  size: number;
  parts: LinePart[];
  /** 片のフォント（主体のフォントの判定、行の完成後に集計）。 */
  fonts: { font: FontStyle; size: number; chars: number }[];
}

/** テキスト層の組立結果。 */
export interface PageText {
  lines: PageLine[];
  /** 横書きの行の文字数。 */
  chars: number;
  /** 横書き以外（縦書き・回転）の文字数。 */
  otherChars: number;
  /** 判読不可の文字（置換文字・私用領域・制御文字）の数。 */
  badChars: number;
}

/** 判読不可の文字：フォントの文字対応表の欠落・破損で発生。 */
// eslint-disable-next-line no-control-regex -- 制御文字の検出が目的
const BAD = /[\ufffd\ue000-\uf8ff\u0000-\u0008\u000b\u000c\u000e-\u001f]/gu;

function countChars(s: string): number {
  return s.replace(/\s+/g, '').length;
}

/** 片のフォントの記録（フォント名の取得不可の片：判定不可として集計）。 */
const UNKNOWN_FONT: FontStyle = { weight: null, italic: null };
function countFont(line: Building, p: TextPiece): void {
  line.fonts.push({ font: p.font ?? UNKNOWN_FONT, size: p.size, chars: countChars(p.text) });
}

/** 行の主体（文字数の最多）のフォント。上付き・下付き等の小さな片（完成後の行の最大の文字サイズ基準）は対象外。 */
function mainFont(line: Building): FontStyle | undefined {
  const votes = new Map<string, { font: FontStyle; chars: number }>();
  for (const f of line.fonts) {
    if (f.size < line.size * 0.85) continue;
    const key = `${f.font.weight}:${f.font.italic}`;
    const entry = votes.get(key) ?? { font: f.font, chars: 0 };
    entry.chars += f.chars;
    votes.set(key, entry);
  }
  return [...votes.values()].sort((a, b) => b.chars - a.chars)[0]?.font;
}

/** 文字列片（読込器の出力順）から行を組立。 */
export function buildLines(pieces: TextPiece[]): PageText {
  const lines: PageLine[] = [];
  let chars = 0;
  let otherChars = 0;
  let badChars = 0;
  let cur: Building | null = null;

  const close = () => {
    if (!cur) return;
    const text = cur.text.replace(/\s+/g, ' ').trim();
    if (text) {
      const bbox: PageLine['bbox'] = [cur.left, cur.top, cur.right - cur.left, cur.bottom - cur.top];
      const line: PageLine = cur.parts.length > 1 ? { text, bbox, parts: cur.parts } : { text, bbox };
      line.size = cur.size;
      const main = mainFont(cur);
      if (main?.weight != null) line.weight = main.weight;
      if (main?.italic != null) line.italic = main.italic;
      lines.push(line);
      chars += countChars(text);
      badChars += text.match(BAD)?.length ?? 0;
    }
    cur = null;
  };

  for (const p of pieces) {
    const valid = [p.x, p.y, p.width, p.size, p.angle].every(Number.isFinite) && p.size > 0;
    if (!p.text || !valid) {
      if (p.eol) close();
      continue;
    }
    if (p.vertical || Math.abs(p.angle) > MAX_ANGLE) {
      otherChars += countChars(p.text);
      continue;
    }
    const top = p.y - p.size * ASCENT;
    const bottom = p.y + p.size * DESCENT;
    const right = p.x + Math.max(p.width, 0);
    const c: Building | null = cur;
    const joins =
      c !== null &&
      (Math.abs(p.y - c.baseline) <= Math.max(c.size, p.size) * SAME_BASELINE || inScript(c, p.size, top, bottom)) &&
      p.x >= c.right - c.size * MAX_OVERLAP &&
      p.x - c.right <= Math.max(c.size, p.size) * MAX_GAP;
    if (c && joins) {
      const gap = p.x - c.right;
      const space = gap > Math.min(c.size, p.size) * SPACE_GAP && needsSpace(c.text, p.text) ? ' ' : '';
      c.text += space + p.text;
      c.parts.push(partOf(p, space + p.text));
      c.left = Math.min(c.left, p.x);
      c.right = Math.max(c.right, right);
      c.top = Math.min(c.top, top);
      c.bottom = Math.max(c.bottom, bottom);
      c.size = Math.max(c.size, p.size);
      countFont(c, p);
    } else {
      close();
      cur = {
        text: p.text,
        left: p.x,
        right,
        top,
        bottom,
        baseline: p.y,
        size: p.size,
        parts: [partOf(p, p.text)],
        fonts: []
      };
      countFont(cur, p);
    }
    if (p.eol) close();
  }
  close();
  return { lines, chars, otherChars, badChars };
}

/** 文字方向の判定に必要な文字数の下限（未満：回転なし）。 */
const MIN_TURN_CHARS = 20;

/**
 * 文字の大半を左→右の横書きへ揃える回転（時計回り、0・90・180・270 度）。
 * 縦書きのフォントは対象外。横書き（回転 0）の文字数以下の場合は 0。
 */
export function uprightTurn(pieces: readonly TextPiece[]): number {
  const counts = [0, 0, 0, 0];
  for (const p of pieces) {
    if (p.vertical || !p.text || !Number.isFinite(p.angle)) continue;
    const quarter = Math.round(p.angle / (Math.PI / 2));
    // 90 度単位からの逸脱（斜体の文字・斜めの注記）は対象外
    if (Math.abs(p.angle - (quarter * Math.PI) / 2) > MAX_ANGLE) continue;
    counts[(((-quarter) % 4) + 4) % 4] += countChars(p.text);
  }
  let best = 0;
  for (let i = 1; i < 4; i++) if (counts[i] > counts[best]) best = i;
  return best !== 0 && counts[best] >= MIN_TURN_CHARS && counts[best] > counts[0] ? best * 90 : 0;
}

/** 判読不可の文字の比率の上限（超過：テキスト層を破棄し OCR）。 */
const MAX_BAD_RATIO = 0.05;

/**
 * 翻訳へ使用するテキスト層の行。空：テキスト層の無いページ（スキャン画像等）・
 * 判読不可の文字の多いページ・縦書き主体のページ（OCR で読取り）。
 */
export function usableLines(page: PageText): PageLine[] {
  if (page.chars === 0) return [];
  if (page.badChars > page.chars * MAX_BAD_RATIO) return [];
  if (page.otherChars > page.chars) return [];
  return page.lines;
}

/** 描画の倍率：長辺を `side` 画素へ（倍率は 0.5〜4）。 */
export function renderScale(width: number, height: number, side = 2000): number {
  const longest = Math.max(width, height);
  if (!(longest > 0)) return 1;
  return Math.min(4, Math.max(0.5, side / longest));
}

/** 前ページの末尾の原文・訳文（翻訳の文脈）。文字数の上限まで新しい順に採用。 */
export function contextTail(
  blocks: readonly { source: string; translation?: string | null; same_language?: boolean }[],
  limit = 1200
): [string, string][] {
  const out: [string, string][] = [];
  let used = 0;
  for (let i = blocks.length - 1; i >= 0; i--) {
    const b = blocks[i];
    if (b.translation == null || b.same_language) continue;
    used += b.source.length;
    if (used > limit && out.length > 0) break;
    out.unshift([b.source, b.translation]);
  }
  return out;
}

/** 全ブロックの翻訳の完了（同一言語のブロックを含む）。途中の失敗で未翻訳のブロックが残る結果は false。 */
export function isComplete(result: {
  blocks?: readonly { translation?: string | null; same_language?: boolean }[] | null;
}): boolean {
  return (result.blocks ?? []).every((b) => b.same_language || b.translation != null);
}
