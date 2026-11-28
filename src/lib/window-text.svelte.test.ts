import { describe, expect, it } from 'vitest';
import { fontWeight, windowTextOf } from './window-text';
import { applyWindowText, windowText } from './window-text.svelte';

describe('windowTextOf', () => {
  it('uses the app font, the source weight and full opacity by default', () => {
    expect(windowTextOf({})).toEqual({ family: 'var(--ml-font-plain)', native: '', weight: 'source', opacity: 1 });
  });

  it('maps a chosen font to a CSS family with a fallback', () => {
    expect(windowTextOf({ overlay: { font_family: 'BIZ UDPMincho' } }).family).toBe("'BIZ UDPMincho', serif");
    // 総称は日本語書体を先頭に明示（英語表示でも明朝体）
    expect(windowTextOf({ overlay: { font_family: 'serif' } }).family).toMatch(/^'Yu Mincho'.*serif$/);
  });

  it('falls back for unknown values and clamps the opacity', () => {
    const w = windowTextOf({ overlay: { font_family: 'Nope', font_weight: 'heavy', opacity: 0.1 } });
    expect(w).toEqual({ family: 'var(--ml-font-plain)', native: '', weight: 'source', opacity: 0.3 });
    expect(windowTextOf({ overlay: { opacity: 0.6 } }).opacity).toBe(0.6);
  });
});

describe('fontWeight', () => {
  it('follows the source only in source mode', () => {
    expect(fontWeight('source', true)).toBe(700);
    expect(fontWeight('source', false)).toBe(500);
    expect(fontWeight('normal', true)).toBe(500);
    expect(fontWeight('bold', false)).toBe(700);
  });
});

describe('applyWindowText', () => {
  it('updates the shared state on a settings change', () => {
    applyWindowText({ overlay: { font_weight: 'bold', opacity: 0.5 } });
    expect(windowText.weight).toBe('bold');
    expect(windowText.opacity).toBe(0.5);
    applyWindowText({});
    expect(windowText.opacity).toBe(1);
  });
});
