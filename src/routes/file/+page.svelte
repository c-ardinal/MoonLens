<script lang="ts">
  import { t } from '$lib/i18n';
  import PixelTitle from '$lib/components/PixelTitle.svelte';
  import ImageTranslate, { type ImageInput } from '$lib/components/ImageTranslate.svelte';
  import FileSubtitle from '$lib/components/FileSubtitle.svelte';
  import { onDestroy, onMount, untrack } from 'svelte';
  import { goto } from '$app/navigation';
  import { Captions, ChevronLeft, ChevronRight, Clapperboard, FolderOpen, ImageIcon } from 'lucide-svelte';
  import {
    cancelFileSubtitle,
    fileSubtitleCues,
    fileSubtitleMediaUrl,
    fileSubtitleStatus,
    onFileSubtitle,
    pickInputFiles,
    readImageFile,
    startFileSubtitle
  } from '$lib/ipc';
  import { IDLE, PHASE_LABELS, applyUpdate, isJob, type FileSubtitleCue, type FileSubtitleStatus } from '$lib/file-subtitle';
  import { MAX_IMAGE_BYTES, baseName, firstImageFile } from '$lib/image-translate';
  import { fileKind, initialView, type FileView } from '$lib/file-open';
  import { parseError, type UiError } from '$lib/errors';
  import { fileDrop, takeDropped } from '$lib/file-drop.svelte';

  /** 表示中の画面。ファイルの種別で確定（画像：画像翻訳、動画・音声：字幕生成）。 */
  let view = $state<FileView>('idle');
  let image = $state<ImageInput | null>(null);
  /** 字幕生成のジョブ（画像の表示中も本体側で継続）。 */
  let status = $state<FileSubtitleStatus>(IDLE);
  const job = $derived(isJob(status) ? status : null);
  /** 生成済みの字幕の全件（再生画面の同期表示・一覧用）。 */
  let cues = $state<FileSubtitleCue[]>([]);
  /** 再生対象の URL（ジョブの開始時に取得）。 */
  let media = $state<string | null>(null);
  let error = $state<UiError | null>(null);
  const dragging = $derived(fileDrop.dragging);
  /** 表示対象の画像の一覧（ファイル選択・ドロップ）と表示中の番号。ペースト画像は一覧外。 */
  let images = $state<string[]>([]);
  let imageAt = $state(0);
  /** 画面の初期化（ジョブの状態の取得）の完了。ドロップの処理は完了後。 */
  let ready = $state(false);
  let opened = 0;
  const unlisteners: (() => void)[] = [];

  /** 画像を表示。表示の可否を返却（不可の場合は理由を通知）。 */
  function showImage(bytes: Uint8Array, name: string): boolean {
    if (bytes.byteLength > MAX_IMAGE_BYTES) {
      error = { code: 'error', message: t('common:image_too_large_limit_40_mb'), fix: null };
      return false;
    }
    image = { id: ++opened, bytes, name };
    view = 'image';
    return true;
  }

  /** 一覧の画像を表示。失敗時は表示中の画面を維持し、理由を通知。表示の可否を返却。 */
  async function showImageAt(index: number): Promise<boolean> {
    const path = images[index];
    if (!path) return false;
    error = null;
    try {
      if (!showImage(new Uint8Array(await readImageFile(path)), baseName(path))) return false;
      imageAt = index;
      return true;
    } catch (e) {
      error = parseError(e);
      return false;
    }
  }

  /**
   * 前後の画像へ移動。読込不可の画像は理由を通知し、次の画像を表示（残りの画像への到達を維持）。
   */
  async function stepImage(dir: 1 | -1) {
    let skipped: UiError | null = null;
    for (let i = imageAt + dir; i >= 0 && i < images.length; i += dir) {
      if (await showImageAt(i)) {
        error = skipped;
        return;
      }
      skipped ??= error;
    }
  }

  /**
   * ファイルを開始：種別で処理を振分け（画像：一覧で順次表示、動画・音声：字幕生成を順次実行）。
   * 失敗時は表示中の画面を維持し、理由を通知。
   */
  async function open(paths: string[]) {
    if (paths.length === 0) return;
    error = null;
    const imagePaths = paths.filter((p) => fileKind(p) === 'image');
    const mediaPaths = paths.filter((p) => fileKind(p) === 'media');
    if (mediaPaths.length > 0) {
      try {
        const next = await startFileSubtitle(mediaPaths);
        const newFile = next.file !== status.file;
        status = next;
        if (newFile) {
          reloads++;
          cues = [];
          await loadMedia();
        }
        if (imagePaths.length === 0) view = 'media';
      } catch (e) {
        error = parseError(e);
      }
    }
    if (imagePaths.length > 0) {
      const failure = error;
      images = imagePaths;
      imageAt = -1;
      await stepImage(1);
      // 字幕生成側の失敗を画像の表示後も通知
      error ??= failure;
    }
  }

  /** 再生対象の URL を取得。失敗時は再生画面を省略（字幕の生成・保存は継続）。 */
  async function loadMedia() {
    try {
      media = await fileSubtitleMediaUrl();
    } catch {
      media = null;
    }
  }

  /** 再取得の世代：古い応答（後発の再取得・新規ジョブの開始より前）の適用を抑止。 */
  let reloads = 0;

  /** 取りこぼしの検知時：字幕の全件を再取得。 */
  async function reloadCues() {
    const seq = ++reloads;
    try {
      const got = await fileSubtitleCues();
      if (seq !== reloads) return;
      cues = got;
      // 応答が最新の件数より過少（通知との順序の逆転）：再度取得
      if (got.length < status.cues) reloadCues();
    } catch {
      /* 次の変化で再試行 */
    }
  }

  async function pick() {
    try {
      await open(await pickInputFiles());
    } catch (e) {
      error = parseError(e);
    }
  }

  async function stop() {
    try {
      status = await cancelFileSubtitle();
    } catch (e) {
      error = parseError(e);
    }
  }

  async function onPaste(e: ClipboardEvent) {
    if (e.target instanceof Element && e.target.closest('input, textarea, select, [contenteditable]')) return;
    const file = firstImageFile(e.clipboardData?.files);
    if (!file) return;
    e.preventDefault();
    error = null;
    images = [];
    showImage(new Uint8Array(await file.arrayBuffer()), file.name || t('image:pasted_image'));
  }

  onMount(async () => {
    window.addEventListener('paste', onPaste);
    unlisteners.push(() => window.removeEventListener('paste', onPaste));
    try {
      status = (await fileSubtitleStatus()) ?? IDLE;
      if (isJob(status)) await Promise.all([reloadCues(), loadMedia()]);
      if (view === 'idle') view = initialView(status);
      unlisteners.push(
        await onFileSubtitle((update) => {
          const started = !isJob(status) && isJob(update.status);
          // 順番待ちの次のファイルへ移行：字幕・再生対象を入替
          const newFile = isJob(status) && update.status.file !== status.file;
          status = update.status;
          if (newFile) {
            reloads++;
            cues = [];
            loadMedia();
          }
          // ファイル未選択の表示中にジョブを検知：進行状況へ移行
          if (view === 'idle') view = initialView(status);
          if (started && !media) loadMedia();
          const next = applyUpdate(cues, update);
          if (next.cues !== cues) cues = next.cues;
          if (next.reload) reloadCues();
        })
      );
    } catch {
      /* pure frontend dev */
    }
    ready = true;
  });

  // ドロップされたファイル（他画面でのドロップを含む）を処理
  $effect(() => {
    if (!ready || !fileDrop.pending) return;
    const paths = takeDropped();
    if (paths) untrack(() => open(paths));
  });

  onDestroy(() => unlisteners.forEach((u) => u()));
