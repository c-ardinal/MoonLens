/**
 * ウィンドウの表示時機：画面の構築・外観の適用の完了後に表示（生成直後の空表示の回避）。
 * 非表示のウィンドウでは描画フレーム（requestAnimationFrame）が発生しないため、
 * 完了の判定は描画を待たず、各処理の完了時点で通知（`window_ready`）。
 *
 * ルートレイアウトが設定・表示言語の適用後に通知。画面固有の準備（ウィンドウ翻訳の
 * 表示形式の読込等）は `holdReady` で通知を保留。
 */
const holds: Promise<void>[] = [];

/** 通知の保留。戻り値の関数で解除。コンポーネントの初期化時（onMount の前）に呼出し。 */
export function holdReady(): () => void {
  let release!: () => void;
  holds.push(new Promise<void>((ok) => (release = ok)));
  return release;
}

/** 全保留の解除を待機（待機中に追加された保留も対象）。 */
export async function readyHolds(): Promise<void> {
  let n = 0;
  while (n < holds.length) {
    const end = holds.length;
    await Promise.all(holds.slice(n, end));
    n = end;
  }
}
