/**
 * 透過ウィンドウ（ウィンドウ翻訳・音声翻訳）の指定。
 *
 * 共通スタイル（app.css）は body へ不透明の背景色を指定。画面側の透明指定と
 * 詳細度が同一の場合、スタイルの読込順で優劣が変動し、背景色の残存（黒化）が
 * 発生。本指定で app.css 側の高詳細度の透明指定を有効化し、読込順への依存を解消。
 */

/** `html[data-window]` の値（app.css の透明指定の条件）。 */
export const TRANSPARENT_WINDOW = 'transparent';

export function markTransparentWindow(root: HTMLElement = document.documentElement) {
  root.dataset.window = TRANSPARENT_WINDOW;
}
