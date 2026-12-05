<script lang="ts">
  /**
   * ファイル翻訳の対象欄（画像・PDF・音声・動画で共通）：ファイル名・状態・操作（中止・出力等）・進捗。
   * 進捗：`ratio` 未指定は非表示、null は進行率不明（全幅の縞模様）。
   */
  import type { Snippet } from 'svelte';
  import { t } from '$lib/i18n';
  import { ChevronDown } from 'lucide-svelte';
  import MenuButton from '$lib/components/MenuButton.svelte';
  import type { FileChoice } from '$lib/file-list';

  let {
    name,
    dragging = false,
    ratio,
    status,
    actions,
    files,
    children
  }: {
    name: string;
    /** ファイル一覧（未指定・1 件のみ：ファイル名の表示のみ）。 */
    files?: FileChoice;
    dragging?: boolean;
    /** 進行率（0〜1）。null：不明、undefined：進捗なし。 */
    ratio?: number | null;
    /** 状態の表示（ファイル名の右側）。 */
    status?: Snippet;
    /** 操作（右寄せ）。 */
    actions?: Snippet;
    /** 進捗の下側（失敗の理由・複数ファイルの一覧等）。 */
    children?: Snippet;
  } = $props();
</script>

<section
  class="rounded-ml border bg-surface-elevated px-4 py-3 {dragging ? 'border-accent' : 'border-border'}"
  aria-label={t('file:target_file')}
  data-part="file-bar"
>
  <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
    <!-- 1 件のみの一覧もドロップダウン（一覧の操作：除外・中止・再開・消去） -->
    {#if files && files.count > 0}
      <div class="name flex items-center gap-2" data-part="file-choice">
        <MenuButton
          icon={ChevronDown}
          title={t('file:switch_file')}
          label={name}
          items={files.items}
          header={files.header}
          current={files.current}
          align="left"
          fill
          buttonClass="choice inline-flex max-w-full items-center gap-1 text-base font-medium"
        />
        {#if files.at != null && files.count > 1}
          <span class="shrink-0 text-sm tabular-nums text-ink-muted">{t('file:file_position', { at: files.at, count: files.count })}</span>
        {/if}
      </div>
    {:else}
      <p class="name truncate text-base font-medium" title={name}>{name}</p>
    {/if}
    {#if status}
      <!-- 状態：区分（図標・数値）の間隔で区分、区切り文字なし -->
      <p class="flex items-center gap-3 text-sm tabular-nums text-ink-muted" role="status">{@render status()}</p>
    {/if}
    {#if actions}
      <div class="ml-auto flex flex-wrap items-center gap-2">{@render actions()}</div>
    {/if}
  </div>
  {#if ratio !== undefined}
    <div
      class="bar border border-border bg-surface-muted"
      class:unknown={ratio === null}
      role="progressbar"
      aria-label={t('file-subtitle:progress')}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={ratio === null ? undefined : Math.round(ratio * 100)}
    >
      <div class="fill" style="width: {(ratio ?? 0) * 100}%"></div>
    </div>
  {/if}
  {@render children?.()}
</section>

<style>
  .name {
    flex: 0 1 auto;
    min-width: 0;
    margin: 0;
  }
  .name :global(.choice) {
    padding: 0;
    border-radius: var(--ml-radius-sm);
  }
  .name :global(.choice:hover),
  .name :global(.choice:focus-visible) {
    color: var(--ml-accent);
  }
  .bar {
    height: var(--ml-sp-2);
    margin-top: var(--ml-sp-3);
    overflow: hidden;
  }
  .fill {
    height: 100%;
    background: var(--ml-accent);
  }
  /* 進行率不明：全幅の縞模様（動作なし、推論性能を優先） */
  .bar.unknown .fill {
    width: 100% !important;
    background: repeating-linear-gradient(90deg, var(--ml-accent) 0 8px, transparent 8px 16px);
  }
</style>
