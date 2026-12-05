<script lang="ts">
  import { t, textEm } from '$lib/i18n';
  import type { Snippet } from 'svelte';
  import { AppWindow, Captions, ClipboardCopy, Languages, Layers, Radio, RefreshCw, ScanText, TextSelect } from 'lucide-svelte';
  import { DISPLAY_MODES, type DisplayMode } from '$lib/lens-display';
  import WindowTitleBar from './WindowTitleBar.svelte';
  import {
    addItem,
    attachItem,
    autoHideItem,
    languageItem,
    operateItem,
    originalItem,
    speakItem,
    windowItems,
    type BarItem
  } from '$lib/title-bar-items';
  import { FIT_TO_SUBTITLES_ENABLED } from '$lib/lens-fit';
  import type { LensReadMode } from '$lib/ipc';

  /**
   * ウィンドウ翻訳のタイトルバー（共通部品 WindowTitleBar の項目定義）。
   * 操作ボタン（常時表示）：ウィンドウ追加 | 再取得・コピー・内容説明 | 翻訳先 | 原文 | 操作透過・吸着 | 縦メニュー |
   * 位置固定・最大化・閉じる（幅不足時は保持順位の低い順に縦メニューへ収納）。
   * 設定項目は最初から縦メニュー内へ名称付きで配置（ON/OFF は右端のスイッチ、選択式は選択欄）。順：連続翻訳・
   * 読取方式 | 表示形式・テキスト表示・読上 | 自動非表示。
   */
  let {
    continuous,
    showOriginal,
    showText,
    targetLanguage,
    readMode = 'subtitle',
    display = 'overlay',
    speak = false,
    hasText = true,
    busy = false,
    maximized = false,
    operate = false,
    operateKey = '',
    autoHide = false,
    autoHideKey = '',
    attachedTo = '',
    attachOpen = false,
    pinned = false,
    fit = 'idle',
    menuOpen = $bindable(false),
    concealed = false,
    lead,
    children,
    el = $bindable(),
    oncontinuous,
    onrefresh,
    onoriginal,
    onlanguage,
    onreadmode,
    ondisplay,
    onspeak,
    oncopy,
    ontext,
    onexplain,
    onfit,
    onmaximize,
    onoperate,
    onautohide,
    onattach,
    onpin,
    onadd,
    onclose
  }: {
    continuous: boolean;
    showOriginal: boolean;
    showText: boolean;
    targetLanguage: string;
    /** 読取方式（字幕：逐次表示の完了後に前文脈付きで翻訳、UI：読取単位で翻訳し前文脈の継承なし）。 */
    readMode?: LensReadMode;
    /** 訳文の表示形式（重畳・直下・吹出し・外部）。 */
    display?: DisplayMode;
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
    /** タイトルバー自動非表示（全ウィンドウ共通の設定）。 */
    autoHide?: boolean;
    /** 自動非表示切替のショートカット表記（title へ併記）。 */
    autoHideKey?: string;
    /** 吸着先（他アプリのウィンドウ）の名称。空文字：吸着なし。 */
    attachedTo?: string;
    /** 吸着メニューの表示中。 */
    attachOpen?: boolean;
    /** 位置固定中（移動・サイズ変更・最大化は不可）。 */
    pinned?: boolean;
    /** 字幕領域への自動整形の状態（未実行・観測中・整形済）。 */
    fit?: 'idle' | 'observing' | 'fitted';
    /** 縦メニューの表示中（表示中はウィンドウ本体でのマウス操作の受付が必要）。 */
    menuOpen?: boolean;
    /** 見出し（タイトルバー中央）。 */
    lead?: Snippet;
    /** タイトルバー直下のメニュー（吸着メニュー）。 */
    children?: Snippet;
    el?: HTMLElement;
    oncontinuous: () => void;
    onrefresh: () => void;
    onoriginal: () => void;
    onlanguage: (code: string) => void;
    onreadmode?: (mode: LensReadMode) => void;
    ondisplay?: (mode: DisplayMode) => void;
    onspeak?: () => void;
    oncopy: () => void;
    ontext: () => void;
    onexplain: () => void;
    onfit: () => void;
    onmaximize: () => void;
    onoperate: () => void;
    /** タイトルバー自動非表示の切替。 */
    onautohide: () => void;
    /** 吸着メニューの開閉。 */
    onattach: () => void;
    /** 位置固定の切替。 */
    onpin: () => void;
    onadd: () => void;
    onclose: () => void;
    /** タイトルバーの非表示（自動非表示モード）。 */
    concealed?: boolean;
  } = $props();

  const displayOptions = $derived(DISPLAY_MODES.map((m) => ({ value: m.value, label: t(m.label) })));
  /** 表示形式の概要（選択肢の表示順に各 1 行）。 */
  const displayHelp = $derived(DISPLAY_MODES.map((m) => t(m.help)).join('\n'));
  const readModeOptions = $derived([
    { value: 'ui', label: t('lens-actions:read_mode_option_ui') },
    { value: 'subtitle', label: t('lens-actions:read_mode_option_subtitle') }
  ]);
  const readModeHelp = $derived(
    [t('lens-actions:read_mode_option_ui_help'), t('lens-actions:read_mode_option_subtitle_help')].join('\n')
  );

  const items = $derived<BarItem[]>([
    addItem(t('lens-actions:add_window'), t('lens-actions:add_window_help'), onadd),
    ...(FIT_TO_SUBTITLES_ENABLED
      ? [
          {
            kind: 'button',
            key: 'fit',
            side: 0,
            group: 0,
            keep: 2,
            icon: ScanText,
            label:
              fit === 'observing'
                ? t('lens-actions:stop_observing_action')
                : fit === 'fitted'
                  ? t('lens-actions:restore_before_reflow')
                  : t('lens-actions:fit_to_subtitles'),
            title:
              fit === 'observing'
                ? t('lens-actions:observing_the_subtitle_area_click_to_stop')
                : fit === 'fitted'
                  ? t('lens-actions:restore_the_position_and_size_from_before')
                  : t('lens-actions:fit_to_subtitles_observes_where_text_appears'),
            pressed: fit === 'observing',
            disabled: pinned,
            run: onfit
          } satisfies BarItem
        ]
      : []),
    {
      kind: 'button',
      key: 'refresh',
      side: 0,
      group: 1,
      keep: 9,
      icon: RefreshCw,
      label: t('lens-actions:recapture'),
      title: t('lens-actions:recapture'),
      help: t('lens-actions:recapture_help'),
      disabled: busy,
      spin: busy,
      run: onrefresh
    },
    {
      kind: 'button',
      key: 'copy',
      side: 0,
      group: 1,
      keep: 3,
      icon: ClipboardCopy,
      label: t('common:copy'),
      title: t('lens-actions:copy_ctrl_c'),
      help: t('lens-actions:copy_help'),
      disabled: !hasText,
      run: oncopy
    },
    {
      kind: 'button',
      key: 'explain',
      side: 0,
      group: 1,
      keep: 1,
      icon: Languages,
      label: t('lens-actions:explain'),
      title: t('lens-actions:explain'),
      help: t('lens-actions:explain_help'),
      disabled: !hasText,
      run: onexplain
    },
    {
      kind: 'button',
      key: 'continuous',
      side: 1,
      group: 2,
      menu: true,
      icon: Radio,
      label: t('common:continuous'),
      title: t('common:continuous'),
      help: t('lens-actions:continuous_help'),
      pressed: continuous,
      toggle: true,
      run: oncontinuous
    },
    {
      kind: 'select',
      key: 'readmode',
      side: 1,
      group: 2,
      menu: true,
      icon: readMode === 'ui' ? AppWindow : Captions,
      label: t('lens-actions:read_mode'),
      help: readModeHelp,
      value: readMode,
      options: readModeOptions,
      widthEm: textEm(readModeOptions.find((o) => o.value === readMode)?.label ?? ''),
      onchange: (v) => onreadmode?.(v as LensReadMode)
    },
    languageItem('language', t('common:target_language'), targetLanguage, onlanguage, {
      side: 1,
      group: 2,
      keep: 6,
      help: t('lens-actions:target_language_help')
    }),
    {
      kind: 'select',
      key: 'display',
      side: 1,
      group: 3,
      menu: true,
      icon: Layers,
      label: t('lens-display:display_mode'),
      help: displayHelp,
      value: display,
      options: displayOptions,
      widthEm: textEm(displayOptions.find((o) => o.value === display)?.label ?? ''),
      onchange: (v) => ondisplay?.(v as DisplayMode)
    },
    {
      kind: 'button',
      key: 'text',
      side: 1,
      group: 3,
      menu: true,
      icon: TextSelect,
      label: t('lens-actions:show_text'),
      title: t('lens-actions:show_text'),
      help: t('lens-actions:show_text_help'),
      pressed: showText,
      toggle: true,
      run: ontext
    },
    originalItem(
      showOriginal,
      onoriginal,
      { side: 1, group: 3, keep: 8, help: t('lens-actions:show_source_help') },
      !hasText
    ),
    speakItem(
      speak,
      t('speech:read_aloud_help_window'),
      () => onspeak?.(),
      { side: 1, group: 3, menu: true }
    ),
    operateItem(operate, operateKey, onoperate, { side: 1, group: 4, keep: 11 }),
    autoHideItem(autoHide, autoHideKey, onautohide, { side: 1, group: 4, menu: true }),
    attachItem(attachedTo, attachOpen, onattach, { side: 1, group: 4, keep: 10 }),
    ...windowItems(maximized, onmaximize, onclose, 4, { pinned, run: onpin }, t('lens-actions:maximize_help'))
  ]);
</script>

<WindowTitleBar
  {items}
  label={t('lens-actions:window_translation_controls')}
  {lead}
  {children}
  {concealed}
  locked={pinned}
  bind:menuOpen
  bind:el
/>
