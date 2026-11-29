/**
 * 画面上の点に相当する文字位置（`container` の文字列先頭からの UTF-16 位置）。取得不可時は null。
 */
export function caretOffset(container: HTMLElement, x: number, y: number): number | null {
  const doc = container.ownerDocument as Document & {
    caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null;
    caretRangeFromPoint?: (x: number, y: number) => Range | null;
  };
  let node: Node | null = null;
  let offset = 0;
  const pos = doc.caretPositionFromPoint?.(x, y);
  if (pos) {
    node = pos.offsetNode;
    offset = pos.offset;
  } else {
    const r = doc.caretRangeFromPoint?.(x, y);
    if (r) {
      node = r.startContainer;
      offset = r.startOffset;
    }
  }
  if (!node || !container.contains(node)) return null;
  return textOffset(container, node, offset);
}

function textOffset(container: HTMLElement, node: Node, offset: number): number {
  const range = container.ownerDocument.createRange();
  range.setStart(container, 0);
  range.setEnd(node, offset);
  return range.toString().length;
}

/**
 * `container` 内の選択範囲（UTF-16 位置の開始・終了）。選択無し・範囲外・空の選択は null。
 */
export function selectionOffsets(container: HTMLElement): [number, number] | null {
  const sel = container.ownerDocument.getSelection();
  if (!sel || sel.rangeCount === 0 || sel.isCollapsed) return null;
  const r = sel.getRangeAt(0);
  if (!container.contains(r.startContainer) || !container.contains(r.endContainer)) return null;
  return [textOffset(container, r.startContainer, r.startOffset), textOffset(container, r.endContainer, r.endOffset)];
}
