import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render } from '@testing-library/svelte';
import ContextMenu from './ContextMenu.svelte';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => 'clip') }));

function mount(html: string) {
  const host = document.createElement('div');
  host.innerHTML = html;
  document.body.append(host);
  const view = render(ContextMenu);
  return { host, ...view };
}

const labels = () =>
  [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].map(
    (b) => `${b.textContent?.trim()}${b.disabled ? '(無効)' : ''}`
  );

describe('<ContextMenu>', () => {
  it('suppresses the browser menu and shows nothing on plain UI', async () => {
    const { host } = mount('<a href="/settings/">設定</a>');
    const allowed = await fireEvent.contextMenu(host.querySelector('a')!);
    expect(allowed).toBe(false);
    expect(labels()).toEqual([]);
  });

  it('offers edit actions in a text field, enabled by its state', async () => {
    const { host } = mount('<textarea>hello</textarea>');
    const area = host.querySelector('textarea')!;
    area.setSelectionRange(0, 0);
    await fireEvent.contextMenu(area);
    expect(labels()).toEqual(['切取(無効)', 'コピー(無効)', '貼付', '全選択']);

    area.setSelectionRange(0, 5);
    await fireEvent.contextMenu(area);
    expect(labels()).toEqual(['切取', 'コピー', '貼付', '全選択']);
  });

  it('keeps a read-only field copy-only', async () => {
    const { host } = mount('<textarea readonly>hello</textarea>');
    const area = host.querySelector('textarea')!;
    area.setSelectionRange(0, 5);
    await fireEvent.contextMenu(area);
    expect(labels()).toEqual(['切取(無効)', 'コピー', '貼付(無効)', '全選択']);
  });

  it('offers copy only for selected display text', async () => {
    const { host } = mount('<p>訳文</p>');
    const p = host.querySelector('p')!;
    const spy = vi.spyOn(window, 'getSelection').mockReturnValue({
      toString: () => '訳文'
    } as Selection);
    await fireEvent.contextMenu(p);
    expect(labels()).toEqual(['コピー']);
    spy.mockRestore();
  });

  it('closes on Escape', async () => {
    const { host } = mount('<textarea>hello</textarea>');
    await fireEvent.contextMenu(host.querySelector('textarea')!);
    expect(labels().length).toBe(4);
    await fireEvent.keyDown(window, { key: 'Escape' });
    expect(labels()).toEqual([]);
  });

  it('blocks dragging links, images and display text but not field text', async () => {
    const { host } = mount('<a href="/">ホーム</a><img alt="" /><p>文</p><input type="text" />');
    for (const sel of ['a', 'img', 'p']) {
      expect(await fireEvent.dragStart(host.querySelector(sel)!), sel).toBe(false);
    }
    expect(await fireEvent.dragStart(host.querySelector('p')!.firstChild!)).toBe(false);
    expect(await fireEvent.dragStart(host.querySelector('input')!)).toBe(true);
  });
});

describe('<ContextMenu> with offered items', () => {
  it('shows the offered items with a separator, runs one and closes', async () => {
    const { offerContextItems } = await import('$lib/context-menu');
    const { host } = mount('<button>履歴</button>');
    const button = host.querySelector('button')!;
    const removed = vi.fn();
    button.addEventListener('contextmenu', () =>
      offerContextItems([
        { id: 'copy', label: '原文コピー', run: vi.fn() },
        { id: 'none', label: '訳文コピー', enabled: false, run: vi.fn() },
        { id: 'delete', label: '削除', danger: true, separator: true, run: removed }
      ])
    );
    await fireEvent.contextMenu(button);
    expect(labels()).toEqual(['原文コピー', '訳文コピー(無効)', '削除']);
    expect(document.querySelectorAll('[role="separator"]').length).toBe(1);
    await fireEvent.click(document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')[2]);
    expect(removed).toHaveBeenCalledOnce();
    expect(labels()).toEqual([]);
  });

  it('uses offered items only once', async () => {
    const { offerContextItems } = await import('$lib/context-menu');
    const { host } = mount('<button>履歴</button><p>文</p>');
    offerContextItems([{ id: 'x', label: '削除', run: vi.fn() }]);
    await fireEvent.contextMenu(host.querySelector('button')!);
    expect(labels()).toEqual(['削除']);
    await fireEvent.keyDown(window, { key: 'Escape' });
    await fireEvent.contextMenu(host.querySelector('p')!);
    expect(labels()).toEqual([]);
  });
});

describe('<ContextMenu> sub-menus', () => {
  it('opens a child menu by hover or arrow keys and runs a child', async () => {
    const { offerContextItems } = await import('$lib/context-menu');
    const { host } = mount('<button>履歴</button>');
    const saved = vi.fn();
    const offer = () =>
      offerContextItems([
        { id: 'copy', label: '原文コピー', run: vi.fn() },
        {
          id: 'txt',
          label: 'テキスト出力',
          children: [
            { id: 'translated', label: '訳文', run: saved },
            { id: 'original', label: '原文', enabled: false, run: vi.fn() }
          ]
        }
      ]);
    const button = host.querySelector('button')!;
    button.addEventListener('contextmenu', offer);
    await fireEvent.contextMenu(button);
    const parent = document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')[1];
    await fireEvent.mouseEnter(parent);
    expect(labels()).toEqual(['原文コピー', 'テキスト出力', '訳文', '原文(無効)']);
    await fireEvent.click(document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')[2]);
    expect(saved).toHaveBeenCalledOnce();
    expect(labels()).toEqual([]);

    // キー操作：↓↓ → で子メニュー、← で閉鎖、→ Enter で実行
    await fireEvent.contextMenu(button);
    await fireEvent.keyDown(window, { key: 'ArrowDown' });
    await fireEvent.keyDown(window, { key: 'ArrowDown' });
    await fireEvent.keyDown(window, { key: 'ArrowRight' });
    expect(labels()).toHaveLength(4);
    await fireEvent.keyDown(window, { key: 'ArrowLeft' });
    expect(labels()).toHaveLength(2);
    await fireEvent.keyDown(window, { key: 'ArrowRight' });
    await fireEvent.keyDown(window, { key: 'Enter' });
    expect(saved).toHaveBeenCalledTimes(2);
  });
});
