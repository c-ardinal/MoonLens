<script lang="ts">
  import { t } from '$lib/i18n';
  /**
   * 履歴詳細の記録（音声翻訳・動画字幕の行、ファイル翻訳の段落）：行一覧（行単位の原文・訳文コピー）。
   * 行一覧は仮想スクロール（長大な記録でも描画量は一定）。
   * 履歴詳細の枠内へ配置（見出し・本文の 2 部）。記録なしの履歴は `plain`（原文・訳文）を表示。
   */
  import type { Snippet } from 'svelte';
  import { Copy } from 'lucide-svelte';
  import InfoButton from '$lib/components/InfoButton.svelte';
  import VirtualList from '$lib/components/VirtualList.svelte';
  import { historyInfo } from '$lib/info-rows';
  import { copyText } from '$lib/toast.svelte';
  import { formatDate } from '$lib/date-format.svelte';
  import { getSubtitleRecord, type HistoryEntry, type SubtitleRecord } from '$lib/ipc';
  import { durationLabel, timeLabel } from '$lib/subtitle-record';

  let {
    entry,
    plain
  }: {
    entry: HistoryEntry;
    /** 記録なしの履歴の本文（原文・訳文）。 */
    plain: Snippet;
  } = $props();

  /** undefined：読込中、null：記録なし。 */
  let record = $state<SubtitleRecord | null | undefined>(undefined);

  /** ファイル翻訳の記録（行の時刻欄＝ページ番号）。 */
  const isDocument = $derived(entry.kind === 'document');
  /** 1 時間以上の記録は時刻欄を拡幅（H:MM:SS）。 */
  const long = $derived(!isDocument && (record?.lines.at(-1)?.end_ms ?? 0) >= 3_600_000);

  // 項目の切替で記録を再取得。履歴の原文・訳文の変化（記録中の行追加、一覧の再読込で検出）でも
  // 再取得し表示を最新へ更新。同一項目の再取得中は表示を維持。
  const entryId = $derived(entry.id);
  const texts = $derived(`${entry.source_text}\u0000${entry.result_text}`);
  let shown = -1;
  $effect(() => {
    const id = entryId;
    void texts;
    if (shown !== id) record = undefined;
    shown = id;
    getSubtitleRecord(id)
      .then((r) => {
        if (entry.id === id) record = r;
      })
      .catch(() => {
        if (entry.id === id) record = null;
      });
  });
</script>

<div class="flex flex-wrap items-center gap-2 border-b border-border px-4 py-3 text-xs text-ink-faint">
  <time datetime={new Date(entry.created_at * 1000).toISOString()}>{formatDate(entry.created_at)}</time>
  {#if record}
    <span class="min-w-0 break-words rounded-full bg-surface-muted px-2 py-0.5">{t(entry.kind === 'file_subtitle' || isDocument ? 'subtitle-record-detail:file_source' : 'subtitle-record-detail:audio_source', { source: record.source })}</span>
    {#if !isDocument}<span class="tabular-nums">{durationLabel(record.lines)}</span>{/if}
  {/if}
  <span class="ml-auto"><InfoButton rows={historyInfo(entry, record)} /></span>
</div>

{#snippet lineText(text: string, label: string, title: string, cls: string)}
  <div class="flex items-start gap-2">
    <p class="min-w-0 flex-1 leading-relaxed break-words whitespace-pre-wrap {cls}">{text}</p>
    <button class="line-copy" {title} aria-label={title} onclick={() => copyText(text, label)}>
      <Copy class="h-3.5 w-3.5" />
    </button>
  </div>
{/snippet}

{#if record}
  <VirtualList
    items={record.lines}
    key={(l) => l.seq}
    estimate={56}
    gap={12}
    class="scrollbar-minimal min-h-0 flex-1 p-4"
    label={t(isDocument ? 'subtitle-record-detail:paragraphs' : 'subtitle-record-detail:subtitle_lines')}
  >
    {#snippet row(l, i)}
      <div class="grid grid-cols-[var(--tc)_minmax(0,1fr)] gap-2" style:--tc={long ? '7.5rem' : '5rem'}>
        {#if isDocument}
          <span class="text-xs tabular-nums text-ink-faint">{#if i === 0 || record?.lines[i - 1].start_ms !== l.start_ms}{t('subtitle-record-detail:page_number', { page: l.start_ms })}{/if}</span>
        {:else}
          <time class="text-xs tabular-nums text-ink-faint">{timeLabel(l.start_ms)}</time>
        {/if}
        <div class="min-w-0">
          {#if l.original}
            {@render lineText(l.original, t('common:source'), t('common:copy_source'), 'font-mono text-xs text-ink-muted')}
          {/if}
          {#if l.translated}
            {@render lineText(l.translated, t('common:translated_text'), t('common:copy_translation'), 'text-sm')}
          {/if}
        </div>
      </div>
    {/snippet}
  </VirtualList>
{:else if record === undefined}
  <div class="p-4">
    <p class="text-sm text-ink-muted">{t('common:loading')}</p>
  </div>
{:else}
  {@render plain()}
{/if}

<style>
  /* 行単位のコピー：本文の行内へ配置する小型の図標ボタン */
  .line-copy {
    flex: none;
    display: inline-flex;
    padding: var(--ml-sp-1);
    color: var(--ml-ink-faint);
  }
  .line-copy:hover,
  .line-copy:focus-visible {
    color: var(--ml-ink);
  }
</style>
