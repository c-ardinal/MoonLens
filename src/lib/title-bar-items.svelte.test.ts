import { describe, expect, it } from 'vitest';
import { addItem, attachItem, autoHideItem, operateItem, originalItem, speakItem, windowItems } from './title-bar-items';

const run = () => {};
const place = { side: 1, group: 0 } as const;

describe('タイトルバー共通項目のツールチップ', () => {
  it('見出しは機能名（状態・操作案内を含まず）、本文は概要', () => {
    const items = [
      addItem('add', 'add help', run),
      originalItem(true, run, { ...place, help: 'original help' }),
      speakItem(true, 'speak help', run, place),
      operateItem(true, '', run, place),
      autoHideItem(true, '', run, place),
      attachItem('', false, run, place),
      ...windowItems(false, run, run, 4, { pinned: false, run }, 'maximize help')
    ];
    for (const it of items) {
      if (it.kind !== 'button' || it.key === 'close') continue;
      expect(it.help, it.key).toBeTruthy();
      expect(it.title, it.key).not.toMatch(/ON|OFF|クリック/);
    }
  });

  it('操作モード・自動非表示の見出しへショートカットを併記', () => {
    expect(operateItem(false, 'Ctrl+Shift+O', run, place).title).toMatch(/\(Ctrl\+Shift\+O\)$/);
    expect(autoHideItem(false, 'Ctrl+Shift+H', run, place).title).toMatch(/\(Ctrl\+Shift\+H\)$/);
  });

  it('吸着中の見出しは吸着先の名称', () => {
    expect(attachItem('Game.exe', false, run, place).title).toContain('Game.exe');
  });
});
