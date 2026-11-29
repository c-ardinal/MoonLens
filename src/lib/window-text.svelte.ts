/** 訳文表示の設定値（全ウィンドウ共通の反応状態）。算出：window-text.ts */

import { DEFAULT_WINDOW_TEXT, windowTextOf, type WindowText } from './window-text';
import type { Settings } from './ipc';

export const windowText = $state<WindowText>({ ...DEFAULT_WINDOW_TEXT });

export function applyWindowText(settings: Settings) {
  Object.assign(windowText, windowTextOf(settings));
}
