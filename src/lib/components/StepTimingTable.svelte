<script lang="ts">
  // 履歴詳細の下部：翻訳 1 回の処理時間の内訳（開発者機能）。
  // 行＝工程（処理順）、列＝工程名・合計に対する割合の横棒・所要時間。最終行は合計（工程が複数の場合のみ）。
  // 開発者向けの特殊な文脈：図標でなく文言で明示（通常画面の非言語方針の対象外）。
  import { t } from '$lib/i18n';
  import type { StepTiming } from '$lib/ipc';
  import { stepMs, stepRows, type StepKind } from '$lib/step-timing';

  let { timing }: { timing: StepTiming } = $props();

  const LABELS: Record<StepKind, string> = {
    capture: 'history:step_capture',
    ocr: 'history:step_ocr',
    decode: 'history:step_decode',
    translate: 'history:step_translate'
  };

  const steps = $derived(stepRows(timing));
  // 工程が 1 件：割合（常に 100%）と合計（同値）は無意味のため省略
  const several = $derived((steps?.rows.length ?? 0) > 1);
</script>

{#if steps}
  <section class="border-t border-border px-4 py-3" aria-label={t('history:processing_time')}>
    <h2 class="mb-2 text-xs font-medium text-ink-muted">{t('history:processing_time')}</h2>
    <div class="steps text-xs tabular-nums">
      {#each steps.rows as row (row.kind)}
        <span class="text-ink-muted">{t(LABELS[row.kind])}</span>
        <span class:bar={several} aria-hidden="true">
          {#if several}<i style:width="{row.share * 100}%"></i>{/if}
        </span>
        <span class="text-right">{stepMs(row.ms)}</span>
      {/each}
      {#if several}
        <hr class="rule" />
        <span class="text-ink-muted">{t('history:step_total')}</span>
        <span></span>
        <span class="text-right font-medium">{stepMs(steps.total)}</span>
      {/if}
    </div>
  </section>
{/if}

<style>
  .steps {
    display: grid;
    /* 工程名・割合の横棒・所要時間（桁の揃う固定幅） */
    grid-template-columns: max-content minmax(4rem, 1fr) 9ch;
    align-items: center;
    column-gap: var(--ml-sp-3, 12px);
    row-gap: var(--ml-sp-1, 4px);
  }
  /* 合計に対する割合：どの工程が支配的かを数値の読取り無しで判別 */
  .bar {
    height: 8px;
    background: color-mix(in srgb, var(--ml-accent, #ffb547) 12%, transparent);
  }
  .bar i {
    display: block;
    height: 100%;
    background: color-mix(in srgb, var(--ml-accent, #ffb547) 60%, transparent);
  }
  /* 合計の区切り：全列へ連続 */
  .rule {
    grid-column: 1 / -1;
    margin: 0;
    border: 0;
    border-top: 1px solid var(--ml-border, rgba(127, 127, 127, 0.3));
  }
</style>
