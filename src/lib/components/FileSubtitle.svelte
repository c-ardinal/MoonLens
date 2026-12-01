<script lang="ts">
  import { t } from '$lib/i18n';
  import { holdMotion } from '$lib/pixel/motion.svelte';
  import PixelTitle from '$lib/components/PixelTitle.svelte';
  import MediaPlayer from '$lib/components/MediaPlayer.svelte';
  import { goto } from '$app/navigation';
  import { FileDown, FolderOpen, Square } from 'lucide-svelte';
  import FileBar from '$lib/components/FileBar.svelte';
  import MenuButton from '$lib/components/MenuButton.svelte';
  import {
    cancelBurnFileSubtitle,
    exportFileSubtitle,
    type SubtitleExportContent,
    type SubtitleExportFormat
  } from '$lib/ipc';
  import {
    PHASE_LABELS,
    isBatch,
    positionLabel,
    progressRatio,
    type FileSubtitleCue,
    type FileSubtitleJob
  } from '$lib/file-subtitle';
  import { timeLabel } from '$lib/subtitle-record';
  import { cueLines } from '$lib/media-player';
  import { errorText, type UiError } from '$lib/errors';
  import { notify, notifyError } from '$lib/toast.svelte';
  import BurnButton from '$lib/components/BurnButton.svelte';
  import { fileBurn } from '$lib/file-burn.svelte';
  import SplitPane from '$lib/components/SplitPane.svelte';
  import { fileSplit } from '$lib/file-split.svelte';
  import { FILE_SPLIT_DEFAULTS, mediaSplitKind } from '$lib/split';

  let {
    status,
    cues,
    media = null,
    notice = null,
    dragging = false,
    onpick,
    onstop
  }: {
    status: FileSubtitleJob;
    /** 生成済みの字幕の全件（開始時刻の昇順）。 */
    cues: FileSubtitleCue[];
    /** 再生対象の URL。取得不可の場合は null（再生画面を省略）。 */
    media?: string | null;
    /** ファイル選択側の通知（開始失敗等）。 */
    notice?: UiError | null;
    dragging?: boolean;
    onpick: () => void;
    onstop: () => void;
  } = $props();

  let content = $state<SubtitleExportContent>('translated');
  let list = $state<HTMLOListElement | null>(null);
  let player = $state<ReturnType<typeof MediaPlayer> | null>(null);
  /** 再生位置の字幕の番号（該当無しは -1）。 */
  let active = $state(-1);
  /** 再生中：一覧は末尾でなく再生位置の字幕へ追従。 */
  let playing = false;

  const running = $derived(status.phase === 'running');
  /** 再生対象の映像の有無（読込前は null）。 */
  let hasVideo = $state<boolean | null>(null);
  $effect(() => {
    void media;
    hasVideo = null;
  });
  /** 左右の比率の保存単位（動画・音声）。 */
  const kind = $derived(mediaSplitKind(status.name, hasVideo));
  const ratio = $derived(progressRatio(status));
  const batch = $derived(isBatch(status));
  // 推論中は演出を停止（翻訳性能を優先）
  $effect(() => (running ? holdMotion() : undefined));

  // 末尾を表示中の場合のみ、追加分へ追従（再生中は再生位置の字幕へ追従）
  let follow = true;
  $effect.pre(() => {
    void cues.length;
    follow = !list || list.scrollHeight - list.scrollTop - list.clientHeight < 48;
  });
  $effect(() => {
    void cues.length;
    if (list && follow && !playing) list.scrollTop = list.scrollHeight;
  });

  // 表示内容の変更：行数の増減後も再生位置の字幕を表示範囲内へ維持
  $effect(() => {
    void content;
    if (active >= 0) list?.children[active]?.scrollIntoView({ block: 'nearest' });
  });

  function onactive(index: number, isPlaying: boolean) {
    active = index;
    playing = isPlaying;
    if (index < 0 || !list) return;
    list.children[index]?.scrollIntoView({ block: 'nearest' });
  }

  const CONTENT_LABELS: [SubtitleExportContent, string][] = [
    ['translated', 'common:translated_text'],
    ['original', 'common:source'],
    ['both', 'common:both']
  ];

  // 字幕合成：保存先の選択後、本体側で逐次処理（状態は画面の切替後も保持）
  fileBurn.listen();
  const burning = $derived(fileBurn.running);
  const burnPercent = $derived(fileBurn.percent);
  const startBurn = () => fileBurn.start(content, status.duration_ms);

  async function save(format: SubtitleExportFormat) {
    try {
      const path = await exportFileSubtitle(format, content);
      if (path) notify(t('common:exported_file', { file: path.split(/[\\/]/).pop() ?? '' }));
    } catch (e) {
      notifyError(t('common:export_failed_error', { error: errorText(e) }));
    }
  }
