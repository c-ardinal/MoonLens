<!--
  Text translation page: two panes (source / result) with a language
  pair, swap, copy, Ctrl+Enter and opt-in auto-translate.

  Translation goes through the same `run_translate` command as the rest
  of the app (provider chain, privacy gates, fallbacks). Multi-line input
  is translated line by line so logs and code keep their structure;
  every line is sent with the lines already translated as history, so a
  context-aware engine reads it in context instead of blind.
-->
<script lang="ts">
  import { t } from '$lib/i18n';
  import { holdMotion } from '$lib/pixel/motion.svelte';
  import PixelTitle from '$lib/components/PixelTitle.svelte';
  import AlignedText from '$lib/components/AlignedText.svelte';
  import { alignmentFor } from '$lib/align.svelte';
  import { caretOffset, selectionOffsets } from '$lib/caret';
  import InfoButton from '$lib/components/InfoButton.svelte';
  import { resultInfo } from '$lib/info-rows';
  import { onDestroy, onMount } from 'svelte';
  import { ArrowLeftRight, Copy, Languages, Loader2, Square, Volume2, X } from 'lucide-svelte';
  import { getSettings, recordTranslation, runTranslate, type TaskResult } from '$lib/ipc';
  import { extractText } from '$lib/result';
  import { copyText } from '$lib/toast.svelte';
  import { parseError, type UiError } from '$lib/errors';
  import { LANGUAGES, SOURCE_LANGUAGES, writtenLanguage } from '$lib/lens-overlay';
  import { partJoiner, translateLines, type LineHistory } from '$lib/translate-line';
  import { Speaker } from '$lib/speech.svelte';

  /** label は文言のキー ID（表示時に `t()` で取得）。 */
  const SOURCE_LANGS = $derived([{ code: 'auto', name: t('common:detect') }, ...SOURCE_LANGUAGES]);
  const TARGET_LANGS = LANGUAGES;

  const PAIR_KEY = 'moonlens.translate.pair';
  const AUTO_KEY = 'moonlens.translate.auto';
  const DEBOUNCE_MS = 600;

  let sourceLang = $state('auto');
  let targetLang = $state('ja');
  let inputText = $state('');
  let resultText = $state('');
  /** 表示中の訳文の原文（入力欄の編集後は語句対応の対象外）。 */
  let resultSource = $state('');
  /** 表示中の訳文の言語（選択欄の変更後も訳文の言語を保持）。 */
  let resultLang = 'ja';
  let translating = $state(false);
  // 推論中はメインウィンドウの演出を停止
  $effect(() => (translating ? holdMotion() : undefined));
  let error = $state<UiError | null>(null);
  /** 翻訳モデルの表示名（情報ボタン）。 */
  let model = $state<string | null>(null);
  let latencyMs = $state<number | null>(null);
  let autoTranslate = $state(false);
  let progress = $state<string | null>(null);

  /** 訳文の読上（OS の音声合成）。 */
  const speaker = new Speaker();
  let stopListening: (() => void) | undefined;
  function toggleSpeak(): void {
    if (speaker.busy) speaker.stop();
    else speaker.say(resultText, resultLang);
  }

  let debounceTimer: ReturnType<typeof setTimeout> | undefined;
  /** Bumped on every run and on clear, so a run whose input or language
   *  changed under it does not overwrite the newer state. */
  let runId = 0;
  /** A request that arrived while a run was in flight; replayed after. */
  let rerun = false;
  /** Last saved (source, result), to skip duplicate history rows. */
  let lastSavedKey = '';

  /** 原文・訳文の語句対応。原文は入力欄の非編集時に重ねる表示層で強調。 */
  const alignment = $derived(resultText && resultSource === inputText ? alignmentFor(inputText, resultText) : null);
  let inputEl = $state<HTMLTextAreaElement | null>(null);
  let overlayEl = $state<HTMLDivElement | null>(null);
  let editing = $state(false);
  /** 入力欄のスクロールバー幅（表示層の折返し位置を一致）。 */
  let scrollbarWidth = $state(0);
  const showOverlay = $derived(!!alignment && !editing);

  function syncOverlay(): void {
    if (!inputEl || !overlayEl) return;
    scrollbarWidth = inputEl.offsetWidth - inputEl.clientWidth;
    overlayEl.scrollTop = inputEl.scrollTop;
  }
  $effect(() => {
    if (showOverlay && overlayEl) syncOverlay();
  });

  /** 表示層のクリック：入力欄の該当位置から編集開始。表示層の選択範囲は入力欄へ継承。 */
  function editAt(e: MouseEvent): void {
    if (!inputEl || !overlayEl) return;
    const range = selectionOffsets(overlayEl);
    const at = range ? null : caretOffset(overlayEl, e.clientX, e.clientY);
    inputEl.focus();
    if (range) inputEl.setSelectionRange(range[0], range[1]);
    else if (at != null) inputEl.setSelectionRange(at, at);
  }

  const charCount = $derived(inputText.length);
  const canTranslate = $derived(!translating && inputText.trim().length > 0);

  function readPrefs(): void {
    try {
      const raw = localStorage.getItem(PAIR_KEY);
      if (raw) {
        const p = JSON.parse(raw) as { source?: unknown; target?: unknown };
        if (typeof p.source === 'string' && SOURCE_LANGS.some((l) => l.code === p.source)) {
          sourceLang = p.source;
        }
        if (typeof p.target === 'string' && TARGET_LANGS.some((l) => l.code === p.target)) {
          targetLang = p.target;
        }
      }
      autoTranslate = localStorage.getItem(AUTO_KEY) === '1';
    } catch {
      /* storage unavailable: keep the settings defaults */
    }
  }

  function savePrefs(): void {
    try {
      localStorage.setItem(PAIR_KEY, JSON.stringify({ source: sourceLang, target: targetLang }));
      localStorage.setItem(AUTO_KEY, autoTranslate ? '1' : '0');
    } catch {
      /* ignore */
    }
  }

  onMount(async () => {
    // Settings give the defaults; the last pair used here wins.
    try {
      const s = await getSettings();
      const target = s?.subtitle?.target_language;
      if (typeof target === 'string' && TARGET_LANGS.some((l) => l.code === target)) {
        targetLang = target;
      }
    } catch {
      /* backend unreachable: keep state defaults */
    }
    readPrefs();
    // Tauri 外（UI 監査）では受信不可。
    speaker
      .listen()
      .then((stop) => (stopListening = stop))
      .catch(() => {});
  });

  onDestroy(() => {
    stopListening?.();
    runId += 1;
    if (debounceTimer) clearTimeout(debounceTimer);
  });

  function resetResult(): void {
    // 待機中（他ウィンドウの読上中）の依頼も破棄。
    speaker.stop();
    resultText = '';
    model = null;
    latencyMs = null;
  }

  function scheduleAuto(): void {
    if (!autoTranslate) return;
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => void translate(), DEBOUNCE_MS);
  }

  function request(text: string, history: LineHistory): Promise<TaskResult> {
    return runTranslate({
      text,
      source_language: sourceLang,
      target_language: targetLang,
      history: history.map(([s, t]) => [s, t] as [string, string])
    });
  }

  async function translate(): Promise<void> {
    if (translating) {
      rerun = true;
      return;
    }
    const text = inputText.trim();
    if (!text) {
      resetResult();
      error = null;
      return;
    }

    const id = ++runId;
    const target = targetLang;
    const source = inputText;
    translating = true;
    progress = null;
    error = null;
    const started = performance.now();
    try {
      // 行単位・長文は文単位の区間で順次翻訳（前の区間を文脈に参照）。
      // 入力は未加工：意図的な空行を訳文でも維持
      const res = await translateLines(
        source.includes('\n') ? source : text,
        async (line, history) => {
          const r = await request(line, history);
          return {
            text: extractText(r).replace(/\s*\n+\s*/g, ' ').trim(),
            provider: r.used_provider ?? null,
            viaCloud: Boolean(r.via_cloud),
            model: r.used_model ?? null
          };
        },
        (done, total) => {
          if (id === runId && total > 1) progress = t('translate:progress_percent', { n: Math.floor((done / total) * 100) });
        },
        partJoiner(target)
      );
      const output = res.output;
      const usedProvider = res.firstProvider;
      const cloud = res.firstViaCloud;
      if (id !== runId) return;
      resultText = output;
      resultSource = source;
      resultLang = target;
      model = res.firstModel;
      latencyMs = Math.round(performance.now() - started);
      await saveHistory(source, output, usedProvider, res.firstModel, cloud, latencyMs);
    } catch (e) {
      if (id !== runId) return;
      error = parseError(e);
      resetResult();
    } finally {
      translating = false;
      progress = null;
      if (rerun) {
        rerun = false;
        void translate();
      }
    }
  }

  async function saveHistory(
    src: string,
    dst: string,
    usedProvider: string | null,
    usedModel: string | null,
    cloud: boolean,
    translateMs: number
  ): Promise<void> {
    if (!src.trim() || !dst.trim()) return;
    const key = `${src.trim()}␟${dst.trim()}`;
    if (key === lastSavedKey) return;
    try {
      await recordTranslation({
        source_text: src,
        result_text: dst,
        provider: usedProvider,
        model: usedModel,
        via_cloud: cloud,
        translate_ms: translateMs
      });
      lastSavedKey = key;
    } catch {
      /* best effort: the translation itself succeeded */
    }
  }

  function swap(): void {
    // A target-only variant (やさしい日本語) becomes its base language
    // on the source side.
    const written = writtenLanguage(targetLang);
    if (sourceLang === 'auto') {
      sourceLang = written;
      targetLang = written === 'ja' ? 'en' : 'ja';
    } else {
      [sourceLang, targetLang] = [written, sourceLang];
    }
    if (resultText) {
      // 未編集の組（原文・訳文が対応）は入替後も語句対応を維持
      const paired = resultSource === inputText;
      [inputText, resultText] = [resultText, inputText];
      resultSource = paired ? inputText : '';
      resultLang = targetLang;
      model = null;
      latencyMs = null;
    }
    savePrefs();
    scheduleAuto();
  }

  function clearAll(): void {
    runId += 1;
    inputText = '';
    error = null;
    resetResult();
    if (debounceTimer) clearTimeout(debounceTimer);
  }

  function copyResult(): void {
    if (resultText) void copyText(resultText, t('common:translated_text'));
  }

  function onKeyDown(e: KeyboardEvent): void {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      void translate();
    }
  }

  function onLangChange(): void {
    savePrefs();
    if (inputText.trim()) scheduleAuto();
  }

  function onAutoChange(v: boolean): void {
    autoTranslate = v;
    savePrefs();
    if (v && inputText.trim()) scheduleAuto();
  }
