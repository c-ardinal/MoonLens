import { describe, expect, it } from 'vitest';
import { pairRanges, phraseUnits, pieces, unitLinks, type Span } from './align';

const texts = (text: string, spans: Span[]) => spans.map((s) => text.slice(s.start, s.end));

describe('phraseUnits', () => {
  it('splits words and skips punctuation', () => {
    const t = 'Would you like to save?';
    expect(texts(t, phraseUnits(t))).toEqual(['Would', 'you', 'like', 'to', 'save']);
  });

  it('joins Japanese particles and endings to the word before them', () => {
    const t = '私は毎日英語を勉強しています。';
    const units = texts(t, phraseUnits(t));
    expect(units).toContain('英語を');
    expect(units).toContain('私は');
    expect(units.join('')).toBe('私は毎日英語を勉強しています');
    expect(units.some((u) => u.startsWith('勉強') && u.endsWith('ます'))).toBe(true);
  });

  it('does not join across punctuation', () => {
    const t = '確認して、もう一度';
    const units = texts(t, phraseUnits(t));
    expect(units[0]).toBe('確認して');
    expect(units).not.toContain('、もう');
  });

  it('keeps offsets absolute within a span', () => {
    const t = 'ab\ncd ef';
    expect(phraseUnits(t, { start: 3, end: 8 })).toEqual([
      { start: 3, end: 5 },
      { start: 6, end: 8 }
    ]);
  });
});

describe('pairRanges', () => {
  it('pairs lines when both sides have the same number', () => {
    const s = 'Hello.\n\nSave?';
    const t = 'こんにちは。\n\n保存しますか？';
    const p = pairRanges(s, t);
    expect(p).toHaveLength(2);
    expect(s.slice(p[1].source.start, p[1].source.end)).toBe('Save?');
    expect(t.slice(p[1].target.start, p[1].target.end)).toBe('保存しますか？');
  });

  it('falls back to sentences, then to the whole text', () => {
    const p = pairRanges('One. Two.', '一。二。');
    expect(p).toHaveLength(2);
    expect(pairRanges('One. Two.', '一と二。')).toEqual([
      { source: { start: 0, end: 9 }, target: { start: 0, end: 4 } }
    ]);
  });

  it('has nothing to pair with an empty side', () => {
    expect(pairRanges('abc', '  ')).toEqual([]);
  });
});

describe('unitLinks', () => {
  it('maps token links to the phrases they overlap', () => {
    const s = 'x\nI study';
    const t = 'y\n勉強しています';
    const pair = { source: { start: 2, end: 9 }, target: { start: 2, end: 9 } };
    const su = phraseUnits(s, pair.source);
    const tu = phraseUnits(t, pair.target);
    // "study" (3..8 within the pair) ↔ "勉" (0..1) and "強" (1..2): one phrase link.
    expect(unitLinks(su, tu, pair, [[2, 7, 0, 1], [2, 7, 1, 2]])).toEqual([[1, 0]]);
  });
});

describe('pieces', () => {
  it('keeps every character in order', () => {
    const t = 'Hi, you!';
    const p = pieces(t, phraseUnits(t));
    expect(p.map((x) => x.text).join('')).toBe(t);
    expect(p.filter((x) => x.unit >= 0).map((x) => x.text)).toEqual(['Hi', 'you']);
  });
});
