/**
 * What the settings screen shows, in which group, under which label
 * (text keys of `locales/`: the screen passes labels, help texts and
 * titles through `t()` when it renders them). The settings struct (src-tauri/src/settings/schema.rs) holds more
 * fields than this list on purpose: fields the app does not act on yet,
 * cloud / network switches (MoonLens is fully local), and internal state
 * stay in config.toml only, so the screen never offers a switch that does
 * nothing. When a field starts doing something, add it here.
 */

import { compactAppGlossaries } from './app-glossary';
import { EXTENSIONS_ENABLED } from './extensions';
import { compactGlossary } from './glossary';
import { LANGUAGES, SOURCE_LANGUAGES } from './lens-overlay';
import { LOCALES, t } from './i18n';
import { FONT_FAMILIES } from './window-text';
import type { SettingValue, Settings } from './ipc';

export type Option = { value: string; label: string };

export type Field =
  | { kind: 'toggle'; path: string; label: string; help?: string }
  | { kind: 'select'; path: string; label: string; help?: string; options: Option[] }
  | {
      kind: 'number';
      path: string;
      label: string;
      help?: string;
      min: number;
      max: number;
      step: number;
      unit?: string;
      /** Render as a slider with the value next to it. */
      slider?: boolean;
      /** Shown instead of the number when the value is 0 (e.g. 無期限). */
      zeroLabel?: string;
      /** A 0–1 value shown as a percentage. */
      percent?: boolean;
    }
  | { kind: 'color'; path: string; label: string; help?: string }
  | { kind: 'hotkey'; path: string; label: string; help?: string }
  /** Mouse button / double tap / gamepad combination (TriggerInput). */
  | { kind: 'trigger'; path: string; label: string; help?: string }
  /** Installed voice for read-aloud, with a preview (rendered by VoiceSelect). */
  | { kind: 'voice'; path: string; label: string; help?: string }
  /** Editable term list (rendered by GlossaryEditor). */
  | { kind: 'glossary'; path: string; label: string; help?: string }
  /** Editable list of phrases (rendered by PhraseList). */
  | { kind: 'phrases'; path: string; label: string; help?: string; placeholder?: string }
  /** Glossaries of single applications (rendered by AppGlossaries). */
  | { kind: 'app-glossaries'; path: string; label: string; help?: string }
  /** Recording device for the microphone source (rendered by MicrophoneSelect). */
  | { kind: 'microphone'; path: string; label: string; help?: string }
  /** ffmpeg executable chosen by the user (rendered by FfmpegPathInput). */
  | { kind: 'ffmpeg'; path: string; label: string; help?: string };

export type Section =
  | { id: string; title: string; description?: string; fields: Field[] }
  /** A section rendered by a dedicated component. */
  | { id: string; title: string; description?: string; component: SectionComponent };

export type SectionComponent =
  | 'llm-translate'
  | 'llm-assist'
  | 'ocr'
  | 'asr'
  | 'align'
  | 'data'
  | 'plugins'
  | 'layout-sets'
  | 'loaded-models'
  | 'diagnostics';

/**
 * 大分類（左の一覧）。各分類は SECTIONS の小分類（右枠上部のタブ）を束ねる。
 * 小分類が 1 個の分類はタブ非表示。
 */
/** secret：通常は非表示（検索語 {@link DEVELOPER_WORD} の完全一致時のみ表示）。 */
export type Group = { id: string; title: string; sections: string[]; secret?: boolean };

/** 翻訳言語の選択肢：言語名の自称（表示言語の選択肢と同様、`t()` を素通り）。 */
const LANGUAGE_OPTIONS: Option[] = LANGUAGES.map((l) => ({ value: l.code, label: l.name }));
const SOURCE_LANGUAGE_OPTIONS: Option[] = SOURCE_LANGUAGES.map((l) => ({ value: l.code, label: l.name }));

