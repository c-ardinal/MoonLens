<script lang="ts">
  import { parseMarkdown, type Block, type Inline } from '$lib/markdown';

  /** Markdown の表示（HTML は生成せず、全要素をテキストとして描画）。 */
  let { text }: { text: string } = $props();

  const blocks = $derived(parseMarkdown(text));
</script>

{#snippet inline(nodes: Inline[])}
  {#each nodes as n, i (i)}
    {#if n.type === 'text'}{n.text}{:else if n.type === 'break'}<br />{:else if n.type === 'code'}<code>{n.text}</code
      >{:else if n.type === 'strong'}<strong>{@render inline(n.children)}</strong
      >{:else if n.type === 'em'}<em>{@render inline(n.children)}</em
      >{:else if n.type === 'del'}<del>{@render inline(n.children)}</del
      >{:else if n.type === 'link'}<span class="link">{@render inline(n.children)}</span>{/if}
  {/each}
{/snippet}

{#snippet render(list: Block[])}
  {#each list as b, i (i)}
    {#if b.type === 'heading'}
      <p class="h h{Math.min(b.level, 3)}" role="heading" aria-level={b.level}>{@render inline(b.children)}</p>
    {:else if b.type === 'paragraph'}
      <p>{@render inline(b.children)}</p>
    {:else if b.type === 'list'}
      {#if b.ordered}
        <ol start={b.start}>
          {#each b.items as item, j (j)}<li>{@render render(item)}</li>{/each}
        </ol>
      {:else}
        <ul>
          {#each b.items as item, j (j)}<li>{@render render(item)}</li>{/each}
        </ul>
      {/if}
    {:else if b.type === 'quote'}
      <blockquote>{@render render(b.children)}</blockquote>
    {:else if b.type === 'code'}
      <pre><code>{b.text}</code></pre>
    {:else if b.type === 'rule'}
      <hr />
    {:else if b.type === 'table'}
      <div class="tw">
        <table>
          <thead>
            <tr>
              {#each b.head as cell, c (c)}<th style:text-align={b.align[c]}>{@render inline(cell)}</th>{/each}
            </tr>
          </thead>
          <tbody>
            {#each b.rows as row, r (r)}
              <tr>
                {#each row as cell, c (c)}<td style:text-align={b.align[c]}>{@render inline(cell)}</td>{/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  {/each}
{/snippet}

<div class="md">{@render render(blocks)}</div>

<style>
  .md {
    white-space: normal;
    overflow-wrap: anywhere;
  }
  .md :global(:where(p, ul, ol, blockquote, pre, .tw, hr)) {
    margin: 0 0 0.5em;
  }
  .md > :global(:last-child) {
    margin-bottom: 0;
  }
  .md :global(li > :where(p, ul, ol)) {
    margin-bottom: 0;
  }
  .md :global(li + li) {
    margin-top: 0.15em;
  }
  .md :global(.h) {
    font-weight: 700;
  }
  .md :global(.h1) {
    font-size: 1.2em;
  }
  .md :global(.h2) {
    font-size: 1.1em;
  }
  .md :global(:where(ul, ol)) {
    padding-left: 1.5em;
  }
  .md :global(ul) {
    list-style: disc;
  }
  .md :global(ul ul) {
    list-style: circle;
  }
  .md :global(ol) {
    list-style: decimal;
  }
  .md :global(blockquote) {
    border-left: 3px solid color-mix(in srgb, currentColor 35%, transparent);
    padding-left: 0.75em;
    opacity: 0.85;
  }
  .md :global(code) {
    border-radius: 4px;
    padding: 0 0.25em;
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 0.9em;
    background: color-mix(in srgb, currentColor 12%, transparent);
  }
  .md :global(pre) {
    overflow-x: auto;
    border-radius: 6px;
    padding: 0.5em;
    white-space: pre;
    background: color-mix(in srgb, currentColor 8%, transparent);
  }
  .md :global(pre code) {
    padding: 0;
    background: none;
  }
  .md :global(hr) {
    border: 0;
    border-top: 1px solid color-mix(in srgb, currentColor 28%, transparent);
  }
  .md :global(.tw) {
    overflow-x: auto;
  }
  .md :global(table) {
    border-collapse: collapse;
  }
  .md :global(:where(th, td)) {
    border: 1px solid color-mix(in srgb, currentColor 28%, transparent);
    padding: 0.2em 0.5em;
    vertical-align: top;
  }
  .md :global(th) {
    font-weight: 700;
    background: color-mix(in srgb, currentColor 7%, transparent);
  }
</style>
