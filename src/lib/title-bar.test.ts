import { describe, expect, it } from 'vitest';
import { planBar, type BarSlot } from './title-bar';

const ALWAYS = Number.POSITIVE_INFINITY;
const SEP = 9;
// 左：追加 | 再取得・コピー、右：連続・言語 | 縦メニュー | 閉じる
const slots: BarSlot[] = [
  { width: 24, side: 0, group: 0, keep: ALWAYS },
  { width: 24, side: 0, group: 1, keep: 5 },
  { width: 24, side: 0, group: 1, keep: 1 },
  { width: 24, side: 1, group: 2, keep: 6 },
  { width: 70, side: 1, group: 2, keep: 2 },
  { width: 24, side: 1, group: 2, keep: ALWAYS, more: true },
  { width: 24, side: 1, group: 3, keep: ALWAYS }
];
// 縦メニュー以外の全項目 + 区切り線 2 本（左 1・右 1）
const all = 24 * 5 + 70 + SEP * 2;

describe('planBar', () => {
  it('shows every item but the menu button when the row is wide enough', () => {
    const p = planBar(slots, all, SEP);
    expect(p.visible).toEqual([true, true, true, true, true, false, true]);
    expect(p.sepBefore).toEqual([false, true, false, false, false, false, true]);
  });

  it('collapses the lowest keep first and shows the menu button', () => {
    // 1px 不足：コピー（keep 1）を収納、縦メニューを表示 → 24 増・24 減で依然不足 → 言語（keep 2）
    const p = planBar(slots, all - 1, SEP);
    expect(p.visible).toEqual([true, true, false, true, false, true, true]);
  });

  it('drops the separator of a group that has no visible item', () => {
    // 左側は追加のみ（区切り線なし）、右側は縦メニュー（group 2）と閉じる（group 3）の境界のみ
    const p = planBar(slots, 24 * 3 + SEP, SEP);
    expect(p.visible).toEqual([true, false, false, false, false, true, true]);
    expect(p.sepBefore).toEqual([false, false, false, false, false, false, true]);
  });

  it('never hides an always-shown item even when nothing fits', () => {
    const p = planBar(slots, 0, SEP);
    expect(p.visible).toEqual([true, false, false, false, false, true, true]);
  });

  it('keeps menu-only items in the menu and shows the menu button even when everything fits', () => {
    const withMenu = slots.map((s, i) => (i === 2 ? { ...s, menu: true } : s));
    const p = planBar(withMenu, 10_000, SEP);
    expect(p.visible).toEqual([true, true, false, true, true, true, true]);
  });

  it('handles an empty row', () => {
    expect(planBar([], 0, SEP)).toEqual({ visible: [], sepBefore: [] });
  });
});