/** ショートカットの各操作。追加操作（`triggers.*`）も同一の操作を対象とする。 */
const HOTKEY_FIELDS: Extract<Field, { kind: 'hotkey' }>[] = [
      {
        kind: 'hotkey',
        path: 'hotkeys.capture_region',
        label: 'common:window_translation',
        help: 'settings:adds_a_translation_window_at_the_pointer'
      },
      {
        kind: 'hotkey',
        path: 'hotkeys.toggle_pin_overlay',
        label: 'settings:window_translation_open_close_all',
        help: 'settings:no_window_open_opens_one_windows_open'
      },
      {
        kind: 'hotkey',
        path: 'hotkeys.toggle_window_operate',
        label: 'settings:window_translation_click_through_interact',
        help: 'settings:switches_every_window_click_through_clicks'
      },
      {
        kind: 'hotkey',
        path: 'hotkeys.toggle_window_pause',
        label: 'common:window_translation_pause_resume',
        help: 'settings:stops_reading_and_translation_in_all_windows'
      },
      {
        kind: 'hotkey',
        path: 'hotkeys.hold_window_original',
        label: 'settings:window_translation_show_source_while_held',
        help: 'settings:hides_translations_in_all_windows_and_shows'
      },
      { kind: 'hotkey', path: 'hotkeys.toggle_subtitle', label: 'common:audio_translation_start_stop' },
      {
        kind: 'hotkey',
        path: 'hotkeys.toggle_subtitle_operate',
        label: 'settings:audio_translation_click_through_interact',
        help: 'settings:switches_every_audio_translation_window_click_through'
      },
      {
        kind: 'hotkey',
        path: 'hotkeys.toggle_auto_hide_title_bar',
        label: 'settings:auto_hide_title_bar_on_off',
        help: 'settings:switches_every_translation_window'
      },
      { kind: 'hotkey', path: 'hotkeys.open_command_palette', label: 'settings:command_palette' },
      { kind: 'hotkey', path: 'hotkeys.open_history', label: 'settings:open_history' }
    ];

