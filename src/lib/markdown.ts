/**
 * Markdown の解析（内容説明など LLM 出力の表示用）。HTML は生成せず構文木のみ返却し、
 * 表示側（`Markdown.svelte`）がテキストとして描画：生の HTML・スクリプトは文字列のまま表示。
 *
 * 対応範囲：見出し、段落（改行は保持）、箇条書き・番号付き（入れ子可）、引用、コード
 * （ブロック・行内）、区切り線、表、強調・斜体・取消線、リンク（表示文字のみ）。
 */

export type Inline =
  | { type: 'text'; text: string }
  | { type: 'break' }
  | { type: 'code'; text: string }
  | { type: 'strong'; children: Inline[] }
  | { type: 'em'; children: Inline[] }
  | { type: 'del'; children: Inline[] }
  | { type: 'link'; children: Inline[] };

export type Align = 'left' | 'center' | 'right' | null;

export type Block =
  | { type: 'heading'; level: number; children: Inline[] }
  | { type: 'paragraph'; children: Inline[] }
  | { type: 'list'; ordered: boolean; start: number; items: Block[][] }
  | { type: 'quote'; children: Block[] }
  | { type: 'code'; text: string }
  | { type: 'rule' }
  | { type: 'table'; align: Align[]; head: Inline[][]; rows: Inline[][][] };

