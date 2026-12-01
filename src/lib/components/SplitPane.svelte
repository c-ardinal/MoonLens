<script lang="ts">
  import type { Snippet } from 'svelte';
  import { tooltip } from '$lib/tooltip';
  import { clampSplit, splitAt, splitByKey } from '$lib/split';

  /**
   * 左右分割：境界のドラッグ・キー操作で幅を変更、ダブルクリックで既定比率へ復帰。
   * 比率の保持・保存は呼出し側（`onchange`）。
   */
  let {
    ratio,
    defaultRatio,
    onchange,
    label,
    minStart = 0,
    minEnd = 0,
    start,
    end
  }: {
    /** 左側の比率（`split.ts`）。 */
    ratio: number;
    /** ダブルクリック時の比率。 */
    defaultRatio: number;
    onchange: (ratio: number) => void;
    /** 境界の名称（読上げ・ツールチップ）。 */
    label: string;
    /** 左右の最小幅（rem）。 */
    minStart?: number;
    minEnd?: number;
    start: Snippet;
    end: Snippet;
  } = $props();

  let box = $state<HTMLDivElement>();
  let handle = $state<HTMLDivElement>();
  // 重みは 100 倍の整数：最小幅に到達した側の除外後も残りの側が全幅を充填（合計 1fr 未満の場合は余白が発生）
  /** ドラッグ中の比率（終了時に `onchange`）。 */
  let live = $state<number | null>(null);
  let pointerId: number | null = null;
  const shown = $derived(clampSplit(live ?? ratio));

  const rootRem = () => parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;

  function at(e: PointerEvent): number {
    const r = box!.getBoundingClientRect();
    const px = rootRem();
    return splitAt(e.clientX, r, handle!.offsetWidth, minStart * px, minEnd * px);
  }

  function down(e: PointerEvent) {
    if (e.button !== 0 || !box || !handle) return;
    e.preventDefault();
    pointerId = e.pointerId;
    handle.setPointerCapture(e.pointerId);
    live = at(e);
  }
  function move(e: PointerEvent) {
    if (pointerId !== e.pointerId) return;
    live = at(e);
  }
  function up(e: PointerEvent) {
    if (pointerId !== e.pointerId) return;
    pointerId = null;
    const r = live;
    live = null;
    if (r !== null && r !== clampSplit(ratio)) onchange(r);
  }
  function key(e: KeyboardEvent) {
    const r = splitByKey(shown, e.key, e.shiftKey);
    if (r === null) return;
    e.preventDefault();
    if (r !== shown) onchange(r);
  }
</script>

<div
  class="split"
  class:resizing={live !== null}
  bind:this={box}
  style:--split-start="minmax({minStart}rem, {Math.round(shown * 100)}fr)"
  style:--split-end="minmax({minEnd}rem, {100 - Math.round(shown * 100)}fr)"
>
  {@render start()}
  <!-- 操作可能な分割境界（WAI-ARIA の Window Splitter）：フォーカス・操作の対象 -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="handle"
    bind:this={handle}
    role="separator"
    aria-orientation="vertical"
    aria-label={label}
    aria-valuenow={Math.round(shown * 100)}
    aria-valuemin={20}
    aria-valuemax={80}
    tabindex="0"
    use:tooltip={label}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}
    ondblclick={() => onchange(defaultRatio)}
    onkeydown={key}
  ></div>
  {@render end()}
</div>

<style>
  /* 左右の欄と境界（境界の幅＝欄の間隔） */
  .split {
    display: grid;
    flex: 1 1 0;
    grid-template-columns: var(--split-start) var(--ml-sp-4) var(--split-end);
    grid-template-rows: minmax(0, 1fr);
    min-height: 0;
  }
  .split.resizing {
    cursor: col-resize;
    user-select: none;
  }
  .handle {
    position: relative;
    cursor: col-resize;
    touch-action: none;
    outline: none;
  }
  /* 境界線：通常は非表示、ポインター・フォーカス・ドラッグ中に強調 */
  .handle::after {
    content: '';
    position: absolute;
    top: 0;
    bottom: 0;
    left: 50%;
    width: 2px;
    transform: translateX(-50%);
    background: transparent;
    transition: background-color 80ms steps(2);
  }
  .handle:hover::after,
  .handle:focus-visible::after,
  .resizing .handle::after {
    background: var(--ml-accent);
  }
</style>
