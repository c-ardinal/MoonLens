import { describe, expect, it } from 'vitest';
import { chunkLine, textRows } from './history-text';

describe('textRows', () => {
  it('lists a heading and the lines of each non-empty text', () => {
    const rows = textRows('a\nb', '');
    expect(rows.map((r) => (r.kind === 'heading' ? `#${r.which}` : r.text))).toEqual(['#source', 'a', 'b']);
  });
  it('splits a long line at the last break within the limit', () => {
    const parts = chunkLine('aaaa bbbb cccc dddd', 12);
    expect(parts.join('')).toBe('aaaa bbbb cccc dddd');
    expect(parts[0]).toBe('aaaa bbbb ');
    expect(chunkLine('x'.repeat(25), 10)).toEqual(['x'.repeat(10), 'x'.repeat(10), 'x'.repeat(5)]);
  });
});