const FENCE = /^ {0,3}(`{3,}|~{3,})/;
const HEADING = /^ {0,3}(#{1,6})(?:\s+(.*?))?\s*$/;
const RULE = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/;
const QUOTE = /^ {0,3}>\s?(.*)$/;
const ITEM = /^(\s*)([-*+]|(\d{1,9})[.)])(?:\s+(.*)|\s*)$/;
const DELIMITER_ROW = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

const blank = (line: string) => line.trim() === '';
const indentOf = (line: string) => line.match(/^\s*/)![0].replace(/\t/g, '    ').length;

/** 表の 1 行をセルへ分割（両端の `|` は省略可、`\|` はセル内の文字）。 */
function cells(line: string): string[] {
  let s = line.trim();
  if (s.startsWith('|')) s = s.slice(1);
  if (s.endsWith('|') && !s.endsWith('\\|')) s = s.slice(0, -1);
  const out: string[] = [];
  let cur = '';
  for (let i = 0; i < s.length; i++) {
    if (s[i] === '\\' && s[i + 1] === '|') {
      cur += '|';
      i++;
    } else if (s[i] === '|') {
      out.push(cur.trim());
      cur = '';
    } else cur += s[i];
  }
  out.push(cur.trim());
  return out;
}

function isTableStart(lines: string[], i: number): boolean {
  return (
    i + 1 < lines.length &&
    lines[i].includes('|') &&
    DELIMITER_ROW.test(lines[i + 1]) &&
    lines[i + 1].includes('-') &&
    cells(lines[i]).length === cells(lines[i + 1]).length
  );
}

/** 段落を中断する行（新たなブロックの開始）。 */
function startsBlock(lines: string[], i: number): boolean {
  const line = lines[i];
  return (
    FENCE.test(line) ||
    HEADING.test(line) ||
    RULE.test(line) ||
    QUOTE.test(line) ||
    ITEM.test(line) ||
    isTableStart(lines, i)
  );
}

function parseLines(lines: string[]): Block[] {
  const blocks: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (blank(line)) {
      i++;
      continue;
    }
    const fence = line.match(FENCE);
    if (fence) {
      const mark = fence[1];
      const body: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith(mark)) body.push(lines[i++]);
      i++;
      blocks.push({ type: 'code', text: body.join('\n') });
      continue;
    }
    // 区切り線は見出し・箇条書きより優先（`---`・`* * *`）
    if (RULE.test(line)) {
      blocks.push({ type: 'rule' });
      i++;
      continue;
    }
    const heading = line.match(HEADING);
    if (heading) {
      const text = (heading[2] ?? '').replace(/\s+#+\s*$/, '');
      blocks.push({ type: 'heading', level: heading[1].length, children: parseInline(text) });
      i++;
      continue;
    }
    if (QUOTE.test(line)) {
      const body: string[] = [];
      while (i < lines.length && !blank(lines[i])) {
        const q = lines[i].match(QUOTE);
        body.push(q ? q[1] : lines[i]);
        i++;
      }
      blocks.push({ type: 'quote', children: parseLines(body) });
      continue;
    }
    if (isTableStart(lines, i)) {
      const head = cells(line);
      const align = cells(lines[i + 1]).map((c): Align => {
        const l = c.startsWith(':');
        const r = c.endsWith(':');
        return l && r ? 'center' : r ? 'right' : l ? 'left' : null;
      });
      i += 2;
      const rows: Inline[][][] = [];
      while (i < lines.length && !blank(lines[i]) && lines[i].includes('|')) {
        const row = cells(lines[i++]);
        rows.push(head.map((_, c) => parseInline(row[c] ?? '')));
      }
      blocks.push({ type: 'table', align, head: head.map((c) => parseInline(c)), rows });
      continue;
    }
    if (ITEM.test(line)) {
      i = parseList(lines, i, blocks);
      continue;
    }
    const body: string[] = [line.trim()];
    i++;
    while (i < lines.length && !blank(lines[i]) && !startsBlock(lines, i)) body.push(lines[i++].trim());
    blocks.push({ type: 'paragraph', children: parseInline(body.join('\n')) });
  }
  return blocks;
}

/** `lines[i]` から始まる一連の項目を解析し、次の未処理行を返却。 */
function parseList(lines: string[], i: number, out: Block[]): number {
  const first = lines[i].match(ITEM)!;
  const indent = indentOf(first[1]);
  const ordered = first[3] !== undefined;
  const start = ordered ? Number(first[3]) : 1;
  const items: Block[][] = [];
  while (i < lines.length) {
    const m = lines[i].match(ITEM);
    if (!m || indentOf(m[1]) !== indent || (m[3] !== undefined) !== ordered) break;
    // 本文の字下げ：これ以上の字下げの行は当該項目の続き（入れ子の箇条書きなど）
    const body: string[] = [m[4] ?? ''];
    i++;
    while (i < lines.length) {
      const line = lines[i];
      if (blank(line)) {
        // 空行の後：字下げした行が続く場合のみ当該項目の続き
        let next = i + 1;
        while (next < lines.length && blank(lines[next])) next++;
        if (next < lines.length && indentOf(lines[next]) > indent && !isSibling(lines[next], indent)) {
          body.push('');
          i++;
          continue;
        }
        break;
      }
      if (indentOf(line) > indent) {
        body.push(line.slice(Math.min(indentOf(line), indent + 2)).replace(/^\s{0,2}/, ''));
        i++;
        continue;
      }
      // 字下げのない後続行：新たなブロックの開始でなければ段落の続き
      if (startsBlock(lines, i)) break;
      body.push(line.trim());
      i++;
    }
    items.push(parseLines(dedent(body)));
    // 項目間の空行
    let next = i;
    while (next < lines.length && blank(lines[next])) next++;
    if (next < lines.length && isSibling(lines[next], indent, ordered)) i = next;
  }
  out.push({ type: 'list', ordered, start, items });
  return i;
}

function isSibling(line: string, indent: number, ordered?: boolean): boolean {
  const m = line.match(ITEM);
  if (!m || indentOf(m[1]) !== indent) return false;
  return ordered === undefined || (m[3] !== undefined) === ordered;
}

/** 共通の字下げを除去（先頭行は除外：項目記号の直後の本文）。 */
function dedent(body: string[]): string[] {
  const rest = body.slice(1).filter((l) => !blank(l));
  if (rest.length === 0) return body;
  const min = Math.min(...rest.map(indentOf));
  return [body[0], ...body.slice(1).map((l) => (blank(l) ? '' : l.replace(/\t/g, '    ').slice(min)))];
}

/** Markdown 文字列をブロック列へ変換。 */
export function parseMarkdown(src: string): Block[] {
  return parseLines(src.replace(/\r\n?/g, '\n').split('\n'));
}

const PUNCT = /[!-/:-@[-`{-~]/;
const WORD = /[\p{L}\p{N}]/u;

/** 行内の書式。 */
export function parseInline(src: string): Inline[] {
  const out: Inline[] = [];
  let text = '';
  const flush = () => {
    if (text) out.push({ type: 'text', text });
    text = '';
  };
  const push = (node: Inline) => {
    flush();
    out.push(node);
  };
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    if (c === '\\' && i + 1 < src.length && PUNCT.test(src[i + 1])) {
      text += src[i + 1];
      i += 2;
      continue;
    }
    if (c === '\n') {
      push({ type: 'break' });
      i++;
      continue;
    }
    if (c === '`') {
      const run = src.slice(i).match(/^`+/)![0];
      const end = src.indexOf(run, i + run.length);
      if (end > 0) {
        push({ type: 'code', text: src.slice(i + run.length, end).replace(/^ (.+) $/, '$1') });
        i = end + run.length;
        continue;
      }
      text += run;
      i += run.length;
      continue;
    }
    if (c === '[') {
      const m = src.slice(i).match(/^\[([^\]\n]+)\]\(([^)\s]*)(?:\s+"[^"]*")?\)/);
      if (m) {
        push({ type: 'link', children: parseInline(m[1]) });
        i += m[0].length;
        continue;
      }
    }
    const delimited = delimiter(src, i);
    if (delimited) {
      push(delimited.node);
      i = delimited.end;
      continue;
    }
    text += c;
    i++;
  }
  flush();
  return out;
}

/** `src[i]` から始まる強調・斜体・取消線。閉じ記号の無い場合は null（記号は文字のまま）。 */
function delimiter(src: string, i: number): { node: Inline; end: number } | null {
  for (const [mark, wrap] of [
    ['***', (c: Inline[]): Inline => ({ type: 'strong', children: [{ type: 'em', children: c }] })],
    ['___', (c: Inline[]): Inline => ({ type: 'strong', children: [{ type: 'em', children: c }] })],
    ['**', (c: Inline[]): Inline => ({ type: 'strong', children: c })],
    ['__', (c: Inline[]): Inline => ({ type: 'strong', children: c })],
    ['~~', (c: Inline[]): Inline => ({ type: 'del', children: c })],
    ['*', (c: Inline[]): Inline => ({ type: 'em', children: c })],
    ['_', (c: Inline[]): Inline => ({ type: 'em', children: c })]
  ] as const) {
    if (!src.startsWith(mark, i)) continue;
    const open = i + mark.length;
    // 開き記号の直後は空白以外。`_` は語中（snake_case など）では書式扱いしない
    if (open >= src.length || /\s/.test(src[open])) return null;
    if (mark[0] === '_' && i > 0 && WORD.test(src[i - 1])) return null;
    let from = open + 1;
    while (from <= src.length) {
      let end = src.indexOf(mark, from);
      if (end < 0) break;
      // 二重記号：記号の連続（`***`）は末尾側が閉じ記号（`**a *b***`）
      if (mark.length > 1) while (src[end + mark.length] === mark[0]) end++;
      const after = src[end + mark.length];
      const ok =
        !/\s/.test(src[end - 1]) &&
        // 単一記号：二重記号の一部は対象外（`*a **b** c*` の内側の `**`）
        (mark.length > 1 || (src[end + 1] !== mark && src[end - 1] !== mark)) &&
        !(mark[0] === '_' && after !== undefined && WORD.test(after));
      if (ok) {
        const inner = src.slice(open, end);
        if (inner.includes('\n\n')) return null;
        return { node: wrap(parseInline(inner)), end: end + mark.length };
      }
      from = end + 1;
    }
    return null;
  }
  return null;
}
