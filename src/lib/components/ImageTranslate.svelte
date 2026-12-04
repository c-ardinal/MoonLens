<script module lang="ts">
  import type { CaptureFlowResult } from '$lib/ipc';

  /**
   * 翻訳の実行番号。画面の再生成後も一意（本体側は破棄済みの画面の翻訳を継続し、
   * 進行通知へ実行番号を付与するため、再生成後の画面での誤受信を回避）。
   */
  let lastRun = 0;
</script>

<script lang="ts">
  import { t } from '$lib/i18n';
  import StatusDetail from '$lib/components/StatusDetail.svelte';
  import { statusMark } from '$lib/status';
  import { holdMotion } from '$lib/pixel/motion.svelte';
  import PixelTitle from '$lib/components/PixelTitle.svelte';
  import InfoButton from '$lib/components/InfoButton.svelte';
  import FileBar from '$lib/components/FileBar.svelte';
  import type { FileChoice } from '$lib/file-list';
  import SplitPane from '$lib/components/SplitPane.svelte';
  import { fileSplit } from '$lib/file-split.svelte';
  import { FILE_SPLIT_DEFAULTS } from '$lib/split';
  import { resultInfo } from '$lib/info-rows';
  import { onDestroy, onMount, tick, untrack, type Snippet } from 'svelte';
  import { goto } from '$app/navigation';
  import { Copy, Eye, EyeOff, FolderOpen, Loader2, Maximize, RotateCw, ZoomIn, ZoomOut } from 'lucide-svelte';
  import {
    getSettings,
    onImageAnalysis,
    onImageProgress,
    onTranslateChunk,
    translateImage,
    type LensBlock
  } from '$lib/ipc';
  import {
    LANGUAGES,
    applyStreaming,
    rgb,
    blockCssRect,
    blockPaint,
    groupFontCaps,
    growRoom,
    joinedText,
    sameCaps,
    sizeGroupKey,
    type FittedSize
  } from '$lib/lens-overlay';
  import FlowText from '$lib/components/FlowText.svelte';
  import AlignedText from './AlignedText.svelte';
  import { alignmentFor } from '$lib/align.svelte';
  import { scanlineHole } from '$lib/pixel/scanline';
  import { parseError, type UiError } from '$lib/errors';
  import { extractText } from '$lib/result';
  import { copyText } from '$lib/toast.svelte';
  import { containSize, nextZoom, viewKey, ZOOM_MAX, ZOOM_MIN } from '$lib/image-translate';
  import AsideText, { type AsideItem } from './AsideText.svelte';
  import { FILE_DISPLAY_MODES, blockLines, marginWidth, parseDisplay, type DisplayMode } from '$lib/lens-display';

  /**
   * 翻訳対象の画像。`id` の変化で翻訳を開始（同一画像の再指定を含む）。
   * PDF のページ：`translate` で翻訳の経路を指定、`cached`・`ondone` で翻訳結果を保持（再表示時の再翻訳を回避）。
   */
  export type ImageInput = {
    id: number;
    bytes: Uint8Array;
    name: string;
    translate?: (bytes: Uint8Array, run: number, target: string) => Promise<CaptureFlowResult>;
    cached?: (target: string) => CaptureFlowResult | null;
    ondone?: (result: CaptureFlowResult, target: string) => void;
    /** 表示時の訳文言語（履歴からの再表示：保存済みの結果の言語）。省略時は選択中の言語。 */
    target?: string;
  };

  let {
    image,
    kind = 'image',
    notice = null,
    dragging = false,
    onpick,
    onrotate,
    onstep,
    ratio,
    status,
    actions,
    pager,
    files
  }: {
    image: ImageInput;
    /** 左右の比率の保存単位（画像・PDF）。 */
    kind?: 'image' | 'pdf';
    /** ファイル選択側の通知（読込失敗等）。 */
    notice?: UiError | null;
    dragging?: boolean;
    onpick: () => void;
    /** 表示中の画像の回転（時計回り 90 度）。 */
    onrotate?: () => void;
    /** 前後の画像・ページへ移動（← →・PageUp・PageDown）。 */
    onstep?: (dir: 1 | -1) => void;
    /** 対象欄の進行率（`FileBar`）。 */
    ratio?: number | null;
    /** 対象欄の状態の表示（一括翻訳の進捗等）。 */
    status?: Snippet;
    /** 対象欄の操作（中止・出力・字幕生成の状況への復帰等）。 */
    actions?: Snippet;
    /** 表示操作の前後移動（PDF の複数ページ）。 */
    pager?: Snippet;
    /** 対象欄のファイル一覧（複数ファイルの切替）。 */
    files?: FileChoice;
  } = $props();

  const TARGET_KEY = 'moonlens.image.target';
  const DISPLAY_KEY = 'moonlens.image.display';

  /** 訳文の表示形式（`lens-display.ts`）。前回選択を保持。 */
  let display = $state<DisplayMode>(loadDisplay());
  function loadDisplay(): DisplayMode {
    try {
      const v = parseDisplay(localStorage.getItem(DISPLAY_KEY));
      return v === 'outside' ? 'overlay' : v;
    } catch {
      return 'overlay';
    }
  }
  function setDisplay(v: string) {
    display = parseDisplay(v);
    try {
      localStorage.setItem(DISPLAY_KEY, display);
    } catch {
      /* storage unavailable */
    }
  }
  /** 直下表示：画像の右側の余白欄（配置不可の段落の退避先）。 */
  const MARGIN_GAP = 8;
  /** 訳文帯の下端（余白欄の帯が画像の下端を超過する場合、枠内で縦スクロール）。 */
  let asideBottom = $state(0);

  let imgEl = $state<HTMLImageElement | null>(null);
  /** 画像枠の内寸（CSS px）と画像の原寸。表示寸法は枠へ収まる最大の等比。 */
  let room = $state({ w: 0, h: 0, zoom: 1 });
  let natural = $state({ w: 0, h: 0 });
  // 拡大の上限：表示上の原寸（本文画面の拡縮を相殺）
  const margin = $derived(display === 'below' ? marginWidth(room.w) : 0);
  const shown = $derived(
    containSize(natural, { ...room, w: Math.max(0, room.w - (margin ? margin + MARGIN_GAP : 0)) }, 1 / room.zoom)
  );
  /** 表示倍率（1：枠へ収まる寸法）。画像の切替で 1 へ復帰。 */
  let zoom = $state(1);
  let roomEl = $state<HTMLElement | null>(null);
  /** 重畳の描画領域（画像＋直下表示の余白欄）の寸法（倍率の適用前）。 */
  const stageW = $derived(shown.w + (margin ? margin + MARGIN_GAP : 0));
  const stageH = $derived(Math.max(shown.h, margin ? asideBottom : 0));
  let scroller = $state<HTMLElement | null>(null);
  let zoomer = $state<HTMLElement | null>(null);
  /** 拡大縮小：画面上の点（既定：枠の中心）の位置を維持。 */
  async function zoomTo(next: number, at?: { x: number; y: number }) {
    const z = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, next));
    if (z === zoom || !scroller || !zoomer) return;
    const sr = scroller.getBoundingClientRect();
    const p = at ?? { x: sr.left + sr.width / 2, y: sr.top + sr.height / 2 };
    const zr = zoomer.getBoundingClientRect();
    const k = z / zoom;
    const ox = p.x - zr.left;
    const oy = p.y - zr.top;
    zoom = z;
    await tick();
    if (!scroller || !zoomer) return;
    // 画面上の距離（本文画面の CSS zoom の適用後）→ スクロール量（適用前）
    const nr = zoomer.getBoundingClientRect();
    scroller.scrollLeft += (nr.left + ox * k - p.x) / room.zoom;
    scroller.scrollTop += (nr.top + oy * k - p.y) / room.zoom;
  }
  /** Ctrl＋ホイール：拡大縮小（受動的でない登録が必要）。 */
  function wheelZoom(node: HTMLElement) {
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      zoomTo(nextZoom(zoom, e.deltaY < 0 ? 1 : -1), { x: e.clientX, y: e.clientY });
    };
    node.addEventListener('wheel', onWheel, { passive: false });
    return { destroy: () => node.removeEventListener('wheel', onWheel) };
  }
  /** 拡大時のドラッグ移動（訳文・原文の文字の上は文字選択を優先、中ボタンは常時移動）。 */
  let panning: { id: number; x: number; y: number } | null = null;
  let panned = $state(false);
  function panStart(e: PointerEvent) {
    if (!scroller || zoom <= 1) return;
    const onText = e.target instanceof Element && !!e.target.closest('.block-box, .selectable');
    if (!(e.button === 1 || (e.button === 0 && !onText))) return;
    e.preventDefault();
    panning = { id: e.pointerId, x: e.clientX, y: e.clientY };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    panned = true;
  }
  function panMove(e: PointerEvent) {
    if (!panning || panning.id !== e.pointerId || !scroller) return;
    scroller.scrollLeft -= (e.clientX - panning.x) / room.zoom;
    scroller.scrollTop -= (e.clientY - panning.y) / room.zoom;
    panning = { ...panning, x: e.clientX, y: e.clientY };
  }
  function panEnd(e: PointerEvent) {
    if (panning?.id !== e.pointerId) return;
    panning = null;
    panned = false;
  }
  /** キー操作：← →・PageUp・PageDown で移動、＋・−・0 で拡大縮小。入力欄の操作中は対象外。 */
  function onKey(e: KeyboardEvent) {
    if (e.defaultPrevented || e.altKey || e.metaKey) return;
    const el = e.target instanceof Element ? e.target : null;
    if (el?.closest('input, textarea, select, [contenteditable]:not([contenteditable="false"])')) return;
    switch (viewKey(e.key, e.ctrlKey)) {
      case 'previous':
        if (!onstep) return;
        onstep(-1);
        break;
      case 'next':
        if (!onstep) return;
        onstep(1);
        break;
      case 'zoom-in':
        zoomTo(nextZoom(zoom, 1));
        break;
      case 'zoom-out':
        zoomTo(nextZoom(zoom, -1));
        break;
      case 'fit':
        zoomTo(1);
        break;
      default:
        return;
    }
    e.preventDefault();
  }
  let imageUrl = $state<string | null>(null);
  let imageName = $state('');
  let imageBytes: Uint8Array | null = null;
  /** Image px per CSS px of the shown image. */
  let scale = $state(1);
  let blocks = $state<LensBlock[]>([]);
  /** Fitted font size of each drawn translation and the size shared by its label group, by block. */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  const fits = new Map<string, FittedSize>();
  let fontCaps = $state.raw<Record<string, number>>({});
  const blockKey = (b: LensBlock, i: number) => `${i}:${b.source}`;
  function placed(key: string, fit: number, group: string | null) {
    fits.set(key, { group, fit });
    // Written after the layout effect that reported it, so the box
    // lays out again with its cap (or without it, once out of a group).
    queueFontCaps();
  }
  let capsQueued = false;
  function queueFontCaps() {
    if (capsQueued) return;
    capsQueued = true;
    queueMicrotask(() => {
      capsQueued = false;
      const caps = Object.fromEntries(groupFontCaps(fits));
      if (!sameCaps(caps, fontCaps)) fontCaps = caps;
    });
  }
  $effect(() => {
    const keys = new Set(blocks.map(blockKey));
    for (const key of fits.keys()) if (!keys.has(key)) fits.delete(key);
    // The members left behind share the cap of those still shown.
    queueFontCaps();
  });
  let result = $state<CaptureFlowResult | null>(null);
  let busy = $state(false);
  // 推論中はメインウィンドウの演出を停止
  $effect(() => (busy ? holdMotion() : undefined));
  let phase = $state<'ocr' | 'translate'>('ocr');
  let error = $state<UiError | null>(null);
  // 表示は新規の失敗を優先：ファイル選択側の通知の到着時、従前の翻訳エラーを破棄
  $effect(() => {
    if (notice) error = null;
  });
  const shownError = $derived(error ?? notice);
  let showOriginal = $state(false);
  let target = $state('ja');

  let run = 0;
  let streamBase: LensBlock[] = [];
  let streamInto: number[] | undefined;
  let streamed = '';
  const unlisteners: (() => void)[] = [];

  /** Text result without blocks (QR code, or OCR-only output). */
  const plainText = $derived(result && blocks.length === 0 ? extractText(result.result) : '');
  const crop = $derived(
    result?.image_size ? { x: 0, y: 0, w: result.image_size[0], h: result.image_size[1] } : null
  );

  /** 直下・吹出し：訳文の段落と非遮蔽の対象（認識済の全原文）。 */
  const asideItems = $derived<AsideItem[]>(
    crop
      ? blocks.flatMap((b, i) =>
          b.bbox[2] > 0 && !b.same_language && b.translation?.trim()
            ? [
                {
                  key: blockKey(b, i),
                  rect: blockCssRect(b, crop, scale),
                  text: b.translation,
                  lineHeight: b.line_height / scale,
                  lines: blockLines(b, scale, crop),
                  color: b.colors ? rgb(b.colors.foreground, '#111') : null,
                  background: b.colors ? rgb(b.colors.background, '#fff') : null
                }
              ]
            : []
        )
      : []
  );
  const obstacles = $derived(
    crop ? blocks.filter((b) => b.bbox[2] > 0 && b.bbox[3] > 0).map((b) => blockCssRect(b, crop, scale)) : []
  );
  let pointer = $state<{ x: number; y: number } | null>(null);
  function trackPointer(e: PointerEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const zoom = r.width > 0 && shown.w > 0 ? r.width / shown.w : 1;
    pointer = { x: (e.clientX - r.left) / zoom, y: (e.clientY - r.top) / zoom };
  }

  function loadTarget(settingsTarget: string | undefined) {
    let saved: string | null = null;
    try {
      saved = localStorage.getItem(TARGET_KEY);
    } catch {
      /* storage unavailable */
    }
    target = saved || settingsTarget || 'ja';
  }

  function setTarget(code: string) {
    target = code;
    try {
      localStorage.setItem(TARGET_KEY, code);
    } catch {
      /* storage unavailable */
    }
    if (imageBytes) start();
  }

  /** 訳文言語の確定・進行通知の受信準備の完了（以前の開始は通知・設定値を欠落）。 */
  let ready = $state(false);
  // 画像の指定・変更で翻訳を開始
  $effect(() => {
    const { bytes, name } = image;
    if (!ready) return;
    untrack(() => {
      zoom = 1;
      if (imageUrl) URL.revokeObjectURL(imageUrl);
      imageBytes = bytes;
      imageName = name;
      imageUrl = URL.createObjectURL(new Blob([bytes as BlobPart]));
      if (image.target) target = image.target;
      start();
    });
  });

  async function start() {
    if (!imageBytes) return;
    const id = (run = ++lastRun);
    const input = image;
    const lang = target;
    error = null;
    streamBase = [];
    streamInto = undefined;
    streamed = '';
    const kept = input.cached?.(lang);
    if (kept) {
      busy = false;
      result = kept;
      blocks = kept.blocks ?? [];
      return;
    }
    busy = true;
    phase = 'ocr';
    result = null;
    blocks = [];
    try {
      const r = await (input.translate ?? translateImage)(imageBytes, id, lang);
      if (id !== run) return;
      result = r;
      blocks = r.blocks ?? [];
      input.ondone?.(r, lang);
    } catch (e) {
      if (id === run) error = parseError(e);
    } finally {
      if (id === run) busy = false;
    }
  }

  function measure() {
    if (!imgEl) return;
    natural = { w: imgEl.naturalWidth, h: imgEl.naturalHeight };
  }
  $effect(() => {
    if (shown.w > 0) scale = natural.w / shown.w;
  });
  /** 画像枠の内寸を追跡（ウィンドウ寸法・文字サイズ・見出し行の折返しで変化）。 */
  function trackRoom(node: HTMLElement) {
    // 幅：スクロール領域の内寸（直下表示・拡大時はスクロールバーの溝を除外）、高さ：枠の内寸（拡大時の横スクロールバーの影響を回避）
    const update = () =>
      (room = {
        w: node.clientWidth,
        h: roomEl?.clientHeight ?? node.clientHeight,
        zoom: (node as HTMLElement & { currentCSSZoom?: number }).currentCSSZoom ?? 1
      });
    const ro = new ResizeObserver(update);
    ro.observe(node);
    if (roomEl) ro.observe(roomEl);
    return { destroy: () => ro.disconnect() };
  }

  async function copyAll() {
    const text = blocks.length
      ? joinedText(blocks, showOriginal ? 'source' : 'translation')
      : plainText;
    if (text) await copyText(text, showOriginal && blocks.length ? t('common:source') : t('common:translated_text'));
  }

  onMount(async () => {
    window.addEventListener('keydown', onKey);
    unlisteners.push(() => window.removeEventListener('keydown', onKey));
    loadTarget(undefined);
    await getSettings()
      .then((s) => loadTarget(s?.subtitle?.target_language))
      .catch(() => {});
    try {
      unlisteners.push(
        await onImageAnalysis((e) => {
          if (e.run !== run || !busy) return;
          phase = 'translate';
          result = e;
          blocks = e.blocks ?? [];
          streamBase = blocks;
          streamInto = undefined;
          streamed = '';
        })
      );
      unlisteners.push(
        await onImageProgress((e) => {
          if (e.run !== run || !busy) return;
          blocks = e.blocks;
          streamBase = blocks;
          streamInto = e.streaming;
          streamed = '';
        })
      );
      unlisteners.push(
        await onTranslateChunk((ev) => {
          if (!busy || phase !== 'translate' || streamBase.length === 0) return;
          streamed += ev.delta;
          blocks = applyStreaming(streamBase, streamed, streamInto);
        })
      );
    } catch {
      /* pure frontend dev */
    }
    ready = true;
  });

  onDestroy(() => {
    run = 0;
    unlisteners.forEach((u) => u());
    if (imageUrl) URL.revokeObjectURL(imageUrl);
  });
