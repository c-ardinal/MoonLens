import type { Icon as IconType } from 'lucide-svelte';

/**
 * 要素固有の右クリックメニュー。要素の contextmenu 処理で `offerContextItems` を呼出すと、
 * 直後の共通メニュー（`ContextMenu.svelte`）が編集操作の代わりに当該項目を表示。
 */
/** メニューの行・下端のアイコンボタン（図標ボタンのメニューのみ）。 */
export interface MenuAction {
  id: string;
  icon: typeof IconType;
  /** 説明（ホバー表示・読上げ）。 */
  label: string;
  run: () => unknown;
  /** 削除等の破壊的操作（警告色、他の操作から離して配置）。 */
  danger?: boolean;
  /** 非表示（行間の列の位置を維持する空き枠）。 */
  hidden?: boolean;
}

/** 行の補足の 1 区分（図標・数値、文字は最小限）。 */
export interface MenuDetail {
  icon?: typeof IconType;
  text?: string;
  /** 説明（ホバー表示・読上げ）。 */
  title: string;
  tone?: 'danger';
  /** 継続中の状態の動き（処理中：回転、待機中：砂時計の反転、一時停止：点滅、配信中：脈動）。 */
  motion?: 'spin' | 'wait' | 'blink' | 'live';
}

export interface ContextItem {
  id: string;
  label: string;
  /**
   * 補足（状態等、名称の右側へ列単位で表示。図標ボタンのメニューのみ）。
   * 全項目で同数の区分（`null`：空き枠）とし、列の位置を揃える。
   */
  detail?: (MenuDetail | null)[];
  /** 子項目付き（`children`）の項目は省略可（子メニューを展開）。 */
  run?: () => unknown;
  enabled?: boolean;
  /** 削除等の破壊的操作（警告色）。 */
  danger?: boolean;
  /** 直前へ区切線。 */
  separator?: boolean;
  /** 子メニュー（右側へ展開、1 階層のみ）。 */
  children?: ContextItem[];
  /** 行の右端のアイコンボタン（図標ボタンのメニューのみ、実行後もメニューを維持）。 */
  actions?: MenuAction[];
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
