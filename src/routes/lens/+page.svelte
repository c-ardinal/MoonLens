<script lang="ts">
  import type { Settings } from '$lib/ipc';
  import { t } from '$lib/i18n';
  import { Pause } from 'lucide-svelte';
  import StatusDetail from '$lib/components/StatusDetail.svelte';
  import { tooltip } from '$lib/tooltip';
  import { markTransparentWindow } from '$lib/transparent-window';
  import { holdReady } from '$lib/window-ready';
  import { onDestroy, onMount, tick, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
  import { emitTo, type UnlistenFn } from '@tauri-apps/api/event';
  import FlowText from '$lib/components/FlowText.svelte';
  import LensActions from '$lib/components/LensActions.svelte';
  import LensText from '$lib/components/LensText.svelte';
  import AttachMenu from '$lib/components/AttachMenu.svelte';
  import AsideText, { type AsideItem } from '$lib/components/AsideText.svelte';
  import OcrBoxes from '$lib/components/OcrBoxes.svelte';
  import { ocrBoxesOn } from '$lib/ocr-boxes';
  import { DEFAULT_DISPLAY, blockLines, type DisplayMode } from '$lib/lens-display';
  import {
    ATTACH_EVENT,
    DETACHED,
    docked,
    targetName,
    type AttachDock,
    type Attachment
  } from '$lib/attach';
  import {
    getSettings,
    fitLens,
    lensControls,
    listLensWindows,
    openLensBeside,
    restoreLens,
    runExplain,
    setLensInteractive,
    setLensOperate,
    setLensPointer,
    setLensLanguage,
    setLensReadMode,
    setLensTextDock,
    setLensView,
    setWindowPin,
    toggleAutoHideTitleBar,
    onSettingsChanged,
    windowAttachment,
    setStream,
    setStreamPaint,
    streamState,
    type CaptureFlowResult,
    type LensBefore,
    type LensBlock,
    type LensDescriptor,
    type LensReadMode
  } from '$lib/ipc';
  import {
    blockPaint,
    groupFontCaps,
    joinedText,
    languageName,
    blockCssRect,
    rgb,
    sameCaps,
    sizeGroupKey,
    type FittedSize
  } from '$lib/lens-overlay';
  import {
    addSample,
    observed,
    remainingSeconds,
    subtitleBand,
    type Sample
  } from '$lib/lens-fit';
  import { liveBoxes, liveText, type LensLiveEvent } from '$lib/live';
  import type { FlowResult } from '$lib/flow-layout';
  import { NO_STREAM, STREAM_EVENT, streamItems, type StreamState } from '$lib/stream';
  import {
    TEXT_COMMAND_EVENT,
    TEXT_READY_EVENT,
    TEXT_VIEW_EVENT,
    loadPlacement,
    savePlacement,
    textWindowLabel,
    type Explanation,
    type TextCommand,
    type TextPlacement,
    type TextView
  } from '$lib/lens-text';
  import { extractText } from '$lib/result';
  import { errorText } from '$lib/errors';
  import { parseView } from '$lib/layout-sets';
  import { fontWeight } from '$lib/window-text';
  import { windowText } from '$lib/window-text.svelte';
  import { displayAccelerator } from '$lib/hotkey';
  import { autoHideSwitch, listenChrome } from '$lib/auto-hide';
  import { unspoken, type Spoken } from '$lib/speech';
  import { Speaker } from '$lib/speech.svelte';

  // 背景の透明化（app.css、読込順に非依存）
  markTransparentWindow();

  // Window translation, continuous. The window sits over the observed
  // range: the header above it can be dragged, the edges and the corner
  // grip resize it, and the body lets the mouse through to the app
  // underneath (the backend switches that by pointer position). Shows the
  // translations in place over the range, or as text in the text view:
  // a panel inside the window, or a window of its own outside of it.

  const params = new URLSearchParams(
    typeof window !== 'undefined' ? window.location.search : ''
  );
  const id = $derived(params.get('id') ?? '');

  let source = $state<string | null>(null);
  let translation = $state('');
  let busy = $state(false);
  let lastError = $state<string | null>(null);
  /** The last reading found no text in the range. */
  let empty = $state(false);
  /** Read the range continuously and re-translate on change (default). */
  let continuous = $state(true);
  /** Continuous reading: new text is with the model. */
  let translating = $state(false);
  /** Continuous reading: text recognition is running. */
  let reading = $state(false);
  /** Reading or translating: the sweep runs over the range. */
  const working = $derived(busy || reading || translating);
  /** Blocks of the last reading, painted in place over the range. */
  let blocks = $state<LensBlock[]>([]);
  /** Blocks whose source changed or moved away; hidden until re-read. */
  let hidden = $state<Set<number>>(new Set());
  /** Show the original (translations off) / the text view. */
  let showOriginal = $state(false);
  let showText = $state(false);
  /** Show-original hotkey held: every window hides its translations. */
  let peek = $state(false);
  /** Pause hotkey: no window reads or translates, translations hidden
   * (the screen changes unseen, so they would go stale). */
  let paused = $state(false);
  let pauseKey = $state('');
  let explanation = $state<Explanation | null>(null);
  let targetLanguage = $state('ja');
  let readMode = $state<LensReadMode>('subtitle');
  /** 訳文の表示形式（`lens-display.ts`）。重畳以外は原文を非遮蔽。 */
  let display = $state<DisplayMode>(DEFAULT_DISPLAY);
  let dpr = $state(typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1);
  let vw = $state(typeof window !== 'undefined' ? window.innerWidth : 0);
  const boxes = $derived(liveBoxes(blocks, hidden, dpr, vw * dpr, busy || translating));
  /** 開発者設定：文字認識の検出枠の重畳（`OcrBoxes.svelte`）。 */
  let ocrBoxes = $state(false);
  const hasText = $derived(!!(source?.trim() || translation.trim()));
  /** Read new translations aloud (voices of the OS; `speech/mod.rs`). */
  let speakOn = $state(false);
  const speaker = new Speaker();
  /** Translations already read aloud. */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  const spoken: Spoken = new Map();
  /** 表示中の訳文の言語（翻訳先の変更は以後の結果から反映）。 */
  let shownLanguage: string | null = null;
  function readAloud(shown: LensBlock[], language?: string | null) {
    if (language) shownLanguage = language;
    if (!speakOn || paused) return;
    const lang = shownLanguage ?? targetLanguage;
    for (const text of unspoken(spoken, shown, Date.now())) speaker.say(text, lang);
  }
  function toggleSpeak() {
    speakOn = !speakOn;
    spoken.clear();
    if (speakOn) readAloud(blocks.filter((_, i) => !hidden.has(i)));
    else speaker.stop();
  }
  let headerEl = $state<HTMLElement>();
  const unlisteners: (UnlistenFn | undefined)[] = [];
  let reportedHeaderHeight = 0;

  const win = getCurrentWebviewWindow();

  async function reportInsets() {
    await tick();
    if (!headerEl) return;
    const top = Math.ceil(headerEl.getBoundingClientRect().height);
    if (top === reportedHeaderHeight) return;
    reportedHeaderHeight = top;
    try {
      await invoke('set_lens_insets', { id, top, bottom: 0, left: 0, right: 0 });
    } catch {
      /* Tauri may not be ready in dev */
    }
  }

  /** Bumped when the lens moves or resizes: results of captures started
   * before that belong to another spot and must not be painted. */
  let geometry = 0;
  /** `geometry` when the latest capture started. */
  let captureGeometry = 0;

  function apply(r: CaptureFlowResult, at = captureGeometry) {
    source = r.source_text;
    // No text found: show the empty state, not "(photo detected)".
    translation = 'Intent' in (r.result.output as object) ? '' : extractText(r.result);
    empty = !source?.trim() && !translation.trim();
    blocks = at === geometry ? (r.blocks ?? []) : [];
    hidden = new Set();
    // QR code etc.: no boxes to place, so it is shown as text.
    if (!blocks.length && translation.trim()) showText = true;
    readAloud(blocks, r.target_language);
  }

  /** Continuous reading (`moonlens://lens-live`). */
  function applyLive(ev: LensLiveEvent) {
    if (ev.kind === 'blocks') {
      if (fit.kind === 'observing') fit.samples = addSample(fit.samples, ev.blocks);
      const t = liveText(ev.blocks);
      blocks = ev.blocks;
      hidden = new Set();
      source = t.source;
      translation = t.translation;
      translating = ev.translating;
      empty = false;
      lastError = null;
      readAloud(ev.blocks, ev.language);
    } else if (ev.kind === 'reading') {
      reading = ev.on;
    } else if (ev.kind === 'stale') {
      hidden = new Set([...hidden, ...ev.indices]);
    } else if (ev.kind === 'clear') {
      // The translations are gone from the screen: read again if they
      // come back later.
      readAloud([]);
      blocks = [];
      hidden = new Set();
      source = null;
      translation = '';
      translating = false;
      empty = true;
      lastError = null;
    } else if (ev.kind === 'decoded') {
      // QR code: no boxes to place, so it is shown as text.
      blocks = [];
      hidden = new Set();
      source = null;
      translation = ev.text;
      translating = false;
      empty = false;
      lastError = null;
      showText = true;
    } else {
      translating = false;
      lastError = errorText(ev.message);
    }
  }

  /** Counts pauses: a one-off capture started before one is discarded. */
  let pauseEpoch = 0;
  /** Resumed while a one-off capture was running: read again after it. */
  let rereadQueued = false;

  function setPaused(on: boolean) {
    if (on && !paused) pauseEpoch += 1;
    paused = on;
    if (on) speaker.stop();
    // Resumed: the reader reads at once; what was shown before the pause
    // stays hidden until then.
    if (on) return;
    hidden = new Set(blocks.map((_, i) => i));
    // Without continuous reading nothing reads on its own.
    if (continuous) return;
    if (busy) rereadQueued = true;
    else refresh();
  }

  async function refresh() {
    if (busy || paused) return;
    // Continuous: ask the reader to read now (also when nothing changed).
    if (continuous) {
      try {
        if (await invoke<boolean>('refresh_lens', { id })) return;
      } catch {
        /* fall back to a one-off capture */
      }
    }
    busy = true;
    lastError = null;
    const at = (captureGeometry = geometry);
    const epoch = pauseEpoch;
    try {
      const r = (await invoke('capture_lens_now', { id })) as CaptureFlowResult;
      // Paused meanwhile: the screen changed unseen, the result is stale.
      if (epoch === pauseEpoch) apply(r, at);
    } catch (e) {
      if (epoch === pauseEpoch) lastError = errorText(e);
    } finally {
      busy = false;
    }
    if (rereadQueued) {
      rereadQueued = false;
      refresh();
    }
  }

  async function close() {
    await invoke('close_lens_window', { id });
  }

  function copy() {
    const text = showOriginal ? (source ?? '') : translation;
    if (text) navigator.clipboard.writeText(text).catch(() => {});
  }

  async function changeLanguage(code: string) {
    if (code === targetLanguage) return;
    targetLanguage = code;
    speaker.stop();
    await setLensLanguage(id, code).catch(() => {});
    // One-off mode: nothing re-reads on its own.
    if (!continuous) refresh();
  }

  function changeReadMode(mode: LensReadMode) {
    readMode = mode;
    setLensReadMode(id, mode).catch(() => {});
  }

  /** 外部表示：テキスト表示をウィンドウ外へ（ウィンドウ内の欄は範囲を遮蔽）。 */
  const OUTSIDE_FALLBACK = 'right';
  function showOutside() {
    if (placement === 'inside') setPlacement(OUTSIDE_FALLBACK);
    showText = true;
  }
  function changeDisplay(mode: DisplayMode) {
    display = mode;
    retreated = false;
    if (mode === 'outside') showOutside();
  }

  /** 直下表示で配置不可の段落・吹出しの高さ超過あり：外部表示へ退避（表示形式の変更まで維持）。 */
  let retreated = false;
  function unplaced(n: number) {
    if (n === 0 || retreated || display === 'overlay' || display === 'outside') return;
    retreated = true;
    if (!showText || placement === 'inside') showOutside();
  }

  async function explain() {
    const src = source?.trim() || joinedText(blocks, 'source');
    if (!src) return;
    showText = true;
    // One request at a time: the model serves them in turn anyway.
    if (explanation?.status === 'pending') return;
    explanation = { status: 'pending' };
    try {
      const r = await runExplain(
        // copy-lint-ignore i18n-ignore（LLM プロンプト。言語名は日本語固定）
        `次のテキストの内容を${languageName(targetLanguage) || '日本語'}で簡潔に説明してください:\n\n${src}`
      );
      explanation = { status: 'done', text: extractText(r) };
    } catch (e) {
      explanation = { status: 'failed', message: errorText(e) };
    }
  }

  /** The view state this window was opened with is applied (a window
   * restored from a layout set starts in the saved one). Until then
   * nothing is started or reported. */
  let viewReady = $state(false);
  // ウィンドウの表示：表示形式の適用後（`window-ready.ts`）
  const shown = holdReady();
  $effect(() => {
    if (viewReady) shown();
  });
  $effect(() => {
    if (!viewReady) return;
    invoke('set_lens_continuous', { id, on: continuous }).catch(() => {});
    if (!continuous) {
      translating = false;
      reading = false;
      // No readings to observe any more.
      untrack(() => {
        if (fit.kind !== 'observing') return;
        stopObserving();
        fit = { kind: 'idle' };
        noteFit(t('lens:continuous_off_observation_stopped'));
      });
    }
  });

  /** Where the text view goes: inside the window, or outside of it (a
   * window of its own that follows this one; see `lens_text.rs`). */
  let placement = $state<TextPlacement>(loadPlacement());
  const textInside = $derived(showText && placement === 'inside');
  const textOutside = $derived(showText && placement !== 'inside');
  const textView = $derived<TextView>({
    blocks,
    translation,
    source,
    explanation,
    placement,
    mode: paused ? 'paused' : peek ? 'original' : 'normal'
  });
  /** Bumped when the outside text window reports it is listening. */
  let textReady = $state(0);
  function setPlacement(p: TextPlacement) {
    placement = p;
    savePlacement(p);
  }
  $effect(() => {
    if (!viewReady) return;
    setLensTextDock(id, showText && placement !== 'inside' ? placement : null).catch(() => {});
  });
  // What a layout set saves of this window.
  $effect(() => {
    if (!viewReady) return;
    setLensView(id, { continuous, text: showText, placement, speak: speakOn, display }).catch(() => {});
  });
  $effect(() => {
    void textReady;
    if (!textOutside) return;
    emitTo(textWindowLabel(id), TEXT_VIEW_EVENT, $state.snapshot(textView)).catch(() => {});
  });

  /** 直下・吹出し：訳文の段落（翻訳済のみ）と、非遮蔽の対象（認識済の全原文）。 */
  const asideItems = $derived<AsideItem[]>(
    boxes
      .filter((b) => !b.pending && b.block.translation?.trim())
      .map((b) => ({
        key: b.rect.key,
        rect: b.rect,
        text: b.block.translation ?? '',
        lineHeight: b.block.line_height / dpr,
        lines: blockLines(b.block, dpr),
        color: b.block.colors ? rgb(b.block.colors.foreground, '#111') : null,
        background: b.block.colors ? rgb(b.block.colors.background, '#fff') : null
      }))
  );
  const origin = { x: 0, y: 0, w: 0, h: 0 };
  const obstacles = $derived(
    blocks.filter((b, i) => !hidden.has(i) && b.bbox[2] > 0 && b.bbox[3] > 0).map((b) => blockCssRect(b, origin, dpr))
  );
  let bodyW = $state(0);
  let bodyH = $state(0);
  /** 吹出し：本体上のポインター位置（本体基準の CSS px、範囲外：null）。 */
  let pointer = $state<{ x: number; y: number } | null>(null);
  $effect(() => {
    if (!viewReady) return;
    const on = display === 'balloon' || display === 'ruby';
    setLensPointer(id, on).catch(() => {});
    if (!on) pointer = null;
  });
  function pointerAt(p: [number, number] | null) {
    if (!p || !bodyEl) return (pointer = null);
    const r = bodyEl.getBoundingClientRect();
    const x = p[0] - r.left;
    const y = p[1] - r.top;
    pointer = x >= 0 && y >= 0 && x < r.width && y < r.height ? { x, y } : null;
  }

  /** The overflow menu of the header is open (it hangs into the body). */
  let menuOpen = $state(false);

  /** The window of another app this one is attached to: it stays on
   * that window as the app moves and resizes it (see `attach.rs`). */
  let attachment = $state<Attachment>(DETACHED);
  let attachOpen = $state(false);
  /** Bumped on a new attachment: the frame flashes once. */
  let snapped = $state(0);
  const ATTACH_DOCKS: { value: AttachDock; label: string; title: string }[] = [
    { value: 'cover', label: 'lens:cover', title: 'lens:cover_the_whole_target' },
    { value: 'free', label: 'lens:relative', title: 'lens:keep_the_current_position_and_size_relative' }
  ];
  function applyAttachment(next: Attachment) {
    if (next.target && next.target.id !== attachment.target?.id) snapped++;
    attachment = next;
  }
  /** 吸着メニュー・見出しの対象（ピン留めは対象外）。 */
  const attached = $derived(docked(attachment));
  /** ピン留め中：移動・サイズ変更・最大化は不可。 */
  const pinned = $derived(attachment.pinned);
  function togglePin() {
    attachOpen = false;
    setWindowPin(id, !pinned).catch(() => {});
  }

  /** Composite window for stream capture of the window this one is
   * attached to (see `stream.rs`). While it runs, what is painted here
   * is sent along, laid out as it is shown. */
  let stream = $state<StreamState>(NO_STREAM);
  let bodyEl = $state<HTMLElement | null>(null);
  /** Lines of each painted box as FlowText placed them, by box key. */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  const layouts = new Map<string, FlowResult>();
  let layoutsVersion = $state(0);
  /** Font size each box's translation fits at, with its label group. */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  const fits = new Map<string, FittedSize>();
  /** Size shared by the labels of one group, by box key. */
  let fontCaps = $state.raw<Record<string, number>>({});
  function placed(key: string, layout: FlowResult, fit: number, group: string | null) {
    layouts.set(key, layout);
    fits.set(key, { group, fit });
    // Called from the box's own layout effect, which must not come to
    // depend on the counter.
    untrack(() => layoutsVersion++);
    // A box's own cap changes while its layout effect runs: written
    // after it, so the box lays out again (and reports the same fit).
    // Also when the box left its group, so its old cap is dropped.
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
    void layoutsVersion;
    // Dropped on every update, streaming or not: the keys carry the
    // source text, so a long reading would keep every past layout.
    const keys = new Set(boxes.map((b) => b.rect.key));
    for (const key of layouts.keys()) if (!keys.has(key)) layouts.delete(key);
    for (const key of fits.keys()) if (!keys.has(key)) fits.delete(key);
    // The members left behind share the cap of those still shown.
    queueFontCaps();
    if (!stream.active || !bodyEl) return;
    // 重畳以外：範囲上の訳文は原文の位置と無関係のため対象外
    const shown = showOriginal || peek || paused || display !== 'overlay' ? [] : boxes;
    const items = streamItems(shown, layouts, dpr, bodyEl.offsetTop, windowText);
    // After the boxes of this update were laid out (their layouts
    // arrive in the same flush).
    const timer = setTimeout(() => setStreamPaint(id, items).catch(() => {}), 0);
    return () => clearTimeout(timer);
  });
  async function toggleStream(on: boolean) {
    stream = await setStream(id, on);
  }

  /** Operate mode: the body takes the mouse, so the translation can be
   * selected and copied. Off (default): clicks go to the app underneath.
   * The text panel and the open menus have controls of their own, so the
   * body takes the mouse for them too. */
  let operate = $state(false);
  let operateKey = $state('');
  /** タイトルバー自動非表示（全ウィンドウ共通の設定）の切替ボタン。 */
  let autoHide = $state(autoHideSwitch(null));
  function toggleAutoHide() {
    toggleAutoHideTitleBar()
      .then((on) => (autoHide = { ...autoHide, on }))
      .catch((e) => (lastError = errorText(e)));
  }
  $effect(() => {
    setLensInteractive(id, operate || textInside || menuOpen || attachOpen, menuOpen || attachOpen).catch(() => {});
  });
  /** タイトルバー・枠の表示（自動非表示モード時は Rust 側の判定に追従）。 */
  let chromeShown = $state(true);
  function setOperate(on: boolean) {
    operate = on;
    setLensOperate(id, on).catch(() => {});
    if (!on) window.getSelection()?.removeAllRanges();
  }

  /**
   * Fitting to the subtitle band: observe the readings for a while, then
   * shrink the window to where text appeared (`lens-fit.ts`). The window
   * stays as fitted; the same button puts it back.
   */
  type Fit =
    | { kind: 'idle' }
    | { kind: 'observing'; started: number; elapsed: number; samples: Sample[] }
    | { kind: 'fitted'; before: LensBefore };
  let fit = $state<Fit>({ kind: 'idle' });
  /** Outcome of the last observation, shown for a moment. */
  let fitNote = $state<string | null>(null);
  let fitNoteTimer: ReturnType<typeof setTimeout> | undefined;
  let fitTimer: ReturnType<typeof setInterval> | undefined;
  /** Until this time, moves and resizes are the window being fitted
   * or put back, not the user's. */
  let fitMoveUntil = 0;
  const FIT_MOVE_MS = 1500;

  function noteFit(text: string) {
    fitNote = text;
    clearTimeout(fitNoteTimer);
    fitNoteTimer = setTimeout(() => (fitNote = null), 5000);
  }

  function stopObserving() {
    clearInterval(fitTimer);
    fitTimer = undefined;
  }

  function startFit() {
    // The band comes from the readings of continuous translation.
    continuous = true;
    fitNote = null;
    // Blocks hidden by a move or a change belong to another picture.
    const current = blocks.filter((_, i) => !hidden.has(i));
    fit = { kind: 'observing', started: Date.now(), elapsed: 0, samples: addSample([], current) };
    fitTimer = setInterval(() => {
      if (fit.kind !== 'observing') return stopObserving();
      fit.elapsed = Date.now() - fit.started;
      if (observed(fit.elapsed, fit.samples.length)) finishFit(fit.samples);
    }, 500);
  }

  async function finishFit(samples: Sample[]) {
    stopObserving();
    fit = { kind: 'idle' };
    const area = {
      w: Math.round(window.innerWidth * dpr),
      h: Math.round((window.innerHeight - reportedHeaderHeight) * dpr)
    };
    const band = subtitleBand($state.snapshot(samples) as Sample[], area);
    if (band.kind === 'none') return noteFit(t('lens:no_text_found_fitting_cancelled'));
    if (band.kind === 'fits') return noteFit(t('lens:no_fitting_needed_the_current_range_already'));
    try {
      fitMoveUntil = Date.now() + FIT_MOVE_MS;
      const before = await fitLens(id, band.rect);
      fit = { kind: 'fitted', before };
      noteFit(t('lens:fitted_to_the_subtitle_area'));
    } catch (e) {
      fitMoveUntil = 0;
      lastError = errorText(e);
    }
  }

  function toggleFit() {
    if (fit.kind === 'observing') {
      stopObserving();
      fit = { kind: 'idle' };
      noteFit(t('lens:observation_stopped'));
    } else if (fit.kind === 'fitted') {
      const { before } = fit;
      fit = { kind: 'idle' };
      fitMoveUntil = Date.now() + FIT_MOVE_MS;
      restoreLens(id, before).catch((e) => (lastError = errorText(e)));
    } else {
      startFit();
    }
  }

  /** The user moved or resized the window: boxes observed so far belong
   * to another range, and a fitted window is the user's own again. */
  function fitInterrupted() {
    if (Date.now() < fitMoveUntil) return;
    if (fit.kind === 'observing') {
      stopObserving();
      noteFit(t('lens:window_moved_or_resized_observation_stopped'));
    }
    fit = { kind: 'idle' };
  }

  /** Maximized: the window translates the whole screen. */
  let maximized = $state(false);
  function toggleMaximize() {
    win.toggleMaximize().catch(() => {});
  }

  function startResize(e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    win.startResizeDragging('SouthEast').catch(() => {});
  }

  /** Last window position / size, to ignore move events that move nothing. */
  let lastPos = '';
  let lastSize = '';
  function moved(key: string, prev: string, along = false): boolean {
    if (key === prev) return false;
    geometry++;
    fitInterrupted();
    // Pinned on another application's window: the window moves only along
    // with it, the content moves too and the boxes still line up. The reader
    // compares the picture after the move. (An attached window can also be
    // dragged on its own: its boxes are hidden as for any other move.)
    if (along) return true;
    // Boxes no longer line up: hide them until the range is read again.
    hidden = new Set(blocks.map((_, i) => i));
    // Have the reader look now: it waits for the lens to hold still, and
    // shows the boxes again even if the move turns out to be none.
    if (continuous) invoke('refresh_lens', { id }).catch(() => {});
    return true;
  }

  onMount(async () => {
    // 予備ウィンドウ（事前準備、Rust 側 `lens::spare`）：利用開始まで待機
    if (params.has('spare')) {
      await invoke('lens_spare_wait').catch(() => {});
      // 待機中の配置・大きさの変更（割当て先の範囲・モニターの倍率）を反映
      vw = window.innerWidth;
      dpr = window.devicePixelRatio || 1;
      // 待機中に他のウィンドウで変更された訳文の配置（共有の既定値）を再読込
      placement = loadPlacement();
    }
    reportInsets();
    const onResize = () => (vw = window.innerWidth);
    window.addEventListener('resize', onResize);
    unlisteners.push(() => window.removeEventListener('resize', onResize));
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      if (attachOpen) attachOpen = false;
      else if (menuOpen) menuOpen = false;
      else close();
    };
    window.addEventListener('keydown', onKey);
    unlisteners.push(() => window.removeEventListener('keydown', onKey));
    // The attach menu closes on a press anywhere else, like the overflow
    // menu, and when the window loses the keyboard. Not on Linux: there
    // the window is hidden for every capture, which also takes the
    // keyboard away, about once a second.
    const hiddenForCapture = /Linux/.test(navigator.userAgent);
    const onPress = (e: PointerEvent) => {
      const el = e.target as Element | null;
      if (attachOpen && !el?.closest?.('.am, [data-action="attach"]')) attachOpen = false;
    };
    const onBlur = () => {
      if (!hiddenForCapture) attachOpen = false;
    };
    window.addEventListener('pointerdown', onPress);
    window.addEventListener('blur', onBlur);
    unlisteners.push(() => {
      window.removeEventListener('pointerdown', onPress);
      window.removeEventListener('blur', onBlur);
    });
    // Language: the one this lens was opened with, else the configured one.
    Promise.all([listLensWindows(), getSettings()])
      .then(([lenses, s]: [LensDescriptor[], Settings]) => {
        const me = lenses.find((l) => l.id === id);
        targetLanguage = me?.target_language ?? s?.subtitle?.target_language ?? 'ja';
        readMode = me?.read_mode ?? 'subtitle';
        const view = parseView(me?.view, { continuous, text: showText, placement, speak: speakOn, display });
        display = view.display;
        speakOn = view.speak;
        continuous = view.continuous;
        showText = view.text;
        placement = view.placement;
        const k = s?.hotkeys?.toggle_window_operate;
        operateKey = k ? displayAccelerator(k) : '';
        const p = s?.hotkeys?.toggle_window_pause;
        pauseKey = p ? displayAccelerator(p) : '';
        autoHide = autoHideSwitch(s);
        ocrBoxes = ocrBoxesOn(s);
      })
      .catch(() => {})
      // Also when the view could not be read: the window then runs in
      // its default view instead of never starting.
      .finally(() => (viewReady = true));
    try {
      // Only this window's events: with several windows open, the global
      // `listen` would also paint the other windows' results here.
      // One-off captures (continuous reading off) also arrive here.
      unlisteners.push(
        await win.listen<CaptureFlowResult>('moonlens://lens-result', (e) => apply(e.payload))
      );
      // Pause and show-original hotkeys (all windows at once). A window
      // opened during a pause or a hold starts in that state.
      // An event that arrives before the state asked for here is newer.
      const seen = { pause: false, peek: false };
      unlisteners.push(
        await win.listen<boolean>('moonlens://lens-pause', (e) => {
          seen.pause = true;
          setPaused(e.payload);
        })
      );
      unlisteners.push(
        await win.listen<boolean>('moonlens://lens-peek', (e) => {
          seen.peek = true;
          peek = e.payload;
        })
      );
      lensControls()
        .then((c) => {
          if (c?.paused && !seen.pause) setPaused(true);
          if (c?.original && !seen.peek) peek = true;
        })
        .catch(() => {});
      unlisteners.push(
        await win.listen<Attachment>(ATTACH_EVENT, (e) => applyAttachment(e.payload))
      );
      windowAttachment(id).then(applyAttachment).catch(() => {});
      unlisteners.push(await speaker.listen());
      unlisteners.push(await win.listen<StreamState>(STREAM_EVENT, (e) => (stream = e.payload)));
      streamState(id)
        .then((s) => (stream = s))
        .catch(() => {});
      // Operate-mode hotkey (all windows at once).
      unlisteners.push(await win.listen<boolean>('moonlens://lens-operate', (e) => setOperate(e.payload)));
      unlisteners.push(await listenChrome(win, (shown) => (chromeShown = shown)));
      unlisteners.push(
        await onSettingsChanged((s) => {
          autoHide = autoHideSwitch(s);
          const on = ocrBoxesOn(s);
          // 表示中の段落は OCR 行の情報が無いため再読取を要求（連続読取時のみ。変化無しでも再読取）
          if (on && !ocrBoxes && continuous && blocks.length) invoke('refresh_lens', { id }).catch(() => {});
          ocrBoxes = on;
        })
      );
      unlisteners.push(
        await win.listen<[number, number] | null>('moonlens://lens-pointer', (e) => pointerAt(e.payload))
      );
      // Outside text window: it asks for the content once it listens,
      // and passes on what the user does there.
      unlisteners.push(await win.listen(TEXT_READY_EVENT, () => textReady++));
      unlisteners.push(
        await win.listen<TextCommand>(TEXT_COMMAND_EVENT, ({ payload: c }) => {
          if (c.kind === 'placement') setPlacement(c.value);
          else if (c.kind === 'explain') explain();
          else showText = false;
        })
      );
      unlisteners.push(
        await win.listen<LensLiveEvent>('moonlens://lens-live', (e) => {
          if (continuous) applyLive(e.payload);
        })
      );
    } catch {
      /* not running inside Tauri */
    }
    const ro = new ResizeObserver(() => reportInsets());
    if (headerEl) ro.observe(headerEl);
    unlisteners.push(() => ro.disconnect());
    try {
      unlisteners.push(
        await win.onMoved(({ payload: p }) => {
          const key = `${p.x},${p.y}`;
          if (moved(key, lastPos, attachment.pinned && !!attachment.target)) lastPos = key;
        })
      );
      unlisteners.push(
        await win.onResized(({ payload: p }) => {
          const key = `${p.width}x${p.height}`;
          if (moved(key, lastSize)) lastSize = key;
          dpr = window.devicePixelRatio || 1;
          win
            .isMaximized()
            .then((m) => (maximized = m))
            .catch(() => {});
        })
      );
      const pos = await win.outerPosition();
      const size = await win.innerSize();
      lastPos = `${pos.x},${pos.y}`;
      lastSize = `${size.width}x${size.height}`;
    } catch {
      /* not running inside Tauri */
    }
  });

  onDestroy(() => {
    unlisteners.forEach((u) => u?.());
    stopObserving();
    clearTimeout(fitNoteTimer);
    invoke('set_lens_continuous', { id, on: false }).catch(() => {});
  });

  const activity = $derived(
    busy || reading
      ? t('common:reading_text')
      : translating
        ? t('common:translating')
        : empty
          ? t('lens:no_text_in_this_area')
          : !hasText
            ? continuous
              ? t('lens:translates_when_the_screen_changes')
              : t('lens:recapture_to_translate')
            : null
  );
  /** Fitting is the user's own request just now: shown before the rest. */
  const fitStatus = $derived(
    fit.kind === 'observing'
      ? t('lens:observing_the_subtitle_area_n_s_left', { n: remainingSeconds(fit.elapsed, fit.samples.length) })
      : fitNote
  );
  const pauseStatus = $derived(
    paused ? (pauseKey ? t('lens:paused_press_key_to_resume', { key: pauseKey }) : t('common:paused')) : null
  );
  const status = $derived(pauseStatus ?? fitStatus ?? speaker.note ?? lastError ?? activity);
  const statusError = $derived(!pauseStatus && !fitStatus && !!(speaker.note ?? lastError));
  /** タイトルバーの非表示中も表示：一時停止・エラーのみ（進捗は走査演出で判別可能）。 */
  const statusKept = $derived(!!pauseStatus || statusError);
