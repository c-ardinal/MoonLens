import { describe, expect, it } from 'vitest';
import type { HistoryEntry } from './ipc';
import {
  applyFilter,
  bothText,
  reopenable,
  countByFilter,
  filterOf,
  kindLabel,
  nextSelection,
  rangeIds,
  selectedEntries,
  toggleId
} from './history';

const row = (id: number, kind: string): HistoryEntry => ({
  id,
  created_at: 0,
  kind,
  source_text: null,
  result_text: null,
  provider: null,
  via_cloud: false,
  image_path: null
});

const rows = [
  row(1, 'capture'),
  row(2, 'translate'),
  row(3, 'lens'),
  row(4, 'live'),
  row(5, 'text'),
  row(6, 'qr'),
  row(7, 'explain'),
  row(8, 'image'),
  row(9, 'subtitle'),
  row(10, 'asr')
];

describe('history filter', () => {
  it('treats legacy "translate" rows as window translations', () => {
    expect(filterOf('translate')).toBe('window');
    expect(kindLabel('translate')).toBe('ウィンドウ翻訳');
  });

  it('labels one-off and continuous window rows alike, image rows as files', () => {
    expect(kindLabel('lens')).toBe(kindLabel('capture'));
    expect(kindLabel('live')).toBe(kindLabel('capture'));
    expect(kindLabel('image')).toBe('ファイル翻訳');
    expect(filterOf('image')).toBe('file');
    expect(kindLabel('file_subtitle')).toBe('ファイル翻訳');
    expect(filterOf('file_subtitle')).toBe('file');
  });

  it('filters by kind', () => {
    expect(applyFilter(rows, 'all')).toHaveLength(10);
    // One-off, continuous and pre-merge live rows share the window tab.
    expect(applyFilter(rows, 'window').map((e) => e.id)).toEqual([1, 2, 3, 4]);
    expect(applyFilter(rows, 'file').map((e) => e.id)).toEqual([8]);
    expect(applyFilter(rows, 'text').map((e) => e.id)).toEqual([5]);
    expect(applyFilter(rows, 'qr').map((e) => e.id)).toEqual([6]);
    expect(applyFilter(rows, 'audio').map((e) => e.id)).toEqual([9, 10]);
  });

  it('counts rows per filter; uncovered kinds count only in "all"', () => {
    expect(countByFilter(rows)).toEqual({ all: 10, window: 4, file: 1, text: 1, qr: 1, audio: 2 });
  });

  it('labels subtitle rows as audio translation', () => {
    expect(kindLabel('subtitle')).toBe('音声翻訳');
    expect(filterOf('subtitle')).toBe('audio');
  });

  it('shows unknown kinds as is', () => {
    expect(kindLabel('plugin.x')).toBe('plugin.x');
    expect(filterOf('plugin.x')).toBeNull();
  });
});

describe('nextSelection', () => {
  it('keeps a visible selection', () => {
    expect(nextSelection(rows, 3)).toBe(3);
  });
  it('falls back to the first visible row', () => {
    expect(nextSelection(applyFilter(rows, 'file'), 1)).toBe(8);
    expect(nextSelection(rows, null)).toBe(1);
  });
  it('is null for an empty list', () => {
    expect(nextSelection([], 1)).toBeNull();
  });
});

describe('bothText', () => {
  it('puts the source above the result, blank-line separated', () => {
    expect(bothText({ source_text: 'Hello', result_text: 'こんにちは' })).toBe('Hello\n\nこんにちは');
  });

  it('skips a missing side', () => {
    expect(bothText({ source_text: null, result_text: 'https://example.com' })).toBe('https://example.com');
  });

  it('interleaves subtitle lines, keeping lines without a translation', () => {
    const lines = [
      { original: 'One', translated: '一' },
      { original: 'Two', translated: '' },
      { original: 'Three', translated: '三' }
    ];
    expect(bothText({ source_text: 'One\nTwo\nThree', result_text: '一\n三' }, lines)).toBe(
      'One\n一\n\nTwo\n\nThree\n三'
    );
  });
});

describe('multi-selection', () => {
  const list = [1, 2, 3, 4, 5].map((id) => ({ id }));
  it('selects a range in list order, either direction', () => {
    expect(rangeIds(list, 2, 4)).toEqual([2, 3, 4]);
    expect(rangeIds(list, 4, 2)).toEqual([2, 3, 4]);
  });
  it('falls back to the target when the anchor is hidden', () => {
    expect(rangeIds(list, 9, 3)).toEqual([3]);
    expect(rangeIds(list, null, 3)).toEqual([3]);
  });
  it('toggles one id', () => {
    expect(toggleId([1, 3], 2)).toEqual([1, 3, 2]);
    expect(toggleId([1, 3], 3)).toEqual([1]);
  });
  it('keeps list order and drops hidden ids', () => {
    expect(selectedEntries(rows, [9, 3, 42], null).map((e) => e.id)).toEqual([3, 9]);
    expect(selectedEntries(rows, [], rows[1]).map((e) => e.id)).toEqual([2]);
  });
});

describe('reopenable', () => {
  it('opens file translations that name their file', () => {
    expect(reopenable({ kind: 'image', image_path: 'C:\\docs\\a.png' })).toBe(true);
    expect(reopenable({ kind: 'document', image_path: '/docs/a.pdf' })).toBe(true);
    expect(reopenable({ kind: 'file_subtitle', image_path: '/v/a.mp4' })).toBe(true);
  });
  it('leaves rows without a file and other kinds', () => {
    expect(reopenable({ kind: 'image', image_path: null })).toBe(false);
    expect(reopenable({ kind: 'capture', image_path: '/x.png' })).toBe(false);
    expect(reopenable({ kind: 'subtitle', image_path: null })).toBe(false);
  });
});
