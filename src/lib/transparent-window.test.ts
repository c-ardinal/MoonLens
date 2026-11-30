// @vitest-environment happy-dom
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { markTransparentWindow, TRANSPARENT_WINDOW } from './transparent-window';

describe('透過ウィンドウの指定', () => {
  it('ルート要素へ data-window を設定', () => {
    const root = document.createElement('html');
    markTransparentWindow(root);
    expect(root.dataset.window).toBe(TRANSPARENT_WINDOW);
  });

  it('app.css の透明指定が body の背景色より高詳細度', () => {
    const css = readFileSync(resolve('src/app.css'), 'utf8');
    expect(css).toContain(`html[data-window='${TRANSPARENT_WINDOW}'] body`);
  });

  it('翻訳・音声翻訳の画面で指定', () => {
    for (const page of ['lens', 'subtitle']) {
      const src = readFileSync(resolve(`src/routes/${page}/+page.svelte`), 'utf8');
      expect(src, page).toContain('markTransparentWindow()');
    }
  });
});
