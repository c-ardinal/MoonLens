<script lang="ts">
  // 文字認識の検出枠（設定 › 開発者 › developer.ocr_boxes）。ウィンドウ翻訳の本体の最前面へ重畳。
  // 段落枠：実線、段落ごとの色相、左上へ読取順の番号（訳文の結合単位）。
  // OCR 行枠：破線、信頼度 0.85 以上＝緑・未満＝橙、右側へ数値（同一行の断片の分割状態も可視化）。
  // 開発者向けの特殊な文脈：番号・数値を文字で明示（通常画面の非言語方針の対象外）。マウス操作は透過。
  import type { LensBlock } from '$lib/ipc';
  import { confidenceLabel, ocrFrames } from '$lib/ocr-boxes';

  let { blocks, hidden, dpr }: { blocks: LensBlock[]; hidden: Set<number>; dpr: number } = $props();

  /** 段落枠の外側への余白（行枠との重複回避）。 */
  const PAD = 4;
  const frames = $derived(ocrFrames(blocks, hidden, dpr));
</script>

<div class="ocr-boxes" aria-hidden="true">
  {#each frames.paragraphs as p (p.key)}
    <div
      class="paragraph"
      style="left: {p.rect.left - PAD}px; top: {p.rect.top - PAD}px; width: {p.rect.width + PAD * 2}px;
             height: {p.rect.height + PAD * 2}px; --hue: {p.hue};"
    >
      <span class="label n">#{p.n}</span>
    </div>
  {/each}
  {#each frames.readings as r (r.key)}
    <div
      class="reading"
      class:doubtful={r.doubtful}
      style="left: {r.rect.left}px; top: {r.rect.top}px; width: {r.rect.width}px; height: {r.rect.height}px;"
    >
      <span class="label c">{confidenceLabel(r.confidence)}</span>
    </div>
  {/each}
</div>

<style>
  .ocr-boxes {
    position: absolute;
    inset: 0;
    overflow: hidden;
    pointer-events: none;
    z-index: 5;
  }
  .paragraph,
  .reading {
    position: absolute;
    box-sizing: border-box;
  }
  .paragraph {
    --frame: hsl(var(--hue) 90% 60%);
    border: 2px solid var(--frame);
  }
  .reading {
    --frame: #3ddc84;
    border: 1px dashed var(--frame);
  }
  .reading.doubtful {
    --frame: #ffb020;
  }
  .label {
    position: absolute;
    padding: 0 3px;
    font: 600 10px/14px ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-variant-numeric: tabular-nums;
    color: var(--frame);
    background: rgb(0 0 0 / 0.78);
    white-space: nowrap;
  }
  /* 番号：枠の左上の外側（行枠・本文との重複回避） */
  .n {
    left: -2px;
    bottom: 100%;
  }
  /* 信頼度：行枠の右側の外側（原文の末尾との重複回避） */
  .c {
    left: calc(100% + 2px);
    top: 50%;
    transform: translateY(-50%);
  }
</style>
