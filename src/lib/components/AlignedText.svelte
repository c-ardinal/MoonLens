<!--
  語句対応の表示：文字列を語句単位へ分割し、ホバー中（クリックで固定）の語句と、
  もう一方（原文・訳文）の対応語句を強調。対応の取得は初回のホバー時。
-->
<script lang="ts">
  import { pieces } from '$lib/align';
  import type { Alignment, Side } from '$lib/align.svelte';

  interface Props {
    alignment: Alignment | null;
    side: Side;
    /** クリックでの強調の固定（入力欄の表示層では編集開始を優先し無効）。 */
    pinnable?: boolean;
  }
  let { alignment, side, pinnable = true }: Props = $props();

  const text = $derived(alignment ? (side === 'source' ? alignment.source : alignment.target) : '');
  const parts = $derived(alignment ? pieces(text, alignment.units(side)) : []);

  const unitOf = (e: Event) => {
    const el = (e.target as HTMLElement | null)?.closest?.('[data-unit]') as HTMLElement | null;
    return el ? Number(el.dataset.unit) : null;
  };

  function over(e: PointerEvent) {
    alignment?.hover(side, unitOf(e));
  }

  function click(e: MouseEvent) {
    const u = unitOf(e);
    // 文字列の範囲選択時は固定しない（選択・コピー操作を優先）。
    if (!pinnable || u == null || !alignment?.links || !(window.getSelection()?.isCollapsed ?? true)) return;
    alignment.toggle(side, u);
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<!-- 語句の span は利用者の文字列の分割（UI 部品ではない）：画面監査の対象外 -->
<span
  class="aligned"
  data-user-text
  data-grid-exempt
  data-overflow-exempt
  onpointerenter={() => alignment?.load()}
  onpointerover={over}
  onpointerleave={() => alignment?.hover(side, null)}
  onclick={click}
>{#each parts as p, i (i)}{#if p.unit < 0}{p.text}{:else}<span
        class="ph"
        class:self={alignment?.mark(side, p.unit) === 'self'}
        class:link={alignment?.mark(side, p.unit) === 'link'}
        data-unit={p.unit}>{p.text}</span
      >{/if}{/each}</span
>

<style>
  .ph {
    border-radius: 2px;
  }
  .ph.self {
    background: var(--ml-accent-soft);
  }
  .ph.link {
    color: var(--ml-accent);
    text-decoration: underline 2px var(--ml-accent);
    text-underline-offset: 0.2em;
  }
</style>