</script>

{#if view === 'image' && image}
  <ImageTranslate {image} notice={error} {dragging} onpick={pick}>
    {#snippet extra()}
      {#if images.length > 1}
        <!-- 複数の画像：前後の画像へ切替 -->
        <span class="inline-flex items-center gap-1" data-part="image-pager">
          <button
            class="sbtn icon neutral"
            title={t('file:previous_image')}
            aria-label={t('file:previous_image')}
            disabled={imageAt === 0}
            onclick={() => stepImage(-1)}
          >
            <ChevronLeft class="h-3.5 w-3.5" />
          </button>
          <span class="text-sm tabular-nums text-ink-muted">{imageAt + 1} / {images.length}</span>
          <button
            class="sbtn icon neutral"
            title={t('file:next_image')}
            aria-label={t('file:next_image')}
            disabled={imageAt >= images.length - 1}
            onclick={() => stepImage(1)}
          >
            <ChevronRight class="h-3.5 w-3.5" />
          </button>
        </span>
      {/if}
      {#if job}
        <!-- 字幕生成のジョブへの復帰（画像の表示中も本体側で継続） -->
        <button class="sbtn" data-action="show-subtitle-job" onclick={() => ((error = null), (view = 'media'))}>
          <Captions class="h-3.5 w-3.5" />{t('file:subtitle_job_state', { state: t(PHASE_LABELS[job.phase]) })}
        </button>
      {/if}
    {/snippet}
  </ImageTranslate>
{:else if view === 'media' && job}
  <FileSubtitle status={job} {cues} {media} notice={error} {dragging} onpick={pick} onstop={stop} />
{:else}
  <main class="px-body mx-auto flex max-w-6xl flex-col gap-4 px-4 py-6 sm:px-6">
    <header class="flex flex-wrap items-end justify-between gap-3">
      <div class="min-w-0">
        <div class="page-title"><PixelTitle text={t('common:file_translation')} tag="h1" height={40} fit /></div>
      </div>
      <div class="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-2">
        <button
          class="inline-flex items-center gap-1.5 rounded-ml-sm border border-accent bg-accent px-3 py-1.5 text-sm font-medium text-white shadow-ml transition hover:opacity-90"
          onclick={pick}
        >
          <FolderOpen class="h-4 w-4" />{t('file:open_file')}
        </button>
      </div>
    </header>

    {#if error}
      <p class="rounded-ml border border-red-500/50 bg-red-500/10 p-3 text-sm break-words text-red-500" role="alert">
        {error.message}
        {#if error.fix}
          <button class="ml-1 text-accent underline-offset-2 hover:underline" onclick={() => goto(error!.fix!.route)}>
            {error.fix.label}
          </button>
        {/if}
      </p>
    {/if}

    <button
      class="flex min-h-72 flex-col items-center justify-center gap-4 rounded-ml border-2 border-dashed p-8 text-center transition {dragging
        ? 'border-accent bg-accent-soft'
        : 'border-ink-faint/50 bg-surface-elevated hover:border-accent/60'}"
      onclick={pick}
    >
      <span class="text-base font-medium">{t('file:drop_a_file')}</span>
      <!-- 種別と処理の対応（振分けは自動） -->
      <span class="kinds text-left text-sm">
        <ImageIcon class="h-6 w-6 text-ink-faint" />
        <span>
          <span class="block font-medium">{t('file:kind_image')}</span>
          <span class="block text-ink-muted">{t('file:kind_image_hint')}</span>
        </span>
        <Clapperboard class="h-6 w-6 text-ink-faint" />
        <span>
          <span class="block font-medium">{t('file:kind_media')}</span>
          <span class="block text-ink-muted">{t('file:kind_media_hint')}</span>
        </span>
      </span>
      <span class="text-sm text-ink-muted">{t('file:click_to_choose')}</span>
    </button>
  </main>
{/if}

<style>
  .kinds {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    align-items: center;
    gap: var(--ml-sp-3) var(--ml-sp-3);
    max-width: 100%;
  }
</style>
