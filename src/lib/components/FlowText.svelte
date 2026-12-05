<script lang="ts">
  import type { LensBlock } from '$lib/ipc';
  import type { FlowResult } from '$lib/flow-layout';
  import { flowPlan, placeWithCap } from '$lib/block-flow';
  import { fontOf, padOf, textLook } from '$lib/lens-overlay';

  // Translation laid over the source rows of one block (Lens style). The
  // parent positions the masking box; this fills it.
  let {
    block,
    text,
    scale,
    pad = padOf(block),
    grow = 0,
    background = 'transparent',
    outline = null,
    fontCap = Infinity,
    fontFamily = 'var(--ml-font-plain)',
    weight = null,
    onlayout
  }: {
    block: LensBlock;
    text: string;
    /** Captured-image px per CSS px. */
    scale: number;
    /** Padding the box adds around the block bbox (CSS px). */
    pad?: number;
    /** Room to the right of the box the text may run into (CSS px). */
    grow?: number;
    /** Mask colour, painted behind text that runs past the box. */
    background?: string;
    /** Outline colour, for text written straight onto a picture. */
    outline?: string | null;
    /** Largest font (CSS px) to use: the size shared by a label group. */
    fontCap?: number;
    /** CSS font-family of the translation. */
    fontFamily?: string;
    /** CSS font-weight; null follows the source (block.style). */
    weight?: number | null;
    /**
     * The lines as placed, on every new layout, and the font size the
     * text fits at without `fontCap`.
     */
    onlayout?: (layout: FlowResult, fit: number) => void;
  } = $props();

  let host = $state<HTMLElement | null>(null);
  let layout = $state<FlowResult | null>(null);

  let canvas: HTMLCanvasElement | null = null;

  // 原文準拠の書式（文字サイズの上限・ウェイト・字幅・斜体）。
  const look = $derived(textLook(block, scale, weight));

  $effect(() => {
    // Reading fontFamily here lays the text out again for a new family.
    if (!host || !fontFamily) return;
    const cs = getComputedStyle(host);
    canvas ??= document.createElement('canvas');
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    // Measure at 100 px and scale: widths are linear in the font size.
    ctx.font = fontOf(look, 100, cs.fontFamily);
    // 長体：字幅を原文の倍率で縮小（描画は行単位の横方向の縮小）。
    const measure = (t: string) => (ctx.measureText(t).width / 100) * look.stretch;
    const plan = flowPlan({ block, text, scale, look, measure, grow, pad });
    const fit = plan.flow(text, plan.options);
    const placed = placeWithCap(text, plan, fit, fontCap);
    layout = placed;
    onlayout?.(placed, fit.fontSize);
  });
</script>

<div
  bind:this={host}
  class="flow"
  class:outlined={!!outline}
  style="font-family: {fontFamily}; font-weight: {look.weight}; font-style: {look.italic ? 'italic' : 'normal'};
         --flow-outline: {outline ?? 'transparent'}"
>
  {#if layout}
    {#each layout.lines as l, i (i)}
      {@const back = l.textWidth > (layout.vertical ? l.height : l.width)}
      {@const squeeze = layout.vertical ? 1 : look.stretch}
      <span
        class="flow-line"
        style="left: {l.left}px; top: {l.top}px; width: {l.width / squeeze}px; height: {l.height}px;
               transform: {squeeze < 1 ? `scaleX(${squeeze})` : 'none'};
               line-height: {layout.vertical ? l.width : l.height}px; font-size: {layout.fontSize}px;
               writing-mode: {layout.vertical ? 'vertical-rl' : 'horizontal-tb'};
               text-align: {block.vertical && !layout.vertical ? 'center' : (block.align ?? 'left')}"
        ><span
          class="flow-text"
          class:upright={layout.vertical}
          style="background: {back ? background : 'transparent'};
                 padding-{layout.vertical ? 'bottom' : 'right'}: {back ? pad : 0}px">{l.text}</span
        ></span
      >
    {/each}
  {/if}
</div>

<style>
  .flow {
    position: absolute;
    inset: 0;
    /* Clip text that does not fit vertically; a label may still run
       past the box to the right (grow). */
    overflow-x: visible;
    overflow-y: clip;
  }
  .flow-line {
    position: absolute;
    white-space: pre;
    overflow: visible;
    transform-origin: 0 0;
  }
  /* 縁取り：8 方向の影（静的描画のみ、文字サイズへ比例） */
  .flow.outlined .flow-line {
    --o: 0.06em;
    --d: 0.045em;
    text-shadow:
      var(--o) 0 var(--flow-outline),
      calc(-1 * var(--o)) 0 var(--flow-outline),
      0 var(--o) var(--flow-outline),
      0 calc(-1 * var(--o)) var(--flow-outline),
      var(--d) var(--d) var(--flow-outline),
      calc(-1 * var(--d)) var(--d) var(--flow-outline),
      var(--d) calc(-1 * var(--d)) var(--flow-outline),
      calc(-1 * var(--d)) calc(-1 * var(--d)) var(--flow-outline);
  }
  .flow-text {
    display: inline-block;
    height: 100%;
    border-radius: 3px;
  }
  /* 縦書き：列単位の配置（右→左） */
  .flow-text.upright {
    height: auto;
    width: 100%;
  }
</style>