const ALL_SECTIONS: Section[] = [
  {
    id: 'translation',
    title: 'settings:general',
    description: 'settings:settings_shared_by_window_and_audio',
    fields: [
      {
        kind: 'select',
        path: 'subtitle.target_language',
        label: 'common:target_language',
        help: 'settings:shared_by_window_and_audio_translation_the',
        options: LANGUAGE_OPTIONS
      },
      {
        kind: 'select',
        path: 'translation.style',
        label: 'settings:style',
        help: 'settings:applies_only_when_translating_into_japanese',
        options: [
          { value: 'auto', label: 'settings:auto' },
          { value: 'polite', label: 'settings:polite_desu_masu' },
          { value: 'plain', label: 'settings:plain_da_de_aru' }
        ]
      }
    ]
  },
  {
    id: 'glossary',
    title: 'settings:glossary',
    description: 'settings:pins_terms_in_the_source_to_the',
    fields: [
      {
        kind: 'glossary',
        path: 'translation.glossary',
        label: 'settings:glossary',
        help: 'settings:pins_terms_in_the_source_to_the'
      },
      {
        kind: 'app-glossaries',
        path: 'translation.app_glossaries',
        label: 'settings:app_glossaries',
        help: 'settings:app_glossaries_help'
      }
    ]
  },
  {
    id: 'layout-sets',
    title: 'settings:layout_sets',
    description: 'settings:layout_sets_description',
    component: 'layout-sets'
  },
  {
    id: 'models',
    title: 'common:translation',
    description: 'settings:translation_model_recommended_plamo_3',
    component: 'llm-translate'
  },
  {
    id: 'model-assist',
    title: 'common:explain_summarize',
    description: 'settings:model_for_explanations_and_summaries',
    component: 'llm-assist'
  },
  {
    id: 'model-ocr',
    title: 'common:text_recognition',
    description: 'settings:model_for_reading_on_screen_text_ocr',
    component: 'ocr'
  },
  {
    id: 'model-asr',
    title: 'common:speech_recognition',
    description: 'settings:speech_recognition_model_for_audio',
    component: 'asr'
  },
  {
    id: 'model-align',
    title: 'settings:phrase_links',
    description: 'settings:phrase_links_description',
    component: 'align'
  },
  {
    id: 'hotkeys',
    title: 'settings:shortcuts',
    description: 'settings:global_shortcuts_that_work_in_every_app',
    fields: HOTKEY_FIELDS
  },
  {
    id: 'triggers',
    title: 'settings:extra_triggers',
    description: 'settings:mouse_button_double_tap_or_gamepad_per_action',
    fields: HOTKEY_FIELDS.map((f) => ({
      kind: 'trigger' as const,
      path: f.path.replace('hotkeys.', 'triggers.'),
      label: f.label
    }))
  },
  {
    id: 'subtitle',
    title: 'settings:general',
    description: 'common:subtitles_for_system_audio_translated_live',
    fields: [
      {
        kind: 'select',
        path: 'subtitle.source_language',
        label: 'settings:spoken_language',
        options: [{ value: 'auto', label: 'common:detect' }, ...SOURCE_LANGUAGE_OPTIONS]
      },
      {
        kind: 'microphone',
        path: 'subtitle.microphone',
        label: 'settings:recording_device',
        help: 'settings:recording_device_help'
      },
      {
        kind: 'select',
        path: 'subtitle.conversation_language',
        label: 'settings:conversation_partner_language',
        help: 'settings:face_to_face_conversation_translates_both_ways',
        options: SOURCE_LANGUAGE_OPTIONS
      }
    ]
  },
  {
    id: 'subtitle-display',
    title: 'settings:subtitle_display',
    description: 'settings:subtitle_display_description',
    fields: [
      {
        kind: 'toggle',
        path: 'subtitle.show_original',
        label: 'common:show_source',
        help: 'settings:shows_the_source_above_the_translation'
      },
      {
        kind: 'number',
        path: 'subtitle.font_size_px',
        label: 'settings:text_size',
        min: 14,
        max: 48,
        step: 1,
        unit: 'px',
        slider: true
      }
    ]
  },
  {
    id: 'subtitle-recognition',
    title: 'settings:speech_recognition',
    description: 'settings:speech_recognition_description',
    fields: [
      {
        kind: 'number',
        path: 'subtitle.chunk_seconds',
        label: 'settings:chunk_length',
        help: 'settings:short_lower_delay_long_more_context_and',
        min: 1,
        max: 10,
        step: 0.5,
        unit: 'settings:s',
        slider: true
      },
      {
        kind: 'number',
        path: 'subtitle.overlap_seconds',
        label: 'settings:overlap',
        help: 'settings:prevents_words_from_being_lost_at_chunk',
        min: 0,
        max: 2,
        step: 0.1,
        unit: 'settings:s',
        slider: true
      },
      {
        kind: 'toggle',
        path: 'subtitle.block_stock_phrases',
        label: 'settings:block_stock_misrecognitions',
        help: 'settings:removes_stock_phrases_that_speech'
      },
      {
        kind: 'phrases',
        path: 'subtitle.blocked_phrases',
        label: 'settings:blocked_phrases_additions',
        help: 'settings:additions_to_the_bundled_list_blocks_on',
        placeholder: 'settings:e_g_thank_you'
      }
    ]
  },
  {
    id: 'subtitle-correction',
    title: 'settings:translation_correction',
    description: 'settings:translation_correction_description',
    fields: [
      {
        kind: 'toggle',
        path: 'subtitle.realtime_correction',
        label: 'settings:real_time_correction',
        help: 'settings:when_a_sentence_is_fully_recognized'
      },
      {
        kind: 'toggle',
        path: 'subtitle.batch_correction',
        label: 'settings:batch_correction',
        help: 'settings:retranslates_uncorrected_sentences_in_one'
      }
    ]
  },
  {
    id: 'subtitle-file',
    title: 'settings:subtitle_burn',
    description: 'settings:subtitle_burn_description',
    fields: [
      {
        kind: 'ffmpeg',
        path: 'subtitle.ffmpeg_path',
        label: 'settings:ffmpeg_path',
        help: 'settings:ffmpeg_path_help'
      }
    ]
  },
  {
    id: 'pin',
    title: 'common:continuous',
    description: 'settings:continuous_mode_of_window_translation',
    fields: [
      {
        kind: 'number',
        path: 'performance.scan_margin_px',
        label: 'settings:scan_margin',
        help: 'settings:extra_width_read_outside_the_window_frame',
        min: 0,
        max: 128,
        step: 4,
        unit: 'px',
        zeroLabel: 'settings:off',
        slider: true
      },
      {
        kind: 'toggle',
        path: 'performance.read_app_text',
        label: 'settings:read_app_text',
        help: 'settings:read_app_text_help'
      },
      {
        kind: 'number',
        path: 'performance.region_watcher_poll_ms',
        label: 'settings:check_interval',
        help: 'settings:how_often_the_screen_is_checked_for',
        min: 100,
        max: 2000,
        step: 50,
        unit: 'settings:ms',
        slider: true
      },
      {
        kind: 'toggle',
        path: 'overlay.show_in_screenshots',
        label: 'settings:show_in_captures',
        help: 'settings:show_translation_windows_in_screenshots_and'
      }
    ]
  },
  {
    id: 'window-text',
    title: 'settings:translation_display',
    description: 'settings:translation_display_description',
    fields: [
      {
        kind: 'select',
        path: 'overlay.font_family',
        label: 'settings:typeface',
        options: FONT_FAMILIES.map((f) => ({ value: f.value, label: f.label }))
      },
      {
        kind: 'select',
        path: 'overlay.font_weight',
        label: 'settings:font_weight',
        options: [
          { value: 'source', label: 'settings:font_weight_source' },
          { value: 'normal', label: 'settings:font_weight_normal' },
          { value: 'bold', label: 'settings:font_weight_bold' }
        ]
      },
      {
        kind: 'number',
        path: 'overlay.opacity',
        label: 'settings:opacity',
        min: 0.3,
        max: 1,
        step: 0.05,
        percent: true,
        slider: true
      }
    ]
  },
  {
    id: 'speech',
    title: 'speech:read_aloud',
    description: 'speech:section_description',
    fields: [
      { kind: 'voice', path: 'speech.voice', label: 'speech:voice', help: 'speech:voice_help' },
      {
        kind: 'number',
        path: 'speech.rate',
        label: 'speech:rate',
        help: 'speech:rate_help',
        min: 0.5,
        max: 2,
        step: 0.1,
        unit: 'speech:times',
        slider: true
      },
      {
        kind: 'number',
        path: 'speech.volume_percent',
        label: 'speech:volume',
        min: 0,
        max: 100,
        step: 5,
        unit: '%',
        slider: true
      }
    ]
  },
  {
    id: 'clipboard',
    title: 'settings:auto_copy',
    description: 'settings:copies_translation_and_recognition_results',
    fields: [
      { kind: 'toggle', path: 'clipboard.auto_copy_translation', label: 'common:translated_text' },
      {
        kind: 'toggle',
        path: 'clipboard.auto_copy_source',
        label: 'common:source',
        help: 'settings:when_both_are_on_the_translation_is'
      },
      { kind: 'toggle', path: 'clipboard.auto_copy_qr', label: 'settings:qr_code_content' },
      { kind: 'toggle', path: 'clipboard.auto_copy_transcript', label: 'settings:audio_translation_transcript' }
    ]
  },
  {
    id: 'history',
    title: 'common:history',
    description: 'settings:history_is_stored_on_this_pc_only',
    fields: [
      { kind: 'toggle', path: 'storage.keep_history', label: 'settings:save_history' },
      {
        kind: 'number',
        path: 'storage.retention_days',
        label: 'settings:retention',
        help: 'settings:older_items_are_deleted_automatically_0_keep',
        min: 0,
        max: 3650,
        step: 1,
        unit: 'settings:days',
        zeroLabel: 'settings:forever'
      },
      {
        kind: 'number',
        path: 'storage.max_entries',
        label: 'settings:maximum_items',
        help: 'settings:beyond_this_the_oldest_items_are_deleted',
        min: 0,
        max: 1000000,
        step: 100,
        unit: 'settings:items',
        zeroLabel: 'settings:unlimited'
      }
    ]
  },
  {
    id: 'appearance',
    title: 'settings:language_format',
    description: 'settings:language_format_description',
    fields: [
      {
        kind: 'select',
        path: 'appearance.ui_language',
        label: 'settings:display_language',
        help: 'settings:language_of_all_windows_notifications_and',
        options: [
          { value: 'auto', label: 'settings:auto_os_language' },
          ...LOCALES.map((l) => ({ value: l.code, label: l.name }))
        ]
      },
      {
        kind: 'select',
        path: 'appearance.date_format',
        label: 'settings:date_format',
        help: 'settings:date_format_help',
        options: [
          { value: 'ymd_slash', label: 'settings:date_format_ymd_slash' },
          { value: 'ymd_dash', label: 'settings:date_format_ymd_dash' },
          { value: 'mdy', label: 'settings:date_format_mdy' },
          { value: 'dmy', label: 'settings:date_format_dmy' }
        ]
      }
    ]
  },
  {
    id: 'appearance-main',
    title: 'settings:main_window',
    description: 'settings:main_window_appearance_description',
    fields: [
      {
        kind: 'select',
        path: 'appearance.theme',
        label: 'settings:theme',
        help: 'settings:main_window_colors_system_setting_follows',
        options: [
          { value: 'system', label: 'settings:system_setting' },
          { value: 'light', label: 'settings:light' },
          { value: 'dark', label: 'settings:dark' }
        ]
      },
      {
        kind: 'select',
        path: 'appearance.text_size',
        label: 'settings:text_size',
        help: 'settings:text_size_of_the_history_settings_and',
        options: [
          { value: 'xsmall', label: 'settings:smallest_16px' },
          { value: 'small', label: 'settings:small_20px' },
          { value: 'medium', label: 'settings:medium_24px' },
          { value: 'large', label: 'settings:large_28px' },
          { value: 'xlarge', label: 'settings:largest_32px' }
        ]
      },
      {
        kind: 'select',
        path: 'appearance.density',
        label: 'settings:density',
        help: 'settings:row_and_section_spacing_in_settings_and',
        options: [
          { value: 'compact', label: 'settings:compact' },
          { value: 'normal', label: 'settings:normal' },
          { value: 'comfortable', label: 'settings:comfortable' }
        ]
      },
      {
        kind: 'color',
        path: 'appearance.accent',
        label: 'settings:accent_color',
        help: 'settings:base_color_of_the_main_window_hue'
      },
      {
        kind: 'toggle',
        path: 'appearance.reduced_motion',
        label: 'settings:reduce_motion',
        help: 'settings:turns_animations_off'
      }
    ]
  },
  {
    id: 'appearance-window',
    title: 'settings:translation_windows',
    description: 'settings:translation_windows_appearance_description',
    fields: [
      {
        kind: 'toggle',
        path: 'appearance.auto_hide_title_bar',
        label: 'settings:auto_hide_title_bar',
        help: 'settings:auto_hide_title_bar_help'
      },
      {
        kind: 'number',
        path: 'appearance.auto_hide_delay_s',
        label: 'settings:auto_hide_delay',
        min: 1,
        max: 10,
        step: 0.5,
        unit: 'settings:s',
        slider: true
      }
    ]
  },
  {
    id: 'performance',
    title: 'settings:gpu_memory',
    description: 'settings:gpu_memory_description',
    fields: [
      {
        kind: 'toggle',
        path: 'performance.use_gpu_if_available',
        label: 'settings:use_gpu',
        help: 'settings:speeds_up_translation_with_an_available_gpu'
      },
      {
        kind: 'number',
        path: 'performance.model_idle_unload_minutes',
        label: 'settings:model_idle_unload',
        help: 'settings:model_idle_unload_help',
        min: 0,
        max: 240,
        step: 1,
        unit: 'settings:min',
        zeroLabel: 'settings:off'
      }
    ]
  },
  {
    id: 'performance-translation',
    title: 'settings:translation_processing',
    description: 'settings:translation_speed_and_load',
    fields: [
      {
        kind: 'number',
        path: 'performance.max_concurrent_tasks',
        label: 'settings:parallel_translations',
        help: 'settings:concurrent_per_paragraph_requests_when_an',
        min: 1,
        max: 8,
        step: 1,
        slider: true
      },
      {
        kind: 'toggle',
        path: 'storage.keep_translation_cache',
        label: 'settings:save_translation_cache',
        help: 'settings:shows_the_saved_translation_at_once_when'
      }
    ]
  },
  {
    id: 'startup',
    title: 'settings:startup',
    description: 'settings:behavior_at_os_sign_in',
    fields: [
      {
        kind: 'toggle',
        path: 'startup.launch_at_login',
        label: 'settings:launch_at_login',
        help: 'settings:starts_in_the_notification_area_when_you'
      }
    ]
  },
  {
    id: 'plugins',
    title: 'common:extensions',
    description: 'settings:add_and_enable_extensions_and_review_their',
    component: 'plugins'
  },
  {
    id: 'data',
    title: 'settings:data',
    description: 'settings:storage_locations_and_sizes_to_remove',
    component: 'data'
  },
  {
    id: 'developer',
    title: 'settings:general',
    description: 'settings:developer_description',
    fields: [
      {
        kind: 'toggle',
        path: 'developer.enabled',
        label: 'settings:developer_features',
        help: 'settings:developer_features_help'
      },
      {
        kind: 'toggle',
        path: 'developer.ocr_boxes',
        label: 'settings:ocr_boxes',
        help: 'settings:ocr_boxes_help'
      },
      {
        kind: 'select',
        path: 'developer.log_level',
        label: 'settings:log_level',
        help: 'settings:change_only_when_investigating_a_problem',
        options: [
          { value: 'error', label: 'settings:error' },
          { value: 'warn', label: 'settings:warning' },
          { value: 'info', label: 'settings:normal' },
          { value: 'debug', label: 'settings:advanced' },
          { value: 'trace', label: 'settings:trace' }
        ]
      }
    ]
  },
  {
    id: 'developer-models',
    title: 'loaded-models:loaded_models',
    description: 'loaded-models:loaded_models_description',
    component: 'loaded-models'
  },
  {
    id: 'developer-diagnostics',
    title: 'settings:diagnostics',
    description: 'settings:diagnostics_description',
    component: 'diagnostics'
  }
];

