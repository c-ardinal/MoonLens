/**
 * ウィンドウ翻訳の訳文表示（`overlay.font_family`・`overlay.font_weight`・`overlay.opacity`）。
 * 全ウィンドウの +layout が起動時と設定変更時に `applyWindowText` を呼出し。
 */
import type { Settings } from './ipc';

/**
 * 書体の選択肢。値は設定値、`css` は CSS の font-family。空値は標準書体。
 * 総称（serif 等）の解決先は文書の言語に依存（英語表示では欧文書体＋代替のゴシック体）のため、
 * 日本語書体を明示した上で総称を末尾へ配置。
 */
/**
 * `native`：配信用ウィンドウ（DirectWrite）の書体名。空値は合成側の標準書体。
 */
export const FONT_FAMILIES: { value: string; label: string; css: string; native: string }[] = [
  { value: '', label: 'settings:font_default', css: 'var(--ml-font-plain)', native: '' },
  {
    value: 'sans-serif',
    label: 'settings:font_gothic',
    css: "'Yu Gothic UI', 'Yu Gothic', 'Hiragino Kaku Gothic ProN', 'Noto Sans CJK JP', 'IPAPGothic', sans-serif",
    native: 'Yu Gothic UI'
  },
  {
    value: 'serif',
    label: 'settings:font_mincho',
    css: "'Yu Mincho', 'Hiragino Mincho ProN', 'Noto Serif CJK JP', 'IPAPMincho', serif",
    native: 'Yu Mincho'
  },
  {
    value: 'monospace',
    label: 'settings:font_monospace',
    css: "'BIZ UDGothic', 'MS Gothic', 'Noto Sans Mono CJK JP', 'IPAGothic', monospace",
    native: 'BIZ UDGothic'
  },
  // Windows 標準の日本語書体（固有名のため翻訳対象外）
  { value: 'Meiryo', label: 'Meiryo', css: 'Meiryo, sans-serif', native: 'Meiryo' },
  { value: 'BIZ UDPGothic', label: 'BIZ UDPGothic', css: "'BIZ UDPGothic', sans-serif", native: 'BIZ UDPGothic' },
  { value: 'BIZ UDPMincho', label: 'BIZ UDPMincho', css: "'BIZ UDPMincho', serif", native: 'BIZ UDPMincho' }
];

export type FontWeight = 'source' | 'normal' | 'bold';

export type WindowText = {
  /** CSS font-family. */
  family: string;
  /** 配信用ウィンドウの書体名（空値：標準）。 */
  native: string;
  weight: FontWeight;
  opacity: number;
};

export const DEFAULT_WINDOW_TEXT: WindowText = {
  family: FONT_FAMILIES[0].css,
  native: FONT_FAMILIES[0].native,
  weight: 'source',
  opacity: 1
};

/** 設定値 → 表示値。未知の値・範囲外は標準へ補正。 */
export function windowTextOf(settings: Settings): WindowText {
  const o = settings?.overlay ?? {};
  const font = FONT_FAMILIES.find((f) => f.value === (o.font_family ?? '')) ?? FONT_FAMILIES[0];
  const weight: FontWeight = ['source', 'normal', 'bold'].includes(o.font_weight) ? o.font_weight : 'source';
  const n = Number(o.opacity);
  const opacity = Number.isFinite(n) ? Math.min(1, Math.max(0.3, n)) : 1;
  return { family: font.css, native: font.native, weight, opacity };
}

/** 訳文の太さ（CSS font-weight）。`source` は原文の太字判定へ追従。 */
export function fontWeight(weight: FontWeight, sourceBold: boolean | undefined): number {
  if (weight === 'bold') return 700;
  if (weight === 'normal') return 500;
  return sourceBold ? 700 : 500;
}
