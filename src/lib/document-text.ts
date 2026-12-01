/**
 * ファイル翻訳の一括翻訳の書出し：項目（画像・PDF のページ）単位の原文・訳文のテキスト。
 * 文書の読込器・Svelte・IPC へ非依存。
 */

/** 書出しの内容（字幕の書出しと同一の区分）。 */
export type DocumentTextContent = 'translated' | 'original' | 'both';

export interface DocumentSheetText {
  /** 項目の見出し（ファイル名・ページ番号）。 */
  title: string;
  blocks: readonly { source: string; translation?: string | null; same_language?: boolean }[];
}

const rows = (text: string | null | undefined) =>
  (text ?? '')
    .split('\n')
    .map((r) => r.trim())
    .filter(Boolean)
    .join('\n');

/** 段落の書出し。翻訳対象外・未翻訳の段落は原文。空の段落は null。 */
function paragraph(b: DocumentSheetText['blocks'][number], content: DocumentTextContent): string | null {
  const source = rows(b.source);
  const translated = b.same_language ? '' : rows(b.translation);
  const text =
    content === 'original'
      ? source || translated
      : content === 'translated'
        ? translated || source
        : translated && translated !== source
          ? `${source}\n${translated}`
          : source || translated;
  return text || null;
}

/** 全項目のテキスト。項目は見出し＋段落（空行区切り）、項目間は 2 行の空行。段落の無い項目は省略。 */
export function documentText(sheets: readonly DocumentSheetText[], content: DocumentTextContent): string {
  const parts: string[] = [];
  for (const s of sheets) {
    const paras = s.blocks.map((b) => paragraph(b, content)).filter((p): p is string => p !== null);
    if (paras.length === 0) continue;
    parts.push(`■ ${s.title}\n\n${paras.join('\n\n')}\n`);
  }
  return parts.join('\n\n');
}

/** 書出しの既定のファイル名：先頭のファイル名の拡張子を除いた名称＋訳文言語（原文のみは言語なし）。 */
export function documentTextName(firstPath: string, target: string, content: DocumentTextContent): string {
  const base = firstPath.split(/[\\/]/).pop() || 'document';
  const stem = base.replace(/\.[^.]+$/, '') || base;
  return content === 'original' ? `${stem}.txt` : `${stem}.${target}.txt`;
}