const ALL_GROUPS: Group[] = [
  { id: 'translation', title: 'common:translation', sections: ['translation', 'glossary', 'layout-sets', 'pin', 'window-text'] },
  {
    id: 'subtitle',
    title: 'settings:audio_group',
    sections: ['subtitle', 'subtitle-display', 'subtitle-recognition', 'subtitle-correction', 'subtitle-file', 'speech']
  },
  { id: 'models', title: 'common:models', sections: ['models', 'model-assist', 'model-ocr', 'model-asr', 'model-align'] },
  { id: 'output', title: 'settings:history_copy', sections: ['history', 'clipboard'] },
  { id: 'hotkeys', title: 'settings:shortcuts', sections: ['hotkeys', 'triggers'] },
  { id: 'plugins', title: 'settings:extensions', sections: ['plugins'] },
  { id: 'appearance', title: 'settings:appearance', sections: ['appearance', 'appearance-main', 'appearance-window'] },
  { id: 'performance', title: 'settings:performance', sections: ['performance', 'performance-translation'] },
  { id: 'system', title: 'settings:system', sections: ['startup', 'data'] },
  { id: 'developer', title: 'settings:developer', sections: ['developer', 'developer-models', 'developer-diagnostics'], secret: true }
];

/** 開発者設定の表示条件：検索欄の完全一致（大文字・小文字、記号、前後の空白も区別）。 */
export const DEVELOPER_WORD = 'Shub-Niggurath';

