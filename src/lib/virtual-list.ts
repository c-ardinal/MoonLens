/**
 * 仮想スクロールの位置計算（DOM 非依存）。
 */

/** 各行の上端の位置（先頭 0、末尾は全体の高さ）。長さ = 行数 + 1。 */
export function offsetsOf(heights: readonly number[]): number[] {
  const out = new Array<number>(heights.length + 1);
  out[0] = 0;
  for (let i = 0; i < heights.length; i++) out[i + 1] = out[i] + heights[i];
  return out;
}

/** 範囲 [top, bottom) と重なる行の範囲（`end` は含まない）。 */
export function visibleRange(offsets: readonly number[], top: number, bottom: number): { start: number; end: number } {
  const n = offsets.length - 1;
  if (n <= 0) return { start: 0, end: 0 };
  // 下端が top を超える最初の行
  let lo = 0;
  let hi = n;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (offsets[mid + 1] > top) hi = mid;
    else lo = mid + 1;
  }
  const start = Math.min(lo, n - 1);
  let end = start;
  while (end < n && offsets[end] < bottom) end++;
  return { start, end: Math.max(end, start + 1) };
}
