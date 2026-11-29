<script lang="ts">
  import { t, textEm } from '$lib/i18n';
  import { onMount, type Snippet } from 'svelte';
  import {
    AppWindow,
    Captions,
    ChevronDown,
    ClipboardCopy,
    EllipsisVertical,
    Eye,
    EyeOff,
    Languages,
    Magnet,
    Maximize2,
    Minimize2,
    MousePointerBan,
    MousePointerClick,
    Plus,
    Radio,
    RefreshCw,
    ScanText,
    TextSelect,
    Volume2,
    VolumeX,
    X
  } from 'lucide-svelte';
  import { LANGUAGES, languageLabel } from '$lib/lens-overlay';
  import { planBar, type BarPlan } from '$lib/lens-bar';
  import { FIT_TO_SUBTITLES_ENABLED } from '$lib/lens-fit';
  import type { LensReadMode } from '$lib/ipc';

  /**
   * ウィンドウ翻訳のタイトルバー。左寄せ：操作、中央：見出し（lead）、右寄せ：設定・最大化・閉じる。
   * 各側は分類単位で整列し、分類の境界へ区切り線。幅の不足時は保持順位の低い項目から縦メニューへ収納。
   * 配色は親要素の CSS 変数（--la-hover・--la-pressed・--la-bg）で指定。
   */
  let {
    continuous,
    showOriginal,
    showText,
    targetLanguage,
    readMode = 'subtitle',
    speak = false,
    hasText = true,
    busy = false,
    maximized = false,
    operate = false,
    operateKey = '',
    attachedTo = '',
    attachOpen = false,
    fit = 'idle',
    menuOpen = $bindable(false),
    lead,
    oncontinuous,
    onrefresh,
    onoriginal,
    onlanguage,
    onreadmode,
    onspeak,
    oncopy,
    ontext,
    onexplain,
    onfit,
    onmaximize,
    onoperate,
    onattach,
    onadd,
    onclose
  }: {
    continuous: boolean;
    showOriginal: boolean;
    showText: boolean;
    targetLanguage: string;
    /** 読取方式（字幕：逐次表示の完了後に前文脈付きで翻訳、UI：読取単位で翻訳し前文脈の継承なし）。 */
    readMode?: LensReadMode;
    /** 訳文の読上（OS の音声合成）。 */
    speak?: boolean;
    /** 翻訳対象の文字あり（原文切替・コピー・説明の可否）。 */
    hasText?: boolean;
    busy?: boolean;
    /** ウィンドウが最大化中（全画面翻訳）。 */
    maximized?: boolean;
    /** 操作モード（訳文の選択・コピー可）。false は透過モード（クリックは背面へ）。 */
    operate?: boolean;
    /** 操作モード切替のショートカット表記（title へ併記）。 */
    operateKey?: string;
    /** 吸着先（他アプリのウィンドウ）の名称。空文字：吸着なし。 */
    attachedTo?: string;
    /** 吸着メニューの表示中。 */
    attachOpen?: boolean;
    /** 字幕領域への自動整形の状態（未実行・観測中・整形済）。 */
    fit?: 'idle' | 'observing' | 'fitted';
    /** 縦メニューの表示中（表示中はウィンドウ本体でのマウス操作の受付が必要）。 */
    menuOpen?: boolean;
    /** 見出し（タイトルバー中央）。 */
    lead?: Snippet;
    oncontinuous: () => void;
    onrefresh: () => void;
    onoriginal: () => void;
    onlanguage: (code: string) => void;
    onreadmode?: (mode: LensReadMode) => void;
    onspeak?: () => void;
    oncopy: () => void;
    ontext: () => void;
    onexplain: () => void;
    onfit: () => void;
    onmaximize: () => void;
    onoperate: () => void;
    /** 吸着メニューの開閉。 */
    onattach: () => void;
    onadd: () => void;
    onclose: () => void;
  } = $props();

  interface Action {
    key: string;
    icon: typeof X;
    label: string;
    title: string;
    pressed?: boolean;
    disabled?: boolean;
    spin?: boolean;
    run: () => void;
  }

  /**
   * タイトルバーの項目（表示順）。side 0：左側（操作）、1：右側（設定・ウィンドウ操作）。
   * group：分類（境界へ区切り線）。keep：保持順位（小さい順に縦メニューへ収納）。
   */
  interface Slot {
    side: 0 | 1;
    group: number;
    keep: number;
    item: Action | 'language' | 'more';
  }

  const add = $derived<Action>({
    key: 'add',
    icon: Plus,
    label: t('lens-actions:add_window_same_size_placed_alongside'),
    title: t('lens-actions:add_window_same_size_placed_alongside'),
    run: onadd
  });
  const refresh = $derived<Action>({
    key: 'refresh',
    icon: RefreshCw,
    label: t('lens-actions:recapture'),
    title: t('lens-actions:recapture'),
    disabled: busy,
    spin: busy,
    run: onrefresh
  });
  const copy = $derived<Action>({
    key: 'copy',
    icon: ClipboardCopy,
    label: t('common:copy'),
    title: t('lens-actions:copy_ctrl_c'),
    disabled: !hasText,
    run: oncopy
  });
  const explainAction = $derived<Action>({
    key: 'explain',
    icon: Languages,
    label: t('lens-actions:explain'),
    title: t('lens-actions:explain'),
    disabled: !hasText,
    run: onexplain
  });
  // 字幕領域へ整形：無効化中は項目自体を非表示（FIT_TO_SUBTITLES_ENABLED）
  const fitAction = $derived<Action>({
    key: 'fit',
    icon: ScanText,
    label: fit === 'observing' ? t('lens-actions:stop_observing_action') : fit === 'fitted' ? t('lens-actions:restore_before_reflow') : t('lens-actions:fit_to_subtitles'),
    title:
      fit === 'observing'
        ? t('lens-actions:observing_the_subtitle_area_click_to_stop')
        : fit === 'fitted'
          ? t('lens-actions:restore_the_position_and_size_from_before')
          : t('lens-actions:fit_to_subtitles_observes_where_text_appears'),
    pressed: fit === 'observing',
    run: onfit
  });
  const continuousAction = $derived<Action>({
    key: 'continuous',
    icon: Radio,
    label: t('common:continuous'),
    title: continuous
      ? t('lens-actions:continuous_on_retranslates_when_the_screen')
      : t('lens-actions:continuous_off_click_to_follow_screen'),
    pressed: continuous,
    run: oncontinuous
  });
  const readModeAction = $derived<Action>({
    key: 'readmode',
    icon: readMode === 'ui' ? AppWindow : Captions,
    label: readMode === 'ui' ? t('lens-actions:read_mode_ui') : t('lens-actions:read_mode_subtitles'),
    title:
      readMode === 'ui'
        ? t('lens-actions:read_mode_ui_translates_each_read_on')
        : t('lens-actions:read_mode_subtitles_translates_once_the_text'),
    run: () => onreadmode?.(readMode === 'ui' ? 'subtitle' : 'ui')
  });
  const originalAction = $derived<Action>({
    key: 'original',
    icon: showOriginal ? Eye : EyeOff,
    label: showOriginal ? t('common:show_translation') : t('common:show_source'),
    title: t('lens-actions:toggle_source_translation'),
    pressed: showOriginal,
    disabled: !hasText,
    run: onoriginal
  });
  const textAction = $derived<Action>({
    key: 'text',
    icon: TextSelect,
    label: t('lens-actions:show_text'),
    title: t('lens-actions:show_text'),
    pressed: showText,
    run: ontext
  });
  const speakAction = $derived<Action>({
    key: 'speak',
    icon: speak ? Volume2 : VolumeX,
    label: t('speech:read_aloud'),
    title: speak ? t('speech:read_aloud_on_window') : t('speech:read_aloud_off_window'),
    pressed: speak,
    run: () => onspeak?.()
  });
  const operateAction = $derived<Action>({
    key: 'operate',
    icon: operate ? MousePointerClick : MousePointerBan,
    label: operate ? t('lens-actions:interact_mode') : t('lens-actions:click_through_mode'),
    title:
      (operate
        ? t('lens-actions:interact_mode_select_and_copy_translations')
        : t('lens-actions:click_through_mode_clicks_pass_to_what')) +
      (operateKey ? ` (${operateKey})` : ''),
    pressed: operate,
    run: onoperate
  });
  const attachAction = $derived<Action>({
    key: 'attach',
    icon: Magnet,
    label: t('common:attach'),
    title: attachedTo
      ? t('lens-actions:attached_name_follows_moves_and_resizes', { name: attachedTo })
      : t('lens-actions:attach_follow_another_apps_window'),
    pressed: !!attachedTo || attachOpen,
    run: onattach
  });
  const maximizeAction = $derived<Action>({
    key: 'maximize',
    icon: maximized ? Minimize2 : Maximize2,
    label: maximized ? t('lens-actions:restore_size') : t('lens-actions:maximize_full_screen_translation'),
    title: maximized ? t('lens-actions:restore_size') : t('lens-actions:maximize_full_screen_translation'),
    run: onmaximize
  });
  const closeAction = $derived<Action>({
    key: 'close',
    icon: X,
    label: t('lens-actions:close_esc'),
    title: t('lens-actions:close_esc'),
    run: onclose
  });

  const ALWAYS = Number.POSITIVE_INFINITY;
  /**
   * 左側：ウィンドウ追加 | 読取・訳文の操作。右側：読取設定 | 表示設定 | ウィンドウの挙動 | 最大化・閉じる。
   * 保持順位は従来の収納順（連続翻訳・操作モード・吸着を最優先）を踏襲。
   */
  const slots = $derived<Slot[]>([
    { side: 0, group: 0, keep: ALWAYS, item: add },
    ...(FIT_TO_SUBTITLES_ENABLED ? [{ side: 0, group: 0, keep: 2, item: fitAction } satisfies Slot] : []),
    { side: 0, group: 1, keep: 9, item: refresh },
    { side: 0, group: 1, keep: 3, item: copy },
    { side: 0, group: 1, keep: 1, item: explainAction },
    { side: 1, group: 2, keep: 12, item: continuousAction },
    { side: 1, group: 2, keep: 5, item: readModeAction },
    { side: 1, group: 2, keep: 6, item: 'language' },
    { side: 1, group: 3, keep: 8, item: originalAction },
    { side: 1, group: 3, keep: 2.5, item: textAction },
    { side: 1, group: 3, keep: 4, item: speakAction },
    { side: 1, group: 4, keep: 11, item: operateAction },
    { side: 1, group: 4, keep: 10, item: attachAction },
    { side: 1, group: 4, keep: ALWAYS, item: 'more' },
    { side: 1, group: 5, keep: ALWAYS, item: maximizeAction },
    { side: 1, group: 5, keep: ALWAYS, item: closeAction }
  ]);
  const slotKey = (s: Slot) => (typeof s.item === 'string' ? s.item : s.item.key);

  /** 区切り線の占有幅（px、CSS の .sep の幅・左右余白と同値）。 */
  const SEP = 1 + 4 * 2;
  /** 見出し欄の最小幅（ドラッグ領域の確保、CSS の .mid の min-width と同値）。 */
  const MID = 16;

  let rootEl: HTMLDivElement;
  let plan = $state<BarPlan>({ visible: [], sepBefore: [] });
  const shownAt = (i: number) => plan.visible[i] ?? !(slots[i]?.item === 'more');
  /** 縦メニューへ収納中の項目（表示順）と、直前の区切り線の有無。 */
  const hiddenItems = $derived.by(() => {
    const out: { slot: Slot; sep: boolean }[] = [];
    let group: number | null = null;
    slots.forEach((s, i) => {
      if (s.item === 'more' || shownAt(i)) return;
      out.push({ slot: s, sep: group !== null && group !== s.group });
      group = s.group;
    });
    return out;
  });
  const overflow = $derived(hiddenItems.length > 0);

  function measure() {
    if (!rootEl) return;
    const widths = [...rootEl.querySelectorAll<HTMLElement>('[data-slot]')].map((el) => el.offsetWidth);
    if (widths.length !== slots.length) return;
    const next = planBar(
      slots.map((s, i) => ({ width: widths[i], side: s.side, group: s.group, keep: s.keep, more: s.item === 'more' })),
      rootEl.clientWidth - MID,
      SEP
    );
    if (
      next.visible.some((v, i) => v !== plan.visible[i]) ||
      next.sepBefore.some((v, i) => v !== plan.sepBefore[i]) ||
      next.visible.length !== plan.visible.length
    )
      plan = next;
  }

  onMount(() => {
    const ro = new ResizeObserver(measure);
    ro.observe(rootEl);
    return () => ro.disconnect();
  });
  // 項目の幅が変化する更新（言語名など）の後に再計測
  $effect(() => {
    void slots;
    void targetLanguage;
    measure();
  });
  $effect(() => {
    if (!overflow) menuOpen = false;
  });

  function outside(e: PointerEvent) {
    if (menuOpen && !(e.target as Element | null)?.closest?.('.menu, .more')) menuOpen = false;
  }

  function run(a: Action, fromMenu: boolean) {
    a.run();
    if (fromMenu) menuOpen = false;
  }
