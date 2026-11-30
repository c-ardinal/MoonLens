/**
 * 翻訳ウィンドウのタイトルバー：幅へ収納可能な項目の決定（DOM 非依存）。
 *
 * 配置：左側（操作）・中央（見出し）・右側（設定・ウィンドウ操作）。項目は側・分類（group）単位で
 * 整列し、隣接する分類の間へ区切り線を挿入。常用以外の項目（menu）は最初から縦メニューへ配置。
 * 幅の不足時は保持順位（keep）の低い項目から縦メニューへ収納。縦メニューの項目がある場合のみ
 * 縦メニューのボタン（more）を表示。
 */

export interface BarSlot {
  /** 項目の幅（px）。 */
  width: number;
  /** 0：左側、1：右側。 */
  side: 0 | 1;
  /** 分類（同一側の中で表示順に昇順）。 */
  group: number;
  /** 保持順位：小さい順に縦メニューへ収納。Infinity は常時表示。 */
  keep: number;
  /** 縦メニューのボタン（収納項目がある場合のみ表示）。 */
  more?: boolean;
  /** 常に縦メニュー内（タイトルバーへ非表示）。 */
  menu?: boolean;
}

export interface BarPlan {
  visible: boolean[];
  /** 項目の直前へ区切り線を表示。 */
  sepBefore: boolean[];
}

/** 表示中の項目に対する区切り線の位置。 */
function separators(slots: BarSlot[], visible: boolean[]): boolean[] {
  const last: (number | null)[] = [null, null];
  return slots.map((s, i) => {
    if (!visible[i]) return false;
    const prev = last[s.side];
    last[s.side] = s.group;
    return prev !== null && prev !== s.group;
  });
}

function rowWidth(slots: BarSlot[], visible: boolean[], sep: number): number {
  const seps = separators(slots, visible).filter(Boolean).length;
  return slots.reduce((a, s, i) => a + (visible[i] ? s.width : 0), 0) + seps * sep;
}

/**
 * 幅 `available` へ収納する項目と区切り線の位置。`sep`：区切り線 1 本の占有幅。
 */
export function planBar(slots: BarSlot[], available: number, sep: number): BarPlan {
  const visible = slots.map((s) => !s.more && !s.menu);
  const more = slots.findIndex((s) => s.more);
  if (more >= 0 && slots.some((s) => s.menu)) visible[more] = true;
  while (rowWidth(slots, visible, sep) > available) {
    let drop = -1;
    slots.forEach((s, i) => {
      if (!visible[i] || s.more || s.menu || !Number.isFinite(s.keep)) return;
      if (drop < 0 || s.keep < slots[drop].keep) drop = i;
    });
    if (drop < 0) break;
    visible[drop] = false;
    if (more >= 0) visible[more] = true;
  }
  return { visible, sepBefore: separators(slots, visible) };
}

