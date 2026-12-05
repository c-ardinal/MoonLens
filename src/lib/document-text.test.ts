import { describe, expect, it } from 'vitest';
import { documentText, documentTextName } from './document-text';

const sheets = [
  {
    title: 'report.pdf p1',
    blocks: [
      { source: 'Hello\nworld', translation: 'こんにちは\n世界' },
      { source: 'MoonLens', translation: null, same_language: true }
    ]
  },
  { title: 'report.pdf p2', blocks: [] },
  { title: 'report.pdf p3', blocks: [{ source: 'Bye', translation: 'さようなら' }] }
];

describe('documentText', () => {
  it('writes each translated item under its title and skips empty items', () => {
    expect(documentText(sheets, 'translated')).toBe(
      '■ report.pdf p1\n\nこんにちは\n世界\n\nMoonLens\n\n\n■ report.pdf p3\n\nさようなら\n'
    );
  });
  it('writes the source, or the source then the translation', () => {
    expect(documentText(sheets.slice(2), 'original')).toBe('■ report.pdf p3\n\nBye\n');
    expect(documentText(sheets.slice(0, 1), 'both')).toBe('■ report.pdf p1\n\nHello\nworld\nこんにちは\n世界\n\nMoonLens\n');
  });
});

describe('documentTextName', () => {
  it('names the file after the first input and the target language', () => {
    expect(documentTextName('C:\\docs\\report.v2.pdf', 'ja', 'translated')).toBe('report.v2.ja.txt');
    expect(documentTextName('/home/a/scan.png', 'en', 'original')).toBe('scan.txt');
  });
});