</script>

<!-- 画像表示中は 1 画面へ収容（画像枠・認識結果の高さを残余の領域で確定、画面の縦スクロールなし） -->
<main class="px-body fit mx-auto flex max-w-6xl flex-col gap-4 px-4 py-6 sm:px-6" data-fit-viewport>
  <header class="flex flex-wrap items-end justify-between gap-3">
    <div class="min-w-0">
      <div class="page-title"><PixelTitle text={t('common:file_translation')} tag="h1" height={40} fit /></div>
    </div>
    <!-- 表示の設定：折返し時も右寄せ（他画面の見出し行と統一） -->
    <div class="grow ml-auto flex min-w-0 flex-wrap items-center justify-end gap-2">
      <label class="flex items-center gap-1.5 text-sm text-ink-muted">
        {t('common:to')}
        <select
          class="rounded-ml-sm border border-border bg-surface px-2 py-1.5 text-sm text-ink"
          value={target}
          onchange={(e) => setTarget((e.currentTarget as HTMLSelectElement).value)}
          aria-label={t('common:to')}
        >
          {#each LANGUAGES as l (l.code)}
            <option value={l.code}>{t(l.label)}</option>
          {/each}
        </select>
      </label>
      <label class="flex items-center gap-1.5 text-sm text-ink-muted">
        {t('lens-display:display_mode')}
        <select
          class="rounded-ml-sm border border-border bg-surface px-2 py-1.5 text-sm text-ink"
          value={display}
          onchange={(e) => setDisplay((e.currentTarget as HTMLSelectElement).value)}
          aria-label={t('lens-display:display_mode')}
        >
          {#each FILE_DISPLAY_MODES as m (m.value)}
            <option value={m.value}>{t(m.label)}</option>
          {/each}
        </select>
      </label>
      <button
        class="inline-flex items-center gap-1.5 rounded-ml-sm border border-accent bg-accent px-3 py-1.5 text-sm font-medium text-white shadow-ml transition hover:opacity-90"
        onclick={onpick}
      >
        <FolderOpen class="h-4 w-4" />{t('file:open_file')}
      </button>
    </div>
  </header>

  <FileBar name={imageName} {dragging} {ratio} {status} {actions} {files} />

  {#if shownError}
    <p class="rounded-ml border border-red-500/50 bg-red-500/10 p-3 text-sm break-words text-red-500" role="alert">
      {shownError.message}
      {#if shownError.fix}
        <button class="ml-1 text-accent underline-offset-2 hover:underline" onclick={() => goto(shownError!.fix!.route)}>
          {shownError.fix.label}
        </button>
      {/if}
    </p>
  {/if}

  <SplitPane
    ratio={fileSplit.ratios[kind]}
    defaultRatio={FILE_SPLIT_DEFAULTS[kind]}
    onchange={(r) => fileSplit.set(kind, r)}
    label={t('file:display_width')}
  >
    {#snippet start()}
    <section
      class="relative overflow-hidden rounded-ml border bg-surface-muted p-2 {dragging ? 'border-accent' : 'border-border'}"
      aria-label={t('common:image')}
    >
      <div class="room" bind:this={roomEl}>
        <!-- 拡大時：枠内でスクロール・ドラッグ移動（Ctrl＋ホイールで拡大縮小） -->
        <div
          class="scroller"
          class:aside={margin > 0}
          class:zoomed={zoom > 1}
          class:panning={panned}
          bind:this={scroller}
          use:trackRoom
          use:wheelZoom
          role="presentation"
          onpointerdown={panStart}
          onpointermove={panMove}
          onpointerup={panEnd}
          onpointercancel={panEnd}
        >
        <div class="zoomer" bind:this={zoomer} style="width: {stageW * zoom}px; height: {stageH * zoom}px">
        <!-- 画像と訳文の重畳：原文準拠の表示（ドット絵外観の走査線・書体・拡大補間の対象外） -->
        <div
          class="stage"
          style="width: {stageW}px; height: {stageH}px; transform: scale({zoom})"
        >
        <div
          class="shot"
          style="width: {shown.w}px; height: {shown.h}px"
          use:scanlineHole
          data-grid-exempt
          data-overflow-exempt
          role="presentation"
          onpointermove={display === 'balloon' || display === 'ruby' ? trackPointer : undefined}
          onpointerleave={() => (pointer = null)}
        >
          <img
            bind:this={imgEl}
            src={imageUrl}
            alt={imageName}
            class="block h-full w-full select-none"
            onload={measure}
            draggable="false"
          />
          {#if crop && !showOriginal && shown.w > 0 && display !== 'overlay' && display !== 'outside'}
            <AsideText
              mode={display}
              items={asideItems}
              {obstacles}
              area={{ width: shown.w, height: shown.h }}
              {pointer}
              margin={margin ? { left: shown.w + MARGIN_GAP, width: margin } : null}
              zoom={room.zoom}
              selectable
              onextent={(b) => (asideBottom = b)}
            />
          {:else if crop && !showOriginal && shown.w > 0}
            {#each blocks as b, i (i)}
              <!-- 未翻訳の段落：翻訳中のみ覆い（終了・失敗後は原文を表示） -->
              {#if b.bbox[2] > 0 && !b.same_language && (b.translation != null || busy)}
                {@const r = blockCssRect(b, crop, scale)}
                {@const paint = blockPaint(b, scale)}
                <div
                  class="block-box absolute"
                  class:pending={b.translation == null}
                  class:erased={!!paint.erase}
                  style="left: {r.left}px; top: {r.top}px; width: {r.width}px; height: {r.height}px;
                         background: {paint.background};
                         color: {paint.color};
                         clip-path: {paint.clip};"
                  title={b.source}
                >
                  {#if paint.erase}
                    <img
                      class="erase"
                      src={paint.erase.src}
                      alt=""
                      draggable="false"
                      style="left: {paint.erase.rect.left}px; top: {paint.erase.rect.top}px;
                             width: {paint.erase.rect.width}px; height: {paint.erase.rect.height}px"
                    />
                  {/if}
                  {#if b.translation != null}
                    <FlowText
                      block={b}
                      text={b.translation}
                      {scale}
                      grow={growRoom(blocks, i, crop.w) / scale}
                      fontCap={fontCaps[blockKey(b, i)]}
                      onlayout={(_, fit) => placed(blockKey(b, i), fit, sizeGroupKey(b))}
                      background={paint.background}
                      outline={paint.outline}
                    />
                  {/if}
                </div>
              {/if}
            {/each}
          {/if}
        </div>
        </div>
        </div>
        </div>
      </div>
      <!-- 表示操作：回転・拡大縮小 -->
      <div class="view-tools" data-part="view-tools">
        {#if pager}{@render pager()}<span class="tool-sep" aria-hidden="true"></span>{/if}
        <button
          class="sbtn icon neutral"
          title={showOriginal ? t('common:show_translation') : t('common:show_source')}
          aria-label={showOriginal ? t('common:show_translation') : t('common:show_source')}
          onclick={() => (showOriginal = !showOriginal)}
          disabled={blocks.length === 0}
          aria-pressed={showOriginal}
        >
          {#if showOriginal}<Eye class="h-3.5 w-3.5" />{:else}<EyeOff class="h-3.5 w-3.5" />{/if}
        </button>
        {#if onrotate}
          <button class="sbtn icon neutral" title={t('image:rotate')} aria-label={t('image:rotate')} onclick={onrotate}>
            <RotateCw class="h-3.5 w-3.5" />
          </button>
        {/if}
        <button
          class="sbtn icon neutral"
          title={t('image:zoom_out')}
          aria-label={t('image:zoom_out')}
          disabled={zoom <= ZOOM_MIN}
          onclick={() => zoomTo(nextZoom(zoom, -1))}
        >
          <ZoomOut class="h-3.5 w-3.5" />
        </button>
        <span class="zoom-at text-xs tabular-nums">{Math.round(zoom * 100)}%</span>
        <button
          class="sbtn icon neutral"
          title={t('image:zoom_in')}
          aria-label={t('image:zoom_in')}
          disabled={zoom >= ZOOM_MAX}
          onclick={() => zoomTo(nextZoom(zoom, 1))}
        >
          <ZoomIn class="h-3.5 w-3.5" />
        </button>
        <button
          class="sbtn icon neutral"
          title={t('image:fit_to_frame')}
          aria-label={t('image:fit_to_frame')}
          disabled={zoom === 1}
          onclick={() => zoomTo(1)}
        >
          <Maximize class="h-3.5 w-3.5" />
        </button>
      </div>
      {#if busy}
        <div
          class="absolute top-3 left-1/2 inline-flex -translate-x-1/2 items-center gap-2 rounded-full bg-black/75 px-4 py-1.5 text-xs text-white"
          aria-live="polite"
        >
          <Loader2 class="h-3.5 w-3.5 animate-spin" />
          {phase === 'ocr' ? t('common:reading_text') : t('common:translating')}
        </div>
      {/if}
    </section>
    {/snippet}

    {#snippet end()}
    <aside class="flex min-h-0 flex-col rounded-ml border border-border bg-surface-elevated shadow-ml">
      <div class="flex items-center gap-2 border-b border-border px-4 py-2.5 text-sm whitespace-nowrap">
        <span class="min-w-0 truncate font-medium">{t('image:recognized_text')}</span>
        <span class="ml-auto text-xs text-ink-faint">{t('image:length_blocks', { length: blocks.length })}</span>
        <button
          class="sbtn icon neutral"
          title={t('image:copy_all_text')}
          aria-label={t('image:copy_all_text')}
          onclick={copyAll}
          disabled={busy || (blocks.length === 0 && !plainText)}
        >
          <Copy class="h-3.5 w-3.5" />
        </button>
        {#if result && !busy}<InfoButton rows={resultInfo(result.result.used_model, result.result.latency_ms)} />{/if}
      </div>
      <ol class="min-h-0 flex-1 divide-y divide-border overflow-y-auto">
        {#each blocks as b, i (i)}
          {@const al = b.same_language ? null : alignmentFor(b.source, b.translation)}
          <li class="px-4 py-2.5 text-sm">
            <p class="text-xs break-words whitespace-pre-wrap text-ink-faint">{#if al}<AlignedText alignment={al} side="source" />{:else}{b.source}{/if}</p>
            {#if b.same_language}
              <p class="mt-1 text-xs text-ink-faint">{t('image:not_translated')}</p>
            {:else if b.translation != null}
              <p class="mt-1 break-words whitespace-pre-wrap select-text">{#if al}<AlignedText alignment={al} side="target" />{:else}{b.translation}{/if}</p>
            {:else}
              <p class="mt-1 text-xs text-ink-faint"><StatusDetail detail={statusMark('queued', t('image:waiting_to_translate'))} /></p>
            {/if}
          </li>
        {:else}
          <li class="px-4 py-6 text-center text-sm text-ink-faint">
            {#if busy}{t('common:reading_text')}{:else if plainText}<span class="break-words whitespace-pre-wrap text-ink"
                >{plainText}</span
              >{:else if result}{t('common:no_text')}{/if}
          </li>
        {/each}
      </ol>
    </aside>
    {/snippet}
  </SplitPane>
</main>

<style>
  /* 1 画面収容：見出し行の残余を作業領域（画像枠・認識結果）へ配分 */
  main.fit {
    overflow-y: hidden;
  }
  .room {
    position: relative;
    width: 100%;
    height: 100%;
    overflow: hidden;
  }
  .scroller {
    display: grid;
    place-items: safe center;
    position: absolute;
    inset: 0;
    overflow: hidden;
  }
  /* 直下表示：余白欄の帯が画像の下端を超過する場合のみ縦スクロール（溝は常時確保、幅の再計算の往復を回避） */
  .scroller.aside {
    overflow: hidden auto;
    scrollbar-gutter: stable;
  }
  /* 拡大時：縦横スクロール・ドラッグ移動 */
  .scroller.zoomed {
    overflow: auto;
    scrollbar-gutter: stable;
    cursor: grab;
  }
  .scroller.panning {
    cursor: grabbing;
    user-select: none;
  }
  .zoomer {
    position: relative;
    flex-shrink: 0;
  }
  .stage {
    position: absolute;
    top: 0;
    left: 0;
    transform-origin: 0 0;
  }
  .view-tools {
    position: absolute;
    right: var(--ml-sp-3);
    bottom: var(--ml-sp-3);
    display: inline-flex;
    align-items: center;
    gap: var(--ml-sp-1);
    padding: var(--ml-sp-1);
    border: 1px solid var(--ml-border);
    border-radius: var(--ml-radius-sm);
    background: color-mix(in srgb, var(--ml-surface-elevated) 92%, transparent);
    box-shadow: var(--ml-shadow);
  }
  header .grow {
    flex: 1 1 0;
  }
  .tool-sep {
    width: 2px;
    align-self: stretch;
    margin-inline: var(--ml-sp-1);
    background: var(--ml-border);
  }
  .zoom-at {
    min-width: 3.2em;
    text-align: center;
    color: var(--ml-ink-muted);
  }
  .shot {
    position: relative;
    flex-shrink: 0;
    font-family: var(--ml-font-plain);
    font-synthesis: weight style;
    -webkit-font-smoothing: auto;
    image-rendering: auto;
  }
  .block-box {
    border-radius: 3px;
    user-select: text;
    cursor: text;
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.04);
  }
  /* 写真・グラデーション上：文字画素のみの補完画像（枠の影なし） */
  .block-box.erased {
    box-shadow: none;
  }
  .block-box .erase {
    position: absolute;
    max-width: none;
    pointer-events: none;
    user-select: none;
  }
  .block-box.pending {
    background-image: linear-gradient(100deg, transparent 30%, color-mix(in srgb, var(--ml-accent) 18%, transparent) 50%, transparent 70%) !important;
    background-size: 250% 100%;
    animation: scan 1.1s linear infinite;
  }
  @keyframes scan {
    from {
      background-position: 120% 0;
    }
    to {
      background-position: -120% 0;
    }
  }
</style>
