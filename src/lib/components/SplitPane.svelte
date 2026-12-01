<script lang="ts">
  import type { Snippet } from 'svelte';
  import { tooltip } from '$lib/tooltip';
  import { clampSplit, splitAt, splitByKey, splitRange } from '$lib/split';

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

  /** 描画後の寸法（本文の CSS zoom を反映）：分割領域・境界の幅、左右の最小幅（px）。 */
  function measure() {
    const r = box!.getBoundingClientRect();
    const zoom = box!.offsetWidth > 0 ? r.width / box!.offsetWidth : 1;
    const px = rootRem() * zoom;
    return { r, handle: handle!.getBoundingClientRect().width, minStart: minStart * px, minEnd: minEnd * px };
  }

  /** ポインター位置の比率。 */
  function at(e: PointerEvent): number {
    const m = measure();
    return splitAt(e.clientX, m.r, m.handle, m.minStart, m.minEnd);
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
  /** キー操作：表示上の位置（最小幅で補正済み）から変更、最小幅の範囲内。 */
  function key(e: KeyboardEvent) {
    if (!box || !handle) return;
    const m = measure();
    const r = splitByKey(shown, e.key, e.shiftKey, splitRange(m.r.width, m.handle, m.minStart, m.minEnd));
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
  <!-- 操作可能な分割境界（WAI-ARIA の Window Splitter）：フォーカス・操作の対象。
       格子監査の対象外：境界自体が欄の間隔（両欄と密着）、境界線・つまみは中央配置 -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="handle"
    data-grid-exempt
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
  ><span class="grip" aria-hidden="true"></span></div>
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
  /* つまみ：中央の 2 列 × 4 段のドット（ドラッグ可能の表示、1 ドット＝間隔の最小単位）。境界線の強調時はアクセント色 */
  .grip {
    --dot: var(--ml-ink-muted);
    /* 1 ドット：描画後 2px（枠線と同幅、本文の zoom の逆数で補正） */
    --u: calc(2px / var(--ml-z, 1));
    position: absolute;
    top: 50%;
    left: 50%;
    z-index: 1;
    width: calc(var(--u) * 3);
    height: calc(var(--u) * 7);
    transform: translate(-50%, -50%);
    background: var(--dot);
    mask-image:
      linear-gradient(to right, #000 50%, transparent 50%),
      linear-gradient(to bottom, #000 50%, transparent 50%);
    mask-size: calc(var(--u) * 2) calc(var(--u) * 2);
    mask-composite: intersect;
    pointer-events: none;
  }
  .handle:hover .grip,
  .handle:focus-visible .grip,
  .resizing .grip {
    --dot: var(--ml-accent);
  }
</style>
