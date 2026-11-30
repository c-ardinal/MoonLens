/**
 * 履歴詳細の長文の行分割（仮想スクロールの行）。DOM 非依存。
 */

/** 仮想スクロールへ切替える本文の長さ（原文＋訳文の文字数）。 */
export const LARGE_TEXT = 20_000;
/** 1 行の上限（改行の無い長文の分割、句読点・空白の位置で分割）。 */
const CHUNK = 1500;

export type TextRow =
  | { kind: 'heading'; which: 'source' | 'result'; key: string }
  | { kind: 'text'; which: 'source' | 'result'; text: string; key: string };

/** 長い行の分割：上限以内の最後の区切り（句読点・空白）、無い場合は上限の位置。 */
export function chunkLine(line: string, size = CHUNK): string[] {
  const out: string[] = [];
  let rest = line;
  while (rest.length > size) {
    const head = rest.slice(0, size);
    const m = /.*[\s。．！？!?、，,.](?=[^\s。．！？!?、，,.]*$)/su.exec(head);
    const cut = m && m[0].length > size / 2 ? m[0].length : size;
    out.push(rest.slice(0, cut));
    rest = rest.slice(cut);
  }
  out.push(rest);
  return out;
}

/** 原文・訳文の行（見出し＋段落）。空の本文は見出しも省略。 */
export function textRows(source: string, result: string): TextRow[] {
  const rows: TextRow[] = [];
  for (const [which, text] of [
    ['source', source],
    ['result', result]
  ] as const) {
    if (!text) continue;
    rows.push({ kind: 'heading', which, key: `${which}:h` });
    let n = 0;
    for (const line of text.split('\n')) {
      for (const part of chunkLine(line)) rows.push({ kind: 'text', which, text: part, key: `${which}:${n++}` });
    }
  }
  return rows;
}