</script>

<main class="px-body fit mx-auto flex max-w-6xl flex-col gap-4 px-4 py-6 sm:px-6" data-fit-viewport>
  <header class="flex flex-wrap items-end justify-between gap-3">
    <div class="min-w-0">
      <div class="page-title"><PixelTitle text={t('common:file_translation')} tag="h1" height={40} fit /></div>
    </div>
    <div class="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-2">
      <label class="flex items-center gap-1.5 text-sm text-ink-muted">
        {t('file-subtitle:shown_content')}
        <select
          class="rounded-ml-sm border border-border bg-surface px-2 py-1.5 text-sm text-ink"
          title={t('file-subtitle:subtitle_content')}
          aria-label={t('file-subtitle:subtitle_content')}
          bind:value={content}
        >
          {#each CONTENT_LABELS as [value, label] (value)}
            <option {value}>{t(label)}</option>
          {/each}
        </select>
      </label>
      <button
        class="inline-flex items-center gap-1.5 rounded-ml-sm border border-accent bg-accent px-3 py-1.5 text-sm font-medium text-white shadow-ml transition hover:opacity-90 disabled:opacity-50"
        onclick={onpick}
      >
        <FolderOpen class="h-4 w-4" />{t('file:open_file')}
      </button>
    </div>
  </header>

  {#if notice}
    <p class="rounded-ml border border-red-500/50 bg-red-500/10 p-3 text-sm break-words whitespace-pre-line text-red-500" role="alert">
      {notice.message}
      {#if notice.fix}
        <button class="ml-1 text-accent underline-offset-2 hover:underline" onclick={() => goto(notice!.fix!.route)}>
          {notice.fix.label}
        </button>
      {/if}
    </p>
  {/if}

  <FileBar name={status.name} {dragging} ratio={running && ratio === null ? null : (ratio ?? 0)} status={jobState} actions={jobActions}>
    {#if status.phase === 'failed' && status.error}
      <p class="mt-2 text-sm break-words text-red-500" role="alert">{status.error}</p>
    {/if}
    {#if batch}
      <!-- 複数ファイル：待機中（処理順）、終了済み（新しい順）。処理中のファイルは上段 -->
      <ul class="batch mt-3 border-t border-border pt-2 text-sm" aria-label={t('file-subtitle:files')}>
        {#each status.queued as name, i (i)}
          <li>
            <span class="truncate text-ink-muted" title={name}>{name}</span>
            <span class="text-ink-faint">{t('file-subtitle:queued')}</span>
          </li>
        {/each}
        {#each [...status.finished].reverse() as f, i (i)}
          <li>
            <span class="truncate" title={f.name}>{f.name}</span>
            <span class="tabular-nums {f.phase === 'failed' ? 'text-red-500' : 'text-ink-muted'}" title={f.error ?? undefined}>
              {#if f.phase === 'failed' && f.error}{f.error}{:else}{t(PHASE_LABELS[f.phase])}・{t('file-subtitle:cues_n', { n: f.cues })}{/if}
            </span>
          </li>
        {/each}
      </ul>
    {/if}
  </FileBar>

  {#if media}
    <!-- 最小幅：左側＝再生画面の操作バー（3 時間超の時刻表示・シークバーを含む 1 行）、右側＝字幕一覧 -->
    <SplitPane
      ratio={fileSplit.ratios[kind]}
      defaultRatio={FILE_SPLIT_DEFAULTS[kind]}
      onchange={(r) => fileSplit.set(kind, r)}
      label={t('file:display_width')}
      minStart={40}
      minEnd={16}
    >
      {#snippet start()}
        {#key media}
          <MediaPlayer bind:this={player} url={media!} {cues} {status} {content} {onactive} onmedia={(v) => (hasVideo = v)} />
        {/key}
      {/snippet}
      {#snippet end()}{@render cueList()}{/snippet}
    </SplitPane>
  {:else}
    <div class="body">{@render cueList()}</div>
  {/if}
</main>

{#snippet cueList()}
    <section class="cues rounded-ml border border-border bg-surface-elevated" aria-label={t('file-subtitle:subtitles')}>
      <h2 class="border-b border-border px-4 py-2 text-sm text-ink-muted">{t('file-subtitle:subtitles')}</h2>
      {#if cues.length === 0}
        <p class="px-4 py-3 text-sm text-ink-faint">
          {running ? t('file-subtitle:waiting_for_first_subtitle') : t('file-subtitle:no_subtitles')}
        </p>
      {:else}
        <ol bind:this={list}>
          {#each cues as cue, i (cue.start_ms)}
            <li class:active={i === active}>
              <button
                class="cue"
                disabled={!media}
                title={media ? t('file-subtitle:jump_to_cue') : undefined}
                aria-current={i === active ? 'true' : undefined}
                onclick={() => player?.seek(cue.start_ms)}
              >
                <span class="time tabular-nums text-ink-faint">{timeLabel(cue.start_ms)}</span>
                <span class="min-w-0">
                  {#each cueLines(cue, content) as line, n (n)}
                    <span class="block break-words {n > 0 ? 'text-sm text-ink-muted' : ''}">{line}</span>
                  {/each}
                </span>
              </button>
            </li>
          {/each}
        </ol>
      {/if}
    </section>
{/snippet}

  {#snippet jobState()}
    {t(PHASE_LABELS[status.phase])}・{positionLabel(status)}・{t('file-subtitle:cues_n', { n: status.cues })}
  {/snippet}
  {#snippet jobActions()}
    <!-- 合成は文字起こしと独立：別ファイルの処理中も中止可能 -->
    {#if burning}
      <button class="sbtn" onclick={() => cancelBurnFileSubtitle()}>
        <Square class="h-3.5 w-3.5" />{t('file-burn:cancel', { n: burnPercent ?? 0 })}
      </button>
    {/if}
    {#if running}
      <button class="sbtn" onclick={onstop}><Square class="h-3.5 w-3.5" />{t('common:cancel')}</button>
    {:else}
      <MenuButton
        icon={FileDown}
        title={t('common:export')}
        label={t('common:export')}
        buttonClass="sbtn"
        items={[
          { id: 'srt', label: t('common:export_srt'), enabled: status.cues > 0, run: () => save('srt') },
          { id: 'txt', label: t('common:export_text'), enabled: status.cues > 0, run: () => save('txt') }
        ]}
      />
      {#if !burning}
        <BurnButton disabled={status.cues === 0} onstart={startBurn} />
      {/if}
    {/if}
  {/snippet}

<style>
  /* 複数ファイルの一覧：名称（残余の幅）と状態。長い一覧は欄内で送り */
  .batch {
    max-height: 7.5rem;
    overflow-y: auto;
  }
  .batch li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: var(--ml-sp-3);
    padding-block: var(--ml-sp-1);
  }
  .batch li > :last-child {
    max-width: 24rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* 1 画面収容：見出し行・進行状況の残余を字幕一覧へ配分 */
  main.fit {
    overflow-y: hidden;
  }
  /* 再生画面と字幕一覧：残余の高さを配分 */
  .body {
    display: grid;
    flex: 1 1 0;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--ml-sp-4);
    min-height: 0;
  }
  .cues {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  ol {
    flex: 1 1 0;
    min-height: 0;
    margin: 0;
    padding: var(--ml-sp-2) var(--ml-sp-2);
    overflow-y: auto;
    list-style: none;
  }
  .cue {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: var(--ml-sp-3);
    width: 100%;
    padding: var(--ml-sp-1) var(--ml-sp-2);
    text-align: left;
    border-left: 2px solid transparent;
  }
  .cue:not(:disabled):hover {
    background: var(--ml-surface-muted);
  }
  li.active .cue {
    border-left-color: var(--ml-accent);
    background: var(--ml-accent-soft);
  }
</style>
