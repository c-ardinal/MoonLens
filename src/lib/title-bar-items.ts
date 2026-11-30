/**
 * 翻訳ウィンドウ（ウィンドウ翻訳・音声翻訳）共通のタイトルバー項目。描画：`WindowTitleBar.svelte`、
 * 配置の決定：`title-bar.ts`。両ウィンドウ共通の機能（追加・原文・読上・操作透過・自動非表示・吸着・
 * 位置固定・最大化・閉じる）は
 * 本ファイルの生成関数で同一の表示・文言とする。
 */
import type { Icon as LucideIcon } from 'lucide-svelte';
import {
  Eye,
  EyeOff,
  Languages,
  Magnet,
  Maximize2,
  Minimize2,
  MousePointerBan,
  MousePointerClick,
  PanelTop,
  PanelTopDashed,
  Pin,
  PinOff,
  Plus,
  Volume2,
  VolumeX,
  X
} from 'lucide-svelte';
import { t, textEm } from '$lib/i18n';
import { LANGUAGES, languageLabel } from '$lib/lens-overlay';

/** 常時表示（縦メニューへ収納しない）の保持順位。 */
export const ALWAYS = Number.POSITIVE_INFINITY;

export type Icon = typeof LucideIcon;

interface Placement {
  key: string;
  /** 0：左側（操作）、1：右側（設定・ウィンドウ操作）。 */
  side: 0 | 1;
  /** 分類（同一側の中で表示順に昇順、境界へ区切り線）。 */
  group: number;
  /** 保持順位（小さい順に縦メニューへ収納）。省略時は常時表示。 */
  keep?: number;
  /** 常用以外：最初から縦メニュー内へ名称付きで配置。 */
  menu?: boolean;
}

/** ボタン。`text` 付きは名称を併記（音源選択など）。 */
export interface BarButton extends Placement {
  kind: 'button';
  icon: Icon;
  /** 縦メニューでの名称。 */
  label: string;
  title: string;
  /** タイトルバー上の併記文字（省略時はアイコンのみ）。 */
  text?: string;
  /** 押下で一覧を表示（併記文字の右へ ▼）。 */
  popup?: boolean;
  pressed?: boolean;
  /** ON/OFF の切替（縦メニュー内では名称の右端へスイッチを表示）。 */
  toggle?: boolean;
  disabled?: boolean;
  spin?: boolean;
  run: () => void;
}

/** 選択欄（翻訳先言語など）。 */
export interface BarSelect extends Placement {
  kind: 'select';
  icon: Icon;
  label: string;
  value: string;
  options: { value: string; label: string }[];
  /** 選択中の項目の表示幅（em）。 */
  widthEm: number;
  /** タイトルバー上で選択欄の左へ添える記号（対面会話の言語間の ⇄ など）。 */
  prefix?: Icon;
  onchange: (value: string) => void;
}

/** 縦メニューのボタン（収納項目がある場合のみ表示）。 */
export interface BarMore extends Placement {
  kind: 'more';
}

export type BarItem = BarButton | BarSelect | BarMore;

/** ウィンドウ追加（縦メニューの先頭）。 */
export const addItem = (title: string, run: () => void): BarButton => ({
  kind: 'button',
  key: 'add',
  side: 0,
  group: 0,
  menu: true,
  icon: Plus,
  label: title,
  title,
  run
});

/** 原文表示の切替。 */
export const originalItem = (
  on: boolean,
  run: () => void,
  place: Omit<Placement, 'key'>,
  disabled = false
): BarButton => ({
  kind: 'button',
  key: 'original',
  ...place,
  icon: on ? Eye : EyeOff,
  label: t('common:show_source'),
  title: t('lens-actions:toggle_source_translation'),
  pressed: on,
  toggle: true,
  disabled,
  run
});

/** 読上の切替。`title` はウィンドウ種別の説明。 */
export const speakItem = (
  on: boolean,
  title: string,
  run: () => void,
  place: Omit<Placement, 'key'>,
  disabled = false
): BarButton => ({
  kind: 'button',
  key: 'speak',
  ...place,
  icon: on ? Volume2 : VolumeX,
  label: t('speech:read_aloud'),
  title,
  pressed: on,
  toggle: true,
  disabled,
  run
});

