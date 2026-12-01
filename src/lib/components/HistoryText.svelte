<script lang="ts">
  /**
   * 履歴詳細の本文（原文・訳文）。長文は段落単位の仮想スクロール（表示範囲のみ描画、
   * 語句対応の強調は省略）、通常の長さは全文の描画と語句対応の強調。自身がスクロール領域。
   */
  import { t } from '$lib/i18n';
  import { Copy } from 'lucide-svelte';
  import AlignedText from './AlignedText.svelte';
  import VirtualList from './VirtualList.svelte';
  import { alignmentFor, type Side } from '$lib/align.svelte';
  import { copyText } from '$lib/toast.svelte';
  import { textRows, LARGE_TEXT } from '$lib/history-text';
  import type { HistoryEntry } from '$lib/ipc';

  let {
    entry,
    resultLabel,
    resultCopyLabel
  }: {
    entry: HistoryEntry;
    /** 結果欄の名称（QR は「内容」）。 */
    resultLabel: string;
    resultCopyLabel: string;
  } = $props();

  const source = $derived(entry.source_text ?? '');
  const result = $derived(entry.result_text ?? '');
  const large = $derived(source.length + result.length > LARGE_TEXT);
  const alignment = $derived(large ? null : alignmentFor(source, result, entry.id));
  const rows = $derived(large ? textRows(source, result) : []);

  const SOURCE = 'font-mono text-xs text-ink-muted';
  const RESULT = 'text-sm';
  const sides = $derived({
    source: { label: t('common:source'), copy: t('common:copy_source'), text: source, cls: SOURCE },
    result: { label: resultLabel, copy: resultCopyLabel, text: result, cls: RESULT }
  });
</script>

{#snippet heading(which: 'source' | 'result')}
  {@const s = sides[which]}
  <div class="mb-1 flex items-center justify-between">
    <h2 class="text-xs font-medium text-ink-muted">{s.label}</h2>
    <button class="sbtn icon neutral" title={s.copy} aria-label={s.copy} onclick={() => copyText(s.text, s.label)}>
      <Copy class="h-3.5 w-3.5" />
    </button>
  </div>
{/snippet}

{#if large}
  <VirtualList
    items={rows}
    key={(r) => r.key}
    estimate={24}
    class="scrollbar-minimal min-h-0 flex-1 p-4"
    role="presentation"
  >
    {#snippet row(r)}
      {#if r.kind === 'heading'}
        <div class:pt-4={r.which === 'result' && source.length > 0}>{@render heading(r.which)}</div>
      {:else}
        <p class="leading-relaxed break-words whitespace-pre-wrap {sides[r.which].cls}">{r.text || ' '}</p>
      {/if}
    {/snippet}
  </VirtualList>
{:else}
  <div class="scrollbar-minimal flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
    {#each ['source', 'result'] as const as which (which)}
      {#if sides[which].text}
        <div>
          {@render heading(which)}
          <p class="leading-relaxed break-words whitespace-pre-wrap {sides[which].cls}">
            {#if alignment}<AlignedText {alignment} side={(which === 'source' ? 'source' : 'target') as Side} />{:else}{sides[which].text}{/if}
          </p>
        </div>
      {/if}
    {/each}
  </div>
{/if}
