/**
 * タイトルバー・枠の自動非表示（ウィンドウ翻訳・音声翻訳の共通部品）。
 * 表示・非表示の判定は Rust 側（`auto_hide.rs`、カーソル位置の監視）が担当し、
 * 当該ウィンドウへ状態を通知。画面側は通知に従い表示を切替。
 */
import type { UnlistenFn } from '@tauri-apps/api/event';
import { displayAccelerator } from '$lib/hotkey';
import type { Settings } from '$lib/ipc';

/** 表示（`true`）・非表示の通知（当該ウィンドウ宛て）。 */
export const CHROME_EVENT = 'moonlens://chrome-shown';

type EventSource = {
  listen<T>(event: string, handler: (e: { payload: T }) => void): Promise<UnlistenFn>;
};

/** 表示状態の変化を `onShown` へ通知。モード無効時は常に表示。 */
export function listenChrome(win: EventSource, onShown: (shown: boolean) => void): Promise<UnlistenFn> {
  return win.listen<boolean>(CHROME_EVENT, (e) => onShown(e.payload !== false));
}

/** タイトルバー上の切替ボタンの状態。 */
export interface AutoHideSwitch {
  /** 自動非表示の有効（全ウィンドウ共通の設定）。 */
  on: boolean;
  /** 切替のショートカット表記（未設定：空文字）。 */
  key: string;
}

/** 設定値から切替ボタンの状態を作成。 */
export function autoHideSwitch(s: Settings | null | undefined): AutoHideSwitch {
  const k = s?.hotkeys?.toggle_auto_hide_title_bar;
  return {
    on: s?.appearance?.auto_hide_title_bar === true,
    key: typeof k === 'string' && k ? displayAccelerator(k) : ''
  };
}
