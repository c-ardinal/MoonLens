import MarkdownIt from 'markdown-it';

/**
 * LLM 出力（内容説明）の Markdown → HTML 変換。
 *
 * 安全性：生 HTML は無効（`html: false` で全て文字列として出力）。リンクは文字列のみ表示し、
 * 画像は代替テキストのみ表示（外部資源の読込・遷移は皆無）。生成途中の不完全な記法も例外なく変換。
 */
const md = new MarkdownIt({ html: false, linkify: false, typographer: false, breaks: true });

md.renderer.rules.link_open = () => '';
md.renderer.rules.link_close = () => '';
// 代替テキストは通常の行内要素と同様に変換（文字列は全てエスケープ）。
md.renderer.rules.image = (tokens, idx, options, env, self) =>
  self.renderInline(tokens[idx].children ?? [], options, env);

/** Markdown テキストを無害化済みの HTML へ変換。 */
export function renderMarkdown(text: string): string {
  return md.render(text);
}
