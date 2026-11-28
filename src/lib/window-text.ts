/**
 * ウィンドウ翻訳の訳文表示（`overlay.font_family`・`overlay.font_weight`・`overlay.opacity`）。
 * 全ウィンドウの +layout が起動時と設定変更時に `applyWindowText` を呼出し。
 */

/**
 * 書体の選択肢。値は設定値、`css` は CSS の font-family。空値は標準書体。
 * 総称（serif 等）の解決先は文書の言語に依存（英語表示では欧文書体＋代替のゴシック体）のため、
 * 日本語書体を明示した上で総称を末尾へ配置。
 */
export const FONT_FAMILIES: { value: string; label: string; css: string }[] = [
  { value: '', label: 'settings:font_default', css: 'var(--ml-font-plain)' },
  {
    value: 'sans-serif',
    label: 'settings:font_gothic',
    css: "'Yu Gothic UI', 'Yu Gothic', 'Hiragino Kaku Gothic ProN', 'Noto Sans CJK JP', 'IPAPGothic', sans-serif"
  },
  {
    value: 'serif',
    label: 'settings:font_mincho',
    css: "'Yu Mincho', 'Hiragino Mincho ProN', 'Noto Serif CJK JP', 'IPAPMincho', serif"
  },
  {
    value: 'monospace',
    label: 'settings:font_monospace',
    css: "'BIZ UDGothic', 'MS Gothic', 'Noto Sans Mono CJK JP', 'IPAGothic', monospace"
  },
  // Windows 標準の日本語書体（固有名のため翻訳対象外）
  { value: 'Meiryo', label: 'Meiryo', css: 'Meiryo, sans-serif' },
  { value: 'BIZ UDPGothic', label: 'BIZ UDPGothic', css: "'BIZ UDPGothic', sans-serif" },
  { value: 'BIZ UDPMincho', label: 'BIZ UDPMincho', css: "'BIZ UDPMincho', serif" }
];

export type FontWeight = 'source' | 'normal' | 'bold';

export type WindowText = { family: string; weight: FontWeight; opacity: number };

export const DEFAULT_WINDOW_TEXT: WindowText = {
  family: FONT_FAMILIES[0].css,
  weight: 'source',
  opacity: 1
};

/** 設定値 → 表示値。未知の値・範囲外は標準へ補正。 */
export function windowTextOf(settings: any): WindowText {
  const o = settings?.overlay ?? {};
  const family = FONT_FAMILIES.find((f) => f.value === (o.font_family ?? ''))?.css ?? DEFAULT_WINDOW_TEXT.family;
  const weight: FontWeight = ['source', 'normal', 'bold'].includes(o.font_weight) ? o.font_weight : 'source';
  const n = Number(o.opacity);
  const opacity = Number.isFinite(n) ? Math.min(1, Math.max(0.3, n)) : 1;
  return { family, weight, opacity };
}

/** 訳文の太さ（CSS font-weight）。`source` は原文の太字判定へ追従。 */
export function fontWeight(weight: FontWeight, sourceBold: boolean | undefined): number {
  if (weight === 'bold') return 700;
  if (weight === 'normal') return 500;
  return sourceBold ? 700 : 500;
}