/**
 * 検索欄の入力から表示範囲を決定。
 * 完全一致時：絞込みなし（未入力時と同一の全項目）＋非表示の大分類。それ以外：通常の部分一致検索。
 */
export function searchScope(query: string): { filter: string; secret: boolean } {
  return query === DEVELOPER_WORD ? { filter: '', secret: true } : { filter: query, secret: false };
}

/** 非表示の大分類（secret）に属する小分類。 */
export function isSecretSection(sectionId: string): boolean {
  return GROUPS.some((g) => g.secret && g.sections.includes(sectionId));
}

/** 無効中の機能の小分類・大分類を除外（EXTENSIONS_ENABLED）。 */
const HIDDEN_SECTIONS = new Set(EXTENSIONS_ENABLED ? [] : ['plugins']);

export const SECTIONS: Section[] = ALL_SECTIONS.filter((s) => !HIDDEN_SECTIONS.has(s.id));

export const GROUPS: Group[] = ALL_GROUPS.map((g) => ({
  ...g,
  sections: g.sections.filter((id) => !HIDDEN_SECTIONS.has(id))
})).filter((g) => g.sections.length > 0);

/** 小分類の所属する大分類。 */
export function groupOf(sectionId: string): Group | undefined {
  return GROUPS.find((g) => g.sections.includes(sectionId));
}