/** 操作透過（操作モード・透過モード）の切替。 */
export const operateItem = (on: boolean, key: string, run: () => void, place: Omit<Placement, 'key'>): BarButton => ({
  kind: 'button',
  key: 'operate',
  ...place,
  icon: on ? MousePointerClick : MousePointerBan,
  label: t('lens-actions:interact_mode'),
  title:
    (on
      ? t('lens-actions:interact_mode_select_and_copy_translations')
      : t('lens-actions:click_through_mode_clicks_pass_to_what')) + (key ? ` (${key})` : ''),
  pressed: on,
  toggle: true,
  run
});

/** タイトルバー自動非表示の切替（全ウィンドウ共通の設定、ホットキー・トレイと同一）。 */
export const autoHideItem = (
  on: boolean,
  key: string,
  run: () => void,
  place: Omit<Placement, 'key'>
): BarButton => ({
  kind: 'button',
  key: 'auto_hide',
  ...place,
  icon: on ? PanelTopDashed : PanelTop,
  label: t('settings:auto_hide_title_bar'),
  title: t('settings:auto_hide_title_bar') + (key ? ` (${key})` : ''),
  pressed: on,
  toggle: true,
  run
});

/** 吸着メニューの開閉。`attachedTo`：吸着先の名称（空文字：吸着なし）。 */
export const attachItem = (
  attachedTo: string,
  open: boolean,
  run: () => void,
  place: Omit<Placement, 'key'>
): BarButton => ({
  kind: 'button',
  key: 'attach',
  ...place,
  icon: Magnet,
  label: t('common:attach'),
  title: attachedTo
    ? t('lens-actions:attached_name_follows_moves_and_resizes', { name: attachedTo })
    : t('lens-actions:attach_follow_another_apps_window'),
  pressed: !!attachedTo || open,
  run
});

/** ピン留めの切替。最大化中は不可。 */
export const pinItem = (
  pinned: boolean,
  run: () => void,
  place: Omit<Placement, 'key'>,
  disabled = false
): BarButton => ({
  kind: 'button',
  key: 'pin',
  ...place,
  icon: pinned ? Pin : PinOff,
  label: pinned ? t('lens-actions:unpin') : t('lens-actions:pin'),
  title: pinned ? t('lens-actions:unpin') : t('lens-actions:pin_at_the_current_position'),
  pressed: pinned,
  disabled,
  run
});

/**
 * 縦メニュー・位置固定・最大化・閉じる（右端、常時表示）。`group`：設定群の最終分類。
 * 位置固定中は最大化、最大化中は位置固定が不可。
 */
export const windowItems = (
  maximized: boolean,
  onmaximize: () => void,
  onclose: () => void,
  group: number,
  pin: { pinned: boolean; run: () => void }
): BarItem[] => [
  { kind: 'more', key: 'more', side: 1, group },
  pinItem(pin.pinned, pin.run, { side: 1, group: group + 1 }, maximized),
  {
    kind: 'button',
    key: 'maximize',
    side: 1,
    group: group + 1,
    icon: maximized ? Minimize2 : Maximize2,
    label: maximized ? t('lens-actions:restore_size') : t('common:maximize'),
    title: maximized ? t('lens-actions:restore_size') : t('common:maximize'),
    disabled: pin.pinned,
    run: onmaximize
  },
  {
    kind: 'button',
    key: 'close',
    side: 1,
    group: group + 1,
    icon: X,
    label: t('lens-actions:close_esc'),
    title: t('lens-actions:close_esc'),
    run: onclose
  }
];

/** 言語の選択欄。`options` 省略時は翻訳先言語の一覧（未知の値は先頭へ追加）。 */
export function languageItem(
  key: string,
  label: string,
  value: string,
  onchange: (code: string) => void,
  place: Omit<Placement, 'key'>,
  options?: { value: string; label: string }[],
  prefix?: Icon
): BarSelect {
  const list =
    options ??
    [
      ...(LANGUAGES.some((l) => l.code === value) ? [] : [{ value, label: languageLabel(value) }]),
      ...LANGUAGES.map((l) => ({ value: l.code, label: t(l.label) }))
    ];
  const shown = list.find((o) => o.value === value)?.label ?? languageLabel(value);
  return { kind: 'select', key, ...place, icon: Languages, label, value, options: list, widthEm: textEm(shown), onchange, prefix };
}
