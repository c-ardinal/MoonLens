// @vitest-environment happy-dom
import { describe, expect, it } from 'vitest';
import { selectionOffsets } from './caret';

describe('selectionOffsets', () => {
  it('表示層内の選択範囲を文字位置へ変換', () => {
    const el = document.createElement('div');
    el.innerHTML = '<span>I </span><span>study</span><span> English</span>';
    document.body.append(el);
    const r = document.createRange();
    r.setStart(el.childNodes[1].firstChild!, 1);
    r.setEnd(el.childNodes[2].firstChild!, 3);
    const sel = document.getSelection()!;
    sel.removeAllRanges();
    sel.addRange(r);
    expect(selectionOffsets(el)).toEqual([3, 10]);
    sel.collapse(el.childNodes[1].firstChild!, 2);
    expect(selectionOffsets(el)).toBeNull();
    el.remove();
  });
});