/* ------------------------------ value helpers ----------------------------- */

export function getPath(obj: SettingValue, path: string): SettingValue {
  return path.split('.').reduce((o, k) => (o == null ? undefined : o[k]), obj);
}

/** Immutable set: returns a copy of `obj` with `path` replaced. */
export function setPath(obj: SettingValue, path: string, value: SettingValue): SettingValue {
  const [head, ...rest] = path.split('.');
  const base = obj ?? {};
  return {
    ...base,
    [head]: rest.length === 0 ? value : setPath(base[head], rest.join('.'), value)
  };
}

/** Every field path shown on the screen. */
export function allFields(): Field[] {
  return SECTIONS.flatMap((s) => ('fields' in s ? s.fields : []));
}

/** Case-insensitive match on label, help text and section title. */
export function fieldMatches(field: Field, section: Section, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  const group = groupOf(section.id)?.title ?? '';
  // 原文と表示言語の訳文の双方を検索対象へ
  const words = [field.label, field.help ?? '', section.title, group];
  const hay = [...words, ...words.map((w) => t(w)), field.path].join(' ').toLowerCase();
  return q.split(/\s+/).every((t) => hay.includes(t));
}

// f32 values come back as 0.10000000149011612: not a change.
const sameValue = (a: SettingValue, b: SettingValue) =>
  typeof a === 'number' && typeof b === 'number'
    ? Math.abs(a - b) < 1e-6
    : JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

