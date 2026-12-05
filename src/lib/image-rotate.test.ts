import { describe, expect, it } from 'vitest';
import { normalTurn, turnedSize } from './image-rotate';

describe('normalTurn', () => {
  it('folds any angle into a quarter turn from 0 to 270', () => {
    expect(normalTurn(360)).toBe(0);
    expect(normalTurn(450)).toBe(90);
    expect(normalTurn(-90)).toBe(270);
    expect(normalTurn(100)).toBe(90);
  });
});

describe('turnedSize', () => {
  it('swaps width and height for quarter turns only', () => {
    expect(turnedSize(300, 200, 90)).toEqual({ w: 200, h: 300 });
    expect(turnedSize(300, 200, 180)).toEqual({ w: 300, h: 200 });
  });
});
