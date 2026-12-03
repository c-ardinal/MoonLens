/**
 * Lay a translation over the rows of its source block, the way an
 * in-place (Lens-style) translator does: the translated text runs along
 * the original line positions, keeps their indents and spacing, and uses
 * the largest font that still fits. Pure; the caller supplies text
 * measurement so this runs (and is tested) without a DOM.
 */

/** A source row in CSS px, relative to the block's box. */
export interface Row {
  left: number;
  top: number;
  width: number;
  height: number;
  /**
   * Right edge (from the box's left) the text of this row may reach,
   * when something that is not text (a picture) stands beside the row.
   */
  limit?: number;
}

/** One laid-out line of the translation, relative to the block's box. */
export interface FlowLine {
  text: string;
  left: number;
  top: number;
  width: number;
  height: number;
  /** Width of the text itself at the chosen font size. */
  textWidth: number;
}

export interface FlowResult {
  fontSize: number;
  lines: FlowLine[];
  /** The text did not fit the source rows and was spread over the box. */
  overflow: boolean;
  /**
   * Vertical writing (縦書き): each line is a column, right to left;
   * `textWidth` is the text's length down the column.
   */
  vertical?: boolean;
}

export interface FlowOptions {
  /** Box (mask) size in CSS px. */
  width: number;
  height: number;
  /** Source rows inside the box, top to bottom. Empty: one row = box. */
  rows: Row[];
  align: 'left' | 'center' | 'right';
  maxFont: number;
  minFont?: number;
  /** Width of `text` at a font size of 1 px. */
  measure: (text: string) => number;
  /** Line height (× font size) used when lines are spread over the box. */
  lineHeight?: number;
  /**
   * Extra width (CSS px) the text may take to the right of the box before
   * the font shrinks. Lets a short label whose translation is longer keep
   * its size, like an in-place translator widens the mask.
   */
  grow?: number;
  /**
   * Largest font a shorter translation may enlarge to when it fills its
   * block (default: FILL_GROW × `maxFont`). A size shared by a group (a
   * table column) caps it, so a short member does not outgrow the rest.
   */
  fillMax?: number;
}

/** Characters that must not start a line (Japanese kinsoku + Latin). */
// i18n-ignore（禁則処理の文字集合）
const NO_START = new Set(
  Array.from(
    // i18n-ignore
    '、。，．,.:;!?！？：；・…‥ー〜～）)]｝}」』】〕〉》〙〗’”ゝゞヽヾぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹㇺㇻㇼㇽㇾㇿ々〻%％'
  )
);
/** Characters that must not end a line. */
// i18n-ignore
const NO_END = new Set(Array.from('（([｛{「『【〔〈《〘〖‘“'));

/** How much a shorter translation may enlarge its font to fill its block. */
const FILL_GROW = 1.25;
/** Tightest line pitch (× font size) of a filled block, unless the source is tighter. */
const FILL_LINE_HEIGHT = 1.4;
/** Widest line pitch (× font size) a filled block spreads to, unless the source is wider. */
const FILL_MAX_LINE_HEIGHT = 2.5;

const isSpace = (s: string) => /^\s+$/.test(s);
const isCjk = (c: string) =>
  /[\u3000-ヿ㐀-䶿一-鿿豈-﫿＀-￯가-힯]/.test(c);

/**
 * Break opportunities: words for spaced scripts, single characters for
 * CJK (phrases when Intl.Segmenter is available), with kinsoku applied
 * by gluing forbidden characters to their neighbour.
 */