</script>

<svelte:window onpointerdown={outside} onblur={() => (menuOpen = false)} />

{#snippet language(inMenu: boolean)}
  <label class={inMenu ? 'mi lang' : 'tb lang'} title={t('common:target_language')}>
    {#if inMenu}<Languages class="h-4 w-4" /><span class="lb">{t('common:to')}</span>{/if}
    <span class="sel">
      <select
        aria-label={t('common:target_language')}
        style="width: calc({textEm(languageLabel(targetLanguage))}em + 2px)"
        value={targetLanguage}
        onchange={(e) => onlanguage((e.currentTarget as HTMLSelectElement).value)}
      >
        {#if !LANGUAGES.some((l) => l.code === targetLanguage)}
          <option value={targetLanguage}>{languageLabel(targetLanguage)}</option>
        {/if}
        {#each LANGUAGES as l (l.code)}
          <option value={l.code}>{t(l.label)}</option>
        {/each}
      </select>
      <ChevronDown class="h-3 w-3 opacity-70" />
    </span>
  </label>
{/snippet}

{#snippet slot(s: Slot, i: number)}
  {#if plan.sepBefore[i]}<span class="sep" aria-hidden="true"></span>{/if}
  {#if s.item === 'language'}
    <span class="item" class:off={!shownAt(i)} data-slot>{@render language(false)}</span>
  {:else if s.item === 'more'}
    <button
      class="tb more"
      class:off={!shownAt(i)}
      data-slot
      aria-haspopup="menu"
      aria-expanded={menuOpen}
      aria-pressed={menuOpen}
      onclick={() => (menuOpen = !menuOpen)}
      title={t('lens-actions:more_actions')}
    >
      <EllipsisVertical class="h-4 w-4" />
    </button>
  {:else}
    {@const a = s.item}
    <button
      class="tb"
      class:off={!shownAt(i)}
      data-slot
      data-action={a.key}
      aria-pressed={a.pressed}
      disabled={a.disabled}
      onclick={() => run(a, false)}
      title={a.title}
    >
      <a.icon class="h-4 w-4 {a.spin ? 'animate-spin' : ''}" />
    </button>
  {/if}
{/snippet}

<div class="la" bind:this={rootEl} role="group" aria-label={t('lens-actions:window_translation_controls')} data-tauri-drag-region>
  <div class="side left" data-tauri-drag-region>
    {#each slots as s, i (slotKey(s))}
      {#if s.side === 0}{@render slot(s, i)}{/if}
    {/each}
  </div>
  <div class="mid" data-tauri-drag-region>{@render lead?.()}</div>
  <div class="side right" data-tauri-drag-region>
    {#each slots as s, i (slotKey(s))}
      {#if s.side === 1}{@render slot(s, i)}{/if}
    {/each}
  </div>
</div>

{#if menuOpen && overflow}
  <div class="menu" role="menu" aria-label={t('lens-actions:more_actions')}>
    {#each hiddenItems as { slot: s, sep } (slotKey(s))}
      {#if sep}<span class="msep" role="separator"></span>{/if}
      {#if s.item === 'language'}
        {@render language(true)}
      {:else if s.item !== 'more'}
        {@const a = s.item}
        <button
          class="mi"
          data-action={a.key}
          role={a.pressed === undefined ? 'menuitem' : 'menuitemcheckbox'}
          aria-checked={a.pressed}
          disabled={a.disabled}
          onclick={() => run(a, true)}
          title={a.title}
        >
          <a.icon class="h-4 w-4 {a.spin ? 'animate-spin' : ''}" /><span class="lb">{a.label}</span>
        </button>
      {/if}
    {/each}
  </div>
{/if}

<style>
  /* 左側・見出し・右側の 3 列。左右の列は同幅を優先し、見出しを中央へ配置
     （片側の項目が多い場合は見出しを残余幅の中央へ配置）。余白はウィンドウのドラッグ領域。 */
  .la {
    flex: 1 1 0;
    min-width: 0;
    align-self: stretch;
    display: grid;
    grid-template-columns: 1fr minmax(0, auto) 1fr;
    align-items: center;
  }
  .side {
    position: relative;
    align-self: stretch;
    display: flex;
    align-items: center;
  }
  .side.right {
    justify-content: flex-end;
  }
  .mid {
    min-width: 16px;
    overflow: hidden;
    display: flex;
    justify-content: center;
    padding: 0 4px;
  }
  /* 分類の境界 */
  .sep {
    flex: none;
    width: 1px;
    height: 16px;
    margin: 0 4px;
    background: rgba(255, 255, 255, 0.18);
  }
  .msep {
    flex: none;
    height: 1px;
    margin: 4px;
    background: rgba(255, 255, 255, 0.14);
  }
  .item {
    flex: none;
    display: inline-flex;
  }
  /* 縦メニューへ収納中の項目：幅の計測用に配置は維持し、表示・操作の対象から除外 */
  .off {
    position: absolute;
    left: 0;
    top: 0;
    visibility: hidden;
    pointer-events: none;
  }
  .tb {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border-radius: 6px;
    padding: 4px;
    font-size: 11px;
    white-space: nowrap;
    transition: background 120ms;
  }
  .tb:hover:not(:disabled),
  .mi:hover:not(:disabled) {
    background: var(--la-hover, rgba(255, 255, 255, 0.1));
  }
  .tb[aria-pressed='true'],
  .mi[aria-checked='true'] {
    background: var(--la-pressed, color-mix(in srgb, var(--ml-accent) 35%, transparent));
  }
  .tb:disabled,
  .mi:disabled {
    opacity: 0.4;
  }
  .sel {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  /* 独自描画。選択肢は文字色・背景色を対で指定（背景色なしでは OS の配色設定の既定色となり、
     暗色設定で文字が判読不可） */
  .lang select {
    appearance: none;
    -webkit-appearance: none;
    background: transparent;
    color: inherit;
    border: none;
    outline: none;
    font: inherit;
    cursor: pointer;
    padding: 0;
  }
  .lang select option {
    color: #111;
    background-color: #fff;
  }
  /* 縦メニュー：タイトルバー直下の右端。ウィンドウの高さ不足時は内部スクロール。 */
  .menu {
    position: absolute;
    top: calc(100% + 4px);
    right: 4px;
    z-index: 10;
    display: flex;
    flex-direction: column;
    min-width: min(148px, calc(100vw - 8px));
    max-width: calc(100vw - 8px);
    /* ウィンドウの高さ − タイトルバー（32px）− 上下の余白 */
    max-height: calc(100vh - 40px);
    box-sizing: border-box;
    overflow-y: auto;
    border-radius: 8px;
    padding: 4px;
    background: var(--la-bg, rgb(24, 24, 28));
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.4);
  }
  .mi {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    border-radius: 6px;
    padding: 4px 8px;
    font-size: 12px;
    text-align: left;
    white-space: nowrap;
    transition: background 120ms;
  }
  .mi :global(svg) {
    flex: none;
  }
  .mi.lang .sel {
    margin-left: auto;
  }
</style>