</script>

<!-- 画面高へ固定：長文は入力欄・出力欄の内部でスクロール（操作部を常時表示） -->
<main class="px-body mx-auto flex max-w-5xl flex-col gap-4 px-4 py-6 sm:px-6">
  <header class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
    <div class="min-w-0">
      <div class="page-title"><PixelTitle text={t('common:text_translation')} tag="h1" height={40} fit /></div>
      <p class="text-sm text-ink-muted">{t('translate:multiple_lines_are_translated_line_by_line')}</p>
    </div>
    <label class="inline-flex shrink-0 cursor-pointer items-center gap-2 text-sm" title={t('translate:translates_0_6_s_after_typing_stops')}>
      <span class="text-ink-muted">{t('translate:auto_translate')}</span>
      <span class="relative inline-flex items-center">
        <input
          type="checkbox"
          class="peer sr-only"
          checked={autoTranslate}
          onchange={(e) => onAutoChange((e.currentTarget as HTMLInputElement).checked)}
        />
        <span class="h-5 w-9 rounded-full bg-surface-muted ring-1 ring-border transition peer-checked:bg-accent"></span>
        <span
          data-grid-exempt
          class="absolute left-0.5 top-0.5 h-4 w-4 rounded-full bg-white shadow transition peer-checked:translate-x-4"
        ></span>
      </span>
    </label>
  </header>

  <div class="flex flex-wrap items-end gap-2">
    <label class="flex min-w-0 flex-1 flex-col gap-1 text-xs text-ink-muted">
      {t('translate:from')}
      <select
        class="rounded-ml-sm border border-border bg-surface px-2 py-1.5 text-sm text-ink"
        bind:value={sourceLang}
        onchange={onLangChange}
      >
        {#each SOURCE_LANGS as l (l.code)}
          <option value={l.code}>{l.name}</option>
        {/each}
      </select>
    </label>
    <button
      type="button"
      class="inline-flex h-12 w-12 shrink-0 items-center justify-center rounded-ml-sm border border-border bg-surface text-ink-muted transition hover:border-accent/60 hover:text-ink"
      title={t('translate:swap_languages')}
      aria-label={t('translate:swap_languages')}
      onclick={swap}
    >
      <ArrowLeftRight class="h-4 w-4" />
    </button>
    <label class="flex min-w-0 flex-1 flex-col gap-1 text-xs text-ink-muted">
      {t('common:to')}
      <select
        class="rounded-ml-sm border border-border bg-surface px-2 py-1.5 text-sm text-ink"
        bind:value={targetLang}
        onchange={onLangChange}
      >
        {#each TARGET_LANGS as l (l.code)}
          <option value={l.code}>{l.name}</option>
        {/each}
      </select>
    </label>
  </div>

  <div class="panes grid gap-3 sm:grid-cols-2">
    <section class="flex min-h-0 min-w-0 flex-col rounded-ml border border-border bg-surface-elevated shadow-ml">
      <div class="relative flex min-h-0 flex-1">
      <textarea
        bind:this={inputEl}
        class="scrollbar-minimal min-h-0 w-full flex-1 resize-none rounded-t-ml bg-transparent p-3 text-sm leading-relaxed outline-none"
        class:text-transparent={showOverlay}
        onfocus={() => (editing = true)}
        onblur={() => (editing = false)}
        onscroll={syncOverlay}
        placeholder={t('translate:text_to_translate_ctrl_enter_to_translate')}
        aria-label={t('translate:source_text')}
        spellcheck="false"
        bind:value={inputText}
        oninput={() => {
          error = null;
          scheduleAuto();
        }}
        onkeydown={onKeyDown}
      ></textarea>
      {#if showOverlay}
        <!-- 原文の語句対応：入力欄と同一配置の表示層（クリックで該当位置から編集）。寸法は入力欄へ追従するため格子監査の対象外 -->
        <div
          bind:this={overlayEl}
          class="src-overlay p-3 text-sm leading-relaxed"
          style:padding-right="calc(0.75rem + {scrollbarWidth}px)"
          aria-hidden="true"
          data-grid-exempt
          onclick={editAt}
          onwheel={(e) => inputEl && (inputEl.scrollTop += e.deltaY)}
        >
          <AlignedText {alignment} side="source" pinnable={false} />
        </div>
      {/if}
      </div>
      <div class="flex items-center justify-between gap-2 h-14 border-t border-border px-3">
        <span class="text-xs tabular-nums text-ink-faint">
          {t('translate:chars_n', { n: charCount.toLocaleString() })}
        </span>
        <div class="flex items-center gap-2">
          {#if inputText}
            <button
              type="button"
              class="rounded-ml-sm p-1.5 text-ink-faint transition hover:bg-surface-muted hover:text-ink"
              title={t('common:clear')}
              aria-label={t('common:clear')}
              onclick={clearAll}
            >
              <X class="h-4 w-4" />
            </button>
          {/if}
          <button
            type="button"
            class="inline-flex items-center gap-1.5 rounded-ml-sm border border-accent bg-accent px-3 py-1.5 text-sm font-medium text-white transition disabled:opacity-50"
            disabled={!canTranslate}
            onclick={() => void translate()}
          >
            {#if translating}
              <Loader2 class="h-4 w-4 animate-spin" />
              {progress ?? t('translate:translating')}
            {:else}
              <Languages class="h-4 w-4" />
              {t('common:translate_action')}
            {/if}
          </button>
        </div>
      </div>
    </section>

    <section
      class="flex min-h-0 min-w-0 flex-col rounded-ml border border-border bg-surface-elevated shadow-ml"
      aria-live="polite"
    >
      <!-- tabindex：キーボードでのスクロール用 -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div class="scrollbar-minimal min-h-0 flex-1 overflow-y-auto p-3 text-sm leading-relaxed" tabindex="0" role="region" aria-label={t('translate:translation')}>
        {#if error}
          <div class="rounded-ml-sm border border-red-500/50 bg-red-500/10 p-3 text-red-500" role="alert">
            <p class="break-words">{error.message}</p>
            {#if error.fix}
              <a href={error.fix.route} class="mt-1 inline-block text-accent underline-offset-2 hover:underline">
                {error.fix.label}
              </a>
            {/if}
          </div>
        {:else if resultText}
          <p class="whitespace-pre-wrap break-words" data-testid="translate-result">{#if alignment}<AlignedText {alignment} side="target" />{:else}{resultText}{/if}</p>
        {:else}
          <p class="text-ink-faint">{translating ? t('common:translating') : t('translate:translation')}</p>
        {/if}
      </div>
      <div class="flex items-center justify-between gap-2 h-14 border-t border-border px-3">
        <span class="min-w-0 flex-1"></span>
        {#if speaker.note}
          <span class="min-w-0 truncate text-xs text-red-500" role="status" title={speaker.note}>{speaker.note}</span>
        {/if}
        <InfoButton rows={resultInfo(model, latencyMs)} up />
        <button
          type="button"
          class="sbtn icon neutral"
          data-testid="translate-speak"
          aria-pressed={speaker.busy}
          title={speaker.busy ? t('speech:stop_reading') : t('speech:read_translation_aloud')}
          aria-label={speaker.busy ? t('speech:stop_reading') : t('speech:read_translation_aloud')}
          disabled={!resultText && !speaker.busy}
          onclick={toggleSpeak}
        >
          {#if speaker.busy}<Square class="h-3.5 w-3.5" />{:else}<Volume2 class="h-3.5 w-3.5" />{/if}
        </button>
        <button
          type="button"
          class="sbtn icon neutral"
          title={t('common:copy_translation')}
          aria-label={t('common:copy_translation')}
          disabled={!resultText}
          onclick={copyResult}
        >
          <Copy class="h-3.5 w-3.5" />
        </button>
      </div>
    </section>
  </div>
</main>

<style>
  /* 入力欄へ重ねる原文の表示層：入力欄と同一の折返し・スクロール位置。語句以外の箇所は入力欄へ透過 */
  .src-overlay {
    position: absolute;
    inset: 0;
    overflow: hidden;
    white-space: pre-wrap;
    overflow-wrap: break-word;
    pointer-events: none;
  }
  .src-overlay :global(.ph) {
    pointer-events: auto;
    cursor: text;
  }
  /* 残余の高さを 2 欄へ等分。極小ウィンドウは下限を維持し、画面全体のスクロールへ移行 */
  .panes {
    flex: 1 0 320px;
    min-height: 0;
    grid-auto-rows: minmax(0, 1fr);
  }
  .panes > section > :last-child {
    flex-shrink: 0;
  }
</style>