export function tokenize(text: string): string[] {
  const raw: string[] = [];
  const Seg = (Intl as unknown as { Segmenter?: typeof Intl.Segmenter }).Segmenter;
  if (Seg) {
    const seg = new Seg('ja', { granularity: 'word' });
    for (const s of seg.segment(text)) raw.push(s.segment);
  } else {
    for (const m of text.matchAll(/\s+|[A-Za-z0-9À-ɏ'’-]+|./gsu)) raw.push(m[0]);
  }
  // Split long CJK words so they can wrap like running text would.
  const split: string[] = [];
  for (const t of raw) {
    const chars = Array.from(t);
    if (chars.length > 1 && chars.every(isCjk)) split.push(...chars);
    else split.push(t);
  }
  const out: string[] = [];
  for (const t of split) {
    const first = Array.from(t)[0] ?? '';
    const prev = out[out.length - 1];
    const prevLast = prev ? Array.from(prev).pop() ?? '' : '';
    if (prev != null && !isSpace(prev) && !isSpace(t) && (NO_START.has(first) || NO_END.has(prevLast))) {
      out[out.length - 1] = prev + t;
    } else {
      out.push(t);
    }
  }
  return out;
}

/**
 * Greedy line breaking: `widthOf(i)` is the room on line i (CSS px)
 * and `w(token)` a token's width at the current font size. Returns the
 * lines' text. A token wider than a line is split by character.
 */
export function breakLines(
  tokens: string[],
  widthOf: (line: number) => number,
  w: (token: string) => number
): string[] {
  const lines: string[] = [];
  let cur = '';
  let curW = 0;
  // Width of trailing spaces on `cur`; they do not count toward fit.
  let trail = 0;
  const flush = () => {
    lines.push(cur.trimEnd());
    cur = '';
    curW = 0;
    trail = 0;
  };
  const push = (t: string) => {
    const tw = w(t);
    if (isSpace(t)) {
      if (cur) {
        cur += t;
        curW += tw;
        trail += tw;
      }
      return;
    }
    const room = widthOf(lines.length);
    if (!cur || curW + tw <= room + 0.01) {
      if (!cur && tw > room + 0.01 && Array.from(t).length > 1) {
        for (const c of Array.from(t)) push(c);
        return;
      }
      cur += t;
      curW += tw;
      trail = 0;
      return;
    }
    curW -= trail;
    flush();
    push(t);
  };
  for (const t of tokens) push(t);
  if (cur.trim()) flush();
  return lines;
}

/**
 * Lay out `text` over the source rows. Tries the largest font first:
 * the translation fits when it needs no more lines than the source has
 * rows. Otherwise the lines are spread evenly over the whole box.
 */
export function flowLayout(text: string, o: FlowOptions): FlowResult {
  const minFont = o.minFont ?? 7;
  const lh = o.lineHeight ?? 1.15;
  const rows: Row[] = o.rows.length > 0 ? o.rows : [{ left: 0, top: 0, width: o.width, height: o.height }];
  const tokens = tokenize(text.replace(/\s*\n\s*/g, ' ').trim());
  const unit = new Map<string, number>();
  const unitW = (t: string) => {
    let v = unit.get(t);
    if (v == null) {
      v = o.measure(t);
      unit.set(t, v);
    }
    return v;
  };
  // Room on each source row: left-aligned rows keep their indent and run
  // to the block's right edge; centred / right-aligned text gets the
  // full width.
  const grow = o.align === 'left' ? Math.max(0, o.grow ?? 0) : 0;
  const right = Math.max(...rows.map((r) => r.left + r.width), o.width) + grow;
  const rowLeft = (r: Row) => (o.align === 'left' ? r.left : 0);
  // A row beside a picture ends at the picture.
  const rowRight = (r: Row) => (r.limit == null ? right : Math.min(right, Math.max(r.limit, r.left + r.width)));
  const rowRoom = (i: number) => (i < rows.length ? rowRight(rows[i]) - rowLeft(rows[i]) : o.width);
  // Lines spread over the box stay clear of every picture beside it.
  const spreadWidth = Math.min(o.width, ...rows.map((r) => (r.limit == null ? o.width : rowRight(r))));
  const textWidth = (t: string, fs: number) => o.measure(t) * fs;

  const place = (lines: string[], fs: number, overflow: boolean): FlowResult => {
    if (!overflow) {
      return {
        fontSize: fs,
        overflow,
        lines: lines.map((t, i) => {
          const r = rows[i];
          const left = rowLeft(r);
          const width = Math.min(rowRight(r), o.width) - left;
          return { text: t, left, top: r.top, width, height: r.height, textWidth: textWidth(t, fs) };
        })
      };
    }
    // Never tighter than a readable line height: if even the smallest
    // font does not fit, the last lines run past the box (the renderer
    // clips them) instead of overlapping.
    const pitch = Math.max(o.height / Math.max(1, lines.length), fs * lh);
    return {
      fontSize: fs,
      overflow,
      lines: lines.map((t, i) => ({
        text: t,
        left: 0,
        top: i * pitch,
        width: spreadWidth,
        height: pitch,
        textWidth: textWidth(t, fs)
      }))
    };
  };

  /**
   * Spread `n` lines over the source rows: the first line sits on the
   * first row, the last on the last row, the rest evenly between. Each
   * line gets the room of the source rows its text overlaps, so a line
   * beside a picture still ends at the picture.
   */
  const first = rows[0];
  const last = rows[rows.length - 1];
  const c0 = first.top + first.height / 2;
  const c1 = last.top + last.height / 2;
  const srcPitch = (c1 - c0) / Math.max(1, rows.length - 1);
  // Band of each row, split halfway between neighbours.
  const bandTop = rows.map((r, i) => (i === 0 ? -Infinity : (rows[i - 1].top + rows[i - 1].height + r.top) / 2));
  const bandBottom = rows.map((r, i) =>
    i === rows.length - 1 ? Infinity : (r.top + r.height + rows[i + 1].top) / 2
  );
  // Pitch of `n` filled lines; a very short translation stops spreading
  // at FILL_MAX_LINE_HEIGHT and leaves the last rows empty instead.
  const fillPitch = (n: number, fs: number) =>
    n > 1 ? Math.min((c1 - c0) / (n - 1), Math.max(srcPitch, fs * FILL_MAX_LINE_HEIGHT)) : 0;
  const slot = (i: number, n: number, fs: number) => {
    const pitch = fillPitch(n, fs);
    const c = n > 1 ? c0 + i * pitch : c0;
    const half = (fs * 1.2) / 2;
    // Right edge: the nearest one of every row the text overlaps.
    let edge = Infinity;
    let at = 0;
    rows.forEach((r, j) => {
      if (bandTop[j] <= c + half && bandBottom[j] >= c - half) edge = Math.min(edge, rowRight(r));
      if (bandTop[j] <= c && bandBottom[j] >= c) at = j;
    });
    const left = rowLeft(rows[at]);
    const height = n > 1 ? pitch : first.height;
    return { left, room: Math.min(edge, rowRight(rows[at])) - left, top: c - height / 2, height };
  };
  // Room of each slot, computed once per line count and font size:
  // breakLines asks for it once per token.
  const fillLines = (fs: number, n: number) => {
    const rooms: number[] = [];
    const room = (i: number) => (rooms[i] ??= slot(i, n, fs).room);
    const lines = breakLines(tokens, room, (t) => unitW(t) * fs);
    // breakLines lets a single character overflow a too narrow line;
    // an enlarged font must not run into a picture that way.
    const fits = lines.every((t, i) => textWidth(t, fs) <= room(i) + 0.01);
    return { lines, fits };
  };
  const widest = Math.max(...rows.map((_, i) => rowRoom(i)));
  const total = tokens.reduce((w, t) => w + (isSpace(t) ? 0 : unitW(t)), 0);
  /**
   * Largest font (up to FILL_GROW × the source size) whose lines, spread
   * over the source rows, reach the last row and keep a comfortable
   * pitch. A translation too short to reach it at any size gets the
   * largest font and the widest pitch instead.
   */
  const fill = (fs0: number, base: string[]): FlowResult => {
    const top = Math.max(fs0, Math.floor(Math.min(fs0 * FILL_GROW, o.fillMax ?? Infinity) * 2) / 2);
    type Fill = { fs: number; lines: string[]; n: number };
    let best: Fill | null = null;
    let short: Fill | null = null;
    for (let fs = top; fs >= fs0 && !best; fs -= 0.5) {
      // Fewest lines the text needs at this size along the spread slots.
      // No line holds more than the widest row, so fewer lines never fit.
      for (let n = Math.max(1, Math.ceil((total * fs) / widest)); n <= rows.length * 2; n++) {
        const pitch = n > 1 ? fillPitch(n, fs) : Infinity;
        // More lines only get tighter.
        if (pitch + 0.01 < Math.min(fs * FILL_LINE_HEIGHT, srcPitch)) break;
        const { lines, fits } = fillLines(fs, n);
        if (lines.length > n || !fits) continue;
        // The last line sits on the last row only when every slot is used.
        const reaches = n > 1 && lines.length === n && pitch + 0.01 >= (c1 - c0) / (n - 1);
        if (reaches) {
          best = { fs, lines, n };
          break;
        }
        // More lines may still reach the last row at this size.
        short ??= { fs, lines, n };
      }
    }
    best ??= short;
    if (!best) return place(base, fs0, false);
    const { fs, lines, n } = best;
    return {
      fontSize: fs,
      overflow: false,
      lines: lines.map((t, i) => {
        const s = slot(i, n, fs);
        const width = Math.min(s.left + s.room, o.width) - s.left;
        return { text: t, left: s.left, top: s.top, width, height: s.height, textWidth: textWidth(t, fs) };
      })
    };
  };

  const start = Math.max(minFont, Math.floor(o.maxFont * 2) / 2);
  const along = (fs: number) => breakLines(tokens, rowRoom, (t) => unitW(t) * fs);
  const spread = (fs: number) => breakLines(tokens, () => spreadWidth, (t) => unitW(t) * fs);
  let rowsFs: number | null = null;
  for (let fs = start; fs >= minFont; fs -= 0.5) {
    if (along(fs).length <= rows.length) {
      rowsFs = fs;
      break;
    }
  }
  if (rowsFs === start) {
    const lines = along(start);
    // A shorter translation fills the source block instead of leaving
    // its last rows empty (Lens style): larger font, wider pitch.
    if (lines.length < rows.length && rows.length > 1) return fill(start, lines);
    return place(lines, start, false);
  }
  let spreadFs: number | null = null;
  for (let fs = start; fs > (rowsFs ?? minFont - 0.5); fs -= 0.5) {
    if (fs * lh * spread(fs).length <= o.height + 0.5) {
      spreadFs = fs;
      break;
    }
  }
  // Keep the source rows unless that costs more than a fifth of the
  // font size compared with spreading the lines over the whole box.
  if (rowsFs != null && (spreadFs == null || rowsFs >= spreadFs * 0.8)) {
    return place(along(rowsFs), rowsFs, false);
  }
  if (spreadFs != null) return place(spread(spreadFs), spreadFs, true);
  const full = breakLines(tokens, () => spreadWidth, (t) => unitW(t) * minFont);
  return place(full, minFont, true);
}

/**
 * Largest font (CSS px) at which the longest word of `text` fits `width`:
 * a translation written across a narrow box (a speech balloon) shrinks
 * rather than break a word apart.
 */
export function wordCap(text: string, width: number, measure: (t: string) => number): number {
  const longest = Math.max(0, ...tokenize(text).filter((t) => !isSpace(t)).map(measure));
  return longest > 0 ? width / longest : Infinity;
}

/** True when `text` is mostly Japanese or Chinese, written vertically as well. */
export function writesVertically(text: string): boolean {
  let cjk = 0;
  let other = 0;
  for (const c of text) {
    if (/[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]/u.test(c)) cjk++;
    else if (/\p{L}/u.test(c)) other++;
  }
  return cjk > 0 && cjk >= other;
}

/**
 * {@link flowLayout} down the columns of vertical text (縦書き). `o.rows`
 * are the source columns, right to left, in the box's coordinates. The
 * columns are turned into rows (right to left becomes top to bottom, the
 * top of a column its left edge), laid out as rows, and turned back.
 * Widths are measured as in horizontal text: full-width characters
 * advance by the same amount in both directions.
 */
export function flowColumns(text: string, o: FlowOptions): FlowResult {
  const turned = flowLayout(text, {
    ...o,
    width: o.height,
    height: o.width,
    grow: 0,
    rows: o.rows.map((c) => ({ left: c.top, top: o.width - (c.left + c.width), width: c.height, height: c.width }))
  });
  // Columns that run past the box's left edge (text that does not fit
  // even at the smallest font) are dropped, as rows past its bottom are
  // clipped in horizontal text.
  return {
    ...turned,
    vertical: true,
    lines: turned.lines
      .map((l) => ({
        text: l.text,
        left: o.width - (l.top + l.height),
        top: l.left,
        width: l.height,
        height: l.width,
        textWidth: l.textWidth
      }))
      .filter((l) => l.left >= -l.width / 2)
  };
}
