import { describe, expect, it } from 'vitest';
import { historyInfo, languagePair, resultInfo } from './info-rows';

describe('info rows', () => {
  it('shows only what is known', () => {
    expect(historyInfo({ model: null })).toEqual([]);
    expect(resultInfo(null, null)).toEqual([]);
  });

  it('lists the model, languages and conversation mode of a record', () => {
    const rows = historyInfo(
      { model: 'PLaMo 3 Translate 2B' },
      { source_language: 'auto', target_language: 'ja', conversation: true }
    );
    expect(rows.map((r) => r.value)).toEqual(['PLaMo 3 Translate 2B', '自動判定 → 日本語', '対面会話']);
  });

  it('names both languages', () => {
    expect(languagePair('en', 'ja')).toBe('English → 日本語');
  });

  it('adds the elapsed time to a result', () => {
    expect(resultInfo('M', 1234).map((r) => r.value)).toEqual(['M', '1,234 ms']);
  });
});