/** Paths whose value differs between two settings objects. */
export function changedPaths(a: Settings | null, b: Settings | null): string[] {
  return allFields()
    .map((f) => f.path)
    .filter((p) => !sameValue(getPath(a, p), getPath(b, p)));
}

/**
 * 即時保存の対象：編集中の値から保存不可の値を除外した設定。
 * 重複に関与する変更済ショートカットは保存済の値を維持、用語集の空行は除去。
 * 復元後の値と新規に重複する変更も同様に除外（保存結果に重複を残さない）。
 */
export function savable<T extends Settings>(saved: T, draft: T): T {
  let next = draft;
  for (;;) {
    const held = duplicateHotkeys(next).filter((p) => !sameValue(getPath(next, p), getPath(saved, p)));
    if (held.length === 0) break;
    for (const p of held) next = setPath(next, p, getPath(saved, p));
  }
  next = setPath(next, 'translation.glossary', compactGlossary(getPath(next, 'translation.glossary')));
  // 遮断文の空行も保存対象外（設定に項目の存在する場合のみ）。
  const phrases = getPath(next, 'subtitle.blocked_phrases');
  if (Array.isArray(phrases)) {
    next = setPath(next, 'subtitle.blocked_phrases', phrases.filter((p: string) => p.trim() !== ''));
  }
  // 旧版の設定（項目なし）は項目を追加しない
  const apps = getPath(next, 'translation.app_glossaries');
  return apps == null ? next : setPath(next, 'translation.app_glossaries', compactAppGlossaries(apps));
}

/** 保存対象外のショートカット（重複の解消まで保存済の値を維持する項目）。 */
export function heldHotkeys(saved: Settings, draft: Settings): string[] {
  const next = savable(saved, draft);
  return allFields()
    .filter((f) => (f.kind === 'hotkey' || f.kind === 'trigger') && !sameValue(getPath(next, f.path), getPath(draft, f.path)))
    .map((f) => f.path);
}

/** 連続入力の項目（スライダー・色・用語集）：保存までの待機時間（ミリ秒）。 */
export function saveDelay(path: string): number {
  const f = allFields().find((x) => x.path === path);
  if (f?.kind === 'glossary' || f?.kind === 'phrases' || f?.kind === 'app-glossaries') return 600;
  return f?.kind === 'color' || (f?.kind === 'number' && f.slider) ? 300 : 0;
}

/**
 * Hotkey fields that share a shortcut with another one. Only one of them
 * could be registered, so the screen refuses to save such a set. Extra
 * triggers are held to the same rule: one input, one action.
 * Returns the paths involved (empty when all are distinct).
 */
export function duplicateHotkeys(settings: Settings): string[] {
  const seen = new Map<string, string[]>();
  for (const f of allFields()) {
    if (f.kind !== 'hotkey' && f.kind !== 'trigger') continue;
    const v = String(getPath(settings, f.path) ?? '')
      .trim()
      .toLowerCase();
    if (!v) continue;
    if (f.kind === 'trigger') {
      // 追加操作：バックエンドの正規形を保存するため、文字列比較で十分
      seen.set(`trigger ${v}`, [...(seen.get(`trigger ${v}`) ?? []), f.path]);
      continue;
    }
    const norm = v.split('+').map((k) => (k === 'cmdorctrl' ? 'commandorcontrol' : k));
    const key = [...norm.slice(0, -1).sort(), norm[norm.length - 1]].join('+');
    seen.set(key, [...(seen.get(key) ?? []), f.path]);
  }
  return [...seen.values()].filter((p) => p.length > 1).flat();
}

/** The schema's default for a field (from the section's `default` block). */
export function schemaDefault(schema: Settings | null, path: string): SettingValue {
  const [head, ...rest] = path.split('.');
  const section = schema?.properties?.[head];
  return rest.length ? getPath(section?.default, rest.join('.')) : section?.default;
}
