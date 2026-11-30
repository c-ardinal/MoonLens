import { getOnboardingStatus } from '$lib/ipc';

/**
 * 初期設定の完了待ち（起動時にバックエンドで判定）。
 * 完了まで初期設定画面以外への遷移（タブ・翻訳先言語・ロゴ・コマンドパレット・ファイルのドロップ）を抑止。
 */
export const setupGate = $state({ locked: false });

export async function loadSetupGate() {
  setupGate.locked = (await getOnboardingStatus()).needs_setup;
}
