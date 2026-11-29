<script lang="ts">
  /**
   * 情報ボタン：要求時のみ表示する補足情報（使用モデル・所要時間等）。
   * ホバー・フォーカスで表示、クリックで固定・解除。項目なしの場合は非表示。
   */
  import { Info } from 'lucide-svelte';
  import { t } from '$lib/i18n';
  import type { InfoRow } from '$lib/info-rows';

  let {
    rows,
    up = false
  }: {
    rows: InfoRow[];
    /** 上方向へ展開（画面下端の配置用）。 */
    up?: boolean;
  } = $props();

  let hover = $state(false);
  let pinned = $state(false);
  let root = $state<HTMLDivElement | null>(null);
  const open = $derived(hover || pinned);

  function onPointerDown(e: PointerEvent) {
    if (pinned && !root?.contains(e.target as Node)) pinned = false;
  }
</script>

<svelte:window onpointerdowncapture={onPointerDown} onblur={() => (pinned = false)} />

{#if rows.length > 0}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="relative shrink-0"
    bind:this={root}
    onmouseenter={() => (hover = true)}
    onmouseleave={() => (hover = false)}
    onkeydown={(e) => e.key === 'Escape' && ((pinned = false), (hover = false))}
  >
    <button
      type="button"
      class="sbtn icon neutral"
      title={t('common:details')}
      aria-label={t('common:details')}
      aria-expanded={open}
      onclick={() => (pinned = !pinned)}
      onfocus={() => (hover = true)}
      onblur={() => (hover = false)}
    >
      <Info class="h-3.5 w-3.5" />
    </button>
    {#if open}
      <dl class="info text-xs" class:up role="tooltip">
        {#each rows as row (row.label)}
          <dt>{row.label}</dt>
          <dd>{row.value}</dd>
        {/each}
      </dl>
    {/if}
  </div>
{/if}

<style>
  .info {
    position: absolute;
    right: 0;
    top: calc(100% + var(--ml-sp-1));
    z-index: 40;
    display: grid;
    grid-template-columns: max-content auto;
    gap: var(--ml-sp-1) var(--ml-sp-3);
    width: max-content;
    max-width: min(640px, 80vw);
    padding: var(--ml-sp-2) var(--ml-sp-3);
    background: var(--ml-surface-elevated);
    color: var(--ml-ink);
    border: var(--ml-border-width, 1px) solid var(--ml-border);
    border-radius: var(--ml-radius-sm);
    box-shadow: var(--ml-shadow);
  }
  .info.up {
    top: auto;
    bottom: calc(100% + var(--ml-sp-1));
  }
  dt {
    color: var(--ml-ink-muted);
    white-space: nowrap;
  }
  dd {
    overflow-wrap: anywhere;
  }
</style>