</script>

<main class="lens" class:chrome-off={!chromeShown}>
  <LensActions
    concealed={!chromeShown}
    bind:el={headerEl}
    bind:menuOpen
    {continuous}
    {showOriginal}
    {showText}
    {targetLanguage}
    {readMode}
    onreadmode={changeReadMode}
    {display}
    ondisplay={changeDisplay}
    speak={speakOn}
    onspeak={toggleSpeak}
    {hasText}
    busy={working}
    oncontinuous={() => (continuous = !continuous)}
    {operate}
    {operateKey}
    onoperate={() => setOperate(!operate)}
    autoHide={autoHide.on}
    autoHideKey={autoHide.key}
    onautohide={toggleAutoHide}
    attachedTo={attached.target ? targetName(attached.target) : ''}
    {attachOpen}
    onattach={() => (attachOpen = !attachOpen)}
    {pinned}
    onpin={togglePin}
    onrefresh={refresh}
    onoriginal={() => (showOriginal = !showOriginal)}
    onlanguage={changeLanguage}
    oncopy={copy}
    ontext={() => (showText = !showText)}
    onexplain={explain}
    fit={fit.kind}
    onfit={toggleFit}
    {maximized}
    onmaximize={toggleMaximize}
    onadd={() => openLensBeside(id).catch(() => {})}
    onclose={close}
    >
    {#snippet lead()}
      <span class="title pointer-events-none" data-tauri-drag-region={pinned ? undefined : ''}
        >{attached.target ? t('common:attached_name', { name: targetName(attached.target) }) : t('common:window_translation')}</span
      >
    {/snippet}
    {#if attachOpen}
      <AttachMenu
        label={id}
        attachment={attached}
        docks={ATTACH_DOCKS}
        {stream}
        onstream={toggleStream}
        onclose={() => (attachOpen = false)}
      />
    {/if}
  </LensActions>

  <!-- The observed range. Transparent; the mouse passes through it. -->
  <section
    bind:this={bodyEl}
    bind:clientWidth={bodyW}
    bind:clientHeight={bodyH}
    class="body"
    class:operate
    class:working={working && !paused}
    class:peek
    aria-label={t('common:translated_text')}
    aria-busy={working && !paused}
  >
    {#if !showOriginal && !peek && !paused && display !== 'overlay' && display !== 'outside'}
      <AsideText
        mode={display}
        items={asideItems}
        {obstacles}
        area={{ width: bodyW, height: bodyH }}
        {pointer}
        fontFamily={windowText.family}
        weight={windowText.weight === 'source' ? null : fontWeight(windowText.weight, false)}
        opacity={windowText.opacity}
        selectable={operate}
        onunplaced={unplaced}
      />
    {:else if !showOriginal && !peek && !paused && display === 'overlay'}
      {#each boxes as b (b.rect.key)}
        {@const paint = blockPaint(b.block, dpr)}
        <div
          class="box"
          class:pending={b.pending}
          style="left: {b.rect.left}px; top: {b.rect.top}px; width: {b.rect.width}px; height: {b.rect.height}px;
                 background: {paint.background};
                 color: {paint.color};
                 clip-path: {paint.clip};
                 opacity: {windowText.opacity};"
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
          {#if !b.pending}
            <FlowText
              block={b.block}
              text={b.block.translation ?? ''}
              scale={dpr}
              grow={b.grow}
              fontCap={fontCaps[b.rect.key]}
              onlayout={(l, fit) => placed(b.rect.key, l, fit, sizeGroupKey(b.block))}
              background={paint.background}
              outline={paint.outline}
              fontFamily={windowText.family}
              weight={windowText.weight === 'source' ? null : fontWeight(windowText.weight, b.block.bold)}
            />
          {/if}
        </div>
      {/each}
    {/if}

    {#if ocrBoxes}
      <OcrBoxes {blocks} {hidden} {dpr} />
    {/if}

    {#if textInside}
      <aside class="panel" aria-label={t('common:text')}>
        <LensText
          view={textView}
          onplacement={setPlacement}
          onexplain={explain}
          onclose={() => (showText = false)} />
      </aside>
    {/if}

    {#if status && (chromeShown || statusKept)}
      {#if pauseStatus}
        <!-- 一時停止：図標の点滅＋再開のキー（説明はホバー表示・読上げ） -->
        <div class="status paused">
          <StatusDetail detail={{ icon: Pause, motion: 'blink', title: pauseStatus }} />{#if pauseKey}<kbd>{pauseKey}</kbd>{/if}
        </div>
      {:else}
        <div class="status" class:error={statusError}>{status}</div>
      {/if}
    {/if}
    {#key snapped}
      {#if snapped}<div class="snap" aria-hidden="true"></div>{/if}
    {/key}
    <!-- Resize grip (also clickable while the body lets the mouse through). -->
    {#if !maximized && !pinned}
      <div class="grip" role="presentation" use:tooltip={t('common:resize')} onpointerdown={startResize}></div>
    {/if}
  </section>
</main>

<style>
  :global(html),
  :global(body) {
    margin: 0;
  }
  .lens {
    display: flex;
    flex-direction: column;
    height: 100vh;
    overflow: hidden;
    color: #f4f4f5;
  }
  /* タイトルバー：共通部品 WindowTitleBar（高さ 32px 固定、lens::HEADER_CSS）。 */
  .title {
    display: block;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 11px;
    opacity: 0.75;
    white-space: nowrap;
  }
  /* 吸着の成立時：枠を 1 回点滅（段階的、不透明度のみの演出） */
  .snap {
    position: absolute;
    inset: 0;
    pointer-events: none;
    box-shadow: inset 0 0 0 4px var(--ml-accent, rgb(139, 92, 246));
    opacity: 0;
    animation: snap 360ms steps(3, jump-none);
  }
  @keyframes snap {
    from {
      opacity: 1;
    }
    to {
      opacity: 0;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .snap {
      animation: none;
    }
  }
  .body {
    position: relative;
    flex: 1;
    overflow: hidden;
    /* Marks the range without covering it. */
    box-shadow: inset 0 0 0 2px color-mix(in srgb, var(--ml-accent) 60%, transparent);
  }
  /* 操作モード：枠を破線へ変更し（配色に依存しない識別）、訳文を選択可能化 */
  .body.operate {
    box-shadow: none;
    outline: 2px dashed color-mix(in srgb, var(--ml-accent) 70%, white);
    outline-offset: -2px;
  }
  /* 自動非表示：枠線・つまみを非表示（処理中の走査演出・状態表示は維持） */
  .lens.chrome-off .body {
    box-shadow: none;
  }
  .lens.chrome-off .grip {
    visibility: hidden;
  }
  .box {
    position: absolute;
    border-radius: 3px;
  }
  /* 写真・グラデーション上：文字画素のみの補完画像 */
  .box .erase {
    position: absolute;
    max-width: none;
    pointer-events: none;
    user-select: none;
  }
  .body.operate .box {
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
  }
  /* 処理中（文字認識・翻訳）：斜光が左から右へ反復走査。transform のみの演出（再描画なし） */
  .body.working::before {
    content: '';
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    width: 45%;
    pointer-events: none;
    background: linear-gradient(
      90deg,
      transparent,
      color-mix(in srgb, var(--ml-accent) 26%, transparent) 40%,
      rgba(255, 255, 255, 0.34) 50%,
      color-mix(in srgb, var(--ml-accent) 26%, transparent) 60%,
      transparent
    );
    transform: translateX(-140%) skewX(-16deg);
    animation: sweep 1.2s linear infinite;
    will-change: transform;
  }
  @keyframes sweep {
    to {
      transform: translateX(330%) skewX(-16deg);
    }
  }
  .box.pending {
    background-image: linear-gradient(100deg, transparent 30%, color-mix(in srgb, var(--ml-accent) 18%, transparent) 50%, transparent 70%) !important;
  }
  /* 動作軽減の設定時：走査を停止し、淡色の単色で表示 */
  @media (prefers-reduced-motion: reduce) {
    .body.working::before {
      animation: none;
      transform: none;
      width: 100%;
      background: color-mix(in srgb, var(--ml-accent) 12%, transparent);
    }
  }
  .panel {
    position: absolute;
    inset: 8px 8px 8px auto;
    width: min(360px, calc(100% - 16px));
    display: flex;
    flex-direction: column;
    border-radius: 10px;
    background: rgba(24, 24, 28, 0.94);
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.4);
  }
  /* 原文表示キーの押下中：範囲上の表示を全て非表示（原文を遮蔽しない） */
  .body.peek .panel,
  .body.peek .status {
    visibility: hidden;
  }
  .status {
    position: absolute;
    left: 8px;
    bottom: 8px;
    max-width: calc(100% - 40px);
    border-radius: 6px;
    padding: 4px 8px;
    font-size: 11px;
    background: rgba(24, 24, 28, 0.85);
  }
  .status.paused {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .status kbd {
    font: inherit;
    padding: 0 4px;
    border: 1px solid currentColor;
    border-radius: 3px;
    opacity: 0.8;
  }
  .status.error {
    color: #fca5a5;
  }
  .grip {
    position: absolute;
    right: 0;
    bottom: 0;
    width: 18px;
    height: 18px;
    cursor: nwse-resize;
    background: linear-gradient(135deg, transparent 50%, color-mix(in srgb, var(--ml-accent) 85%, transparent) 50%);
    border-bottom-right-radius: 2px;
  }
</style>
