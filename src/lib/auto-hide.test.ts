import { describe, expect, it } from 'vitest';
import { autoHideSwitch, CHROME_EVENT, listenChrome } from './auto-hide';

describe('listenChrome', () => {
  it('passes the shown state of this window on', async () => {
    const handlers: Record<string, (e: { payload: unknown }) => void> = {};
    const win = {
      listen: async <T>(event: string, h: (e: { payload: T }) => void) => {
        handlers[event] = h as (e: { payload: unknown }) => void;
        return () => {};
      }
    };
    const seen: boolean[] = [];
    await listenChrome(win, (s) => seen.push(s));
    handlers[CHROME_EVENT]({ payload: false });
    handlers[CHROME_EVENT]({ payload: true });
    expect(seen).toEqual([false, true]);
  });
});

describe('autoHideSwitch', () => {
  it('follows the saved setting and shows the shortcut', () => {
    const on = autoHideSwitch({
      appearance: { auto_hide_title_bar: true },
      hotkeys: { toggle_auto_hide_title_bar: 'CommandOrControl+Shift+F' }
    });
    expect(on.on).toBe(true);
    expect(on.key).toMatch(/F$/);
    expect(autoHideSwitch({ appearance: { auto_hide_title_bar: false }, hotkeys: {} })).toEqual({ on: false, key: '' });
    expect(autoHideSwitch(null)).toEqual({ on: false, key: '' });
  });
});
