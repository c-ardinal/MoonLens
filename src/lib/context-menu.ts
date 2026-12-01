/**
 * 要素固有の右クリックメニュー。要素の contextmenu 処理で `offerContextItems` を呼出すと、
 * 直後の共通メニュー（`ContextMenu.svelte`）が編集操作の代わりに当該項目を表示。
 */
export interface ContextItem {
  id: string;
  label: string;
  /** 補足（状態等、右側へ淡色で表示。図標ボタンのメニューのみ）。 */
  detail?: string;
  /** 子項目付き（`children`）の項目は省略可（子メニューを展開）。 */
  run?: () => unknown;
  enabled?: boolean;
  /** 削除等の破壊的操作（警告色）。 */
  danger?: boolean;
  /** 直前へ区切線。 */
  separator?: boolean;
  /** 子メニュー（右側へ展開、1 階層のみ）。 */
  children?: ContextItem[];
}

let offered: ContextItem[] | null = null;

export function offerContextItems(items: ContextItem[]) {
  offered = items;
}

/** 共通メニュー側：提示済みの項目を取得（1 回限り）。 */
export function takeContextItems(): ContextItem[] | null {
  const items = offered;
  offered = null;
  return items;
}
