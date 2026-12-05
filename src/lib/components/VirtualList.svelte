<script lang="ts" generics="T">
  /**
   * 仮想スクロールの一覧：表示範囲（＋前後の余裕）の行のみ描画。行の高さは描画時に実測し、
   * 未描画の行は推定値。長大な履歴・記録でも描画量は一定。
   * 自身がスクロール領域（`class` で寸法・余白を指定）。
   */
  import type { Snippet } from 'svelte';
  import { visibleRange, offsetsOf } from '$lib/virtual-list';

  let {
    items,
    key,
    row,
    empty,
    estimate = 48,
    gap = 0,
    overscan = 600,
    class: cls = '',
    role = 'list',
    label,
    element = $bindable(null)
  }: {
    items: readonly T[];
    key: (item: T, index: number) => string | number;
    row: Snippet<[T, number]>;
    /** 行の無い場合の表示。 */
    empty?: Snippet;
    /** 未計測の行の高さの推定（px）。 */
    estimate?: number;
    /** 行間（px）。 */
    gap?: number;
    /** 表示範囲の前後に描画する範囲（px）。 */
    overscan?: number;
    class?: string;
    role?: string;
    label?: string;
    /** スクロール領域の要素。 */
    element?: HTMLDivElement | null;
  } = $props();

  /** 計測済みの行の高さ（行間を含む、キー単位）。 */
  let heights = $state.raw(new Map<string | number, number>());
  let scrollTop = $state(0);
  let viewport = $state(0);

  const keys = $derived(items.map((it, i) => key(it, i)));
  const offsets = $derived(offsetsOf(keys.map((k) => heights.get(k) ?? estimate + gap)));
  const range = $derived(visibleRange(offsets, scrollTop - overscan, scrollTop + viewport + overscan));
  const total = $derived(offsets[offsets.length - 1] ?? 0);

  /** 計測結果の集約（同一フレーム内の複数行の変化を一括反映）。 */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（flush で heights へ反映）
  let pending = new Map<string | number, number>();
  let queued = false;
  function flush() {
    queued = false;
    let changed = false;
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 複製後に $state.raw へ代入
    const next = new Map(heights);
    for (const [k, h] of pending) {
      if (next.get(k) !== h) {
        next.set(k, h);
        changed = true;
      }
    }
    pending = new Map();
    if (changed) heights = next;
  }

  /** 行の高さを実測（内容・幅の変化を追跡）。 */
  function measure(node: HTMLElement, k: string | number) {
    let current = k;
    const ro = new ResizeObserver(() => {
      pending.set(current, node.offsetHeight + gap);
      if (!queued) {
        queued = true;
        requestAnimationFrame(flush);
      }
    });
    ro.observe(node);
    return {
      update(next: string | number) {
        current = next;
      },
      destroy: () => ro.disconnect()
    };
  }

  function track(node: HTMLDivElement) {
    const ro = new ResizeObserver(() => (viewport = node.clientHeight));
    ro.observe(node);
    viewport = node.clientHeight;
    return { destroy: () => ro.disconnect() };
  }

  /** 行の位置へスクロール（範囲外の場合のみ、最小の移動量）。 */
  export function scrollToIndex(index: number) {
    if (!element || index < 0 || index >= items.length) return;
    const top = offsets[index];
    const bottom = offsets[index + 1] - gap;
    if (top < element.scrollTop) element.scrollTop = top;
    else if (bottom > element.scrollTop + element.clientHeight) element.scrollTop = bottom - element.clientHeight;
  }
</script>

<div
  class={cls}
  style="overflow-y: auto"
  {role}
  aria-label={label}
  bind:this={element}
  use:track
  onscroll={(e) => (scrollTop = (e.currentTarget as HTMLElement).scrollTop)}
>
  {#if items.length === 0}
    {@render empty?.()}
  {:else}
    <div style="position: relative; flex: none; height: {total}px">
      {#each items.slice(range.start, range.end) as item, j (keys[range.start + j])}
        {@const i = range.start + j}
        <div
          style="position: absolute; left: 0; right: 0; top: {offsets[i]}px"
          role={role === 'list' ? 'listitem' : undefined}
          use:measure={keys[i]}
        >
          {@render row(item, i)}
        </div>
      {/each}
    </div>
  {/if}
</div>
