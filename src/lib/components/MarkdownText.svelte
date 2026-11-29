<script lang="ts">
  import { renderMarkdown } from '$lib/markdown';

  /** LLM 出力（内容説明）の Markdown 表示。HTML は `renderMarkdown` で無害化済み。 */
  let { text, class: className = '', style = '' }: { text: string; class?: string; style?: string } = $props();

  const html = $derived(renderMarkdown(text));
</script>

<!-- eslint-disable-next-line svelte/no-at-html-tags -- renderMarkdown は生の HTML・リンク・画像を無効化済み（markdown.ts） -->
<div class="md {className}" {style}>{@html html}</div>

<style>
  /* 余白は 4px 格子（grid-audit）へ整列 */
  .md {
    overflow-wrap: anywhere;
  }
  .md :global(> :first-child) {
    margin-top: 0;
  }
  .md :global(> :last-child) {
    margin-bottom: 0;
  }
  .md :global(:is(p, ul, ol, blockquote, pre, table)) {
    margin: 0 0 8px;
  }
  .md :global(:is(h1, h2, h3, h4, h5, h6)) {
    margin: 12px 0 4px;
    font-weight: 700;
    line-height: 1.35;
  }
  .md :global(h1) {
    font-size: 1.2em;
  }
  .md :global(h2) {
    font-size: 1.12em;
  }
  .md :global(:is(h3, h4, h5, h6)) {
    font-size: 1em;
  }
  .md :global(:is(ul, ol)) {
    padding-left: 20px;
  }
  .md :global(ul) {
    list-style: disc;
  }
  .md :global(ol) {
    list-style: decimal;
  }
  .md :global(li + li) {
    margin-top: 4px;
  }
  .md :global(li > :is(ul, ol)) {
    margin: 4px 0 0;
  }
  .md :global(strong) {
    font-weight: 700;
  }
  .md :global(em) {
    font-style: italic;
  }
  .md :global(code) {
    border-radius: 4px;
    padding: 0 4px;
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 0.92em;
    background: color-mix(in oklab, currentColor 12%, transparent);
  }
  .md :global(pre) {
    overflow-x: auto;
    border-radius: 6px;
    padding: 8px 12px;
    background: color-mix(in oklab, currentColor 10%, transparent);
  }
  .md :global(pre code) {
    padding: 0;
    background: none;
  }
  .md :global(blockquote) {
    border-left: 4px solid color-mix(in oklab, currentColor 35%, transparent);
    padding-left: 12px;
    opacity: 0.85;
  }
  .md :global(hr) {
    margin: 12px 0;
    border: 0;
    border-top: 1px solid color-mix(in oklab, currentColor 25%, transparent);
  }
  .md :global(table) {
    display: block;
    overflow-x: auto;
    border-collapse: collapse;
  }
  .md :global(:is(th, td)) {
    border: 1px solid color-mix(in oklab, currentColor 25%, transparent);
    padding: 4px 8px;
  }
  .md :global(th) {
    font-weight: 700;
    background: color-mix(in oklab, currentColor 8%, transparent);
  }
</style>
