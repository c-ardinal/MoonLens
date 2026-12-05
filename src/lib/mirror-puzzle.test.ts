import { describe, expect, it } from 'vitest';
import { generate, LEVELS, levelOf, minMoves, scoreOf, toggle, trace, type Cell, type Puzzle } from './mirror-puzzle';

/** 再現可能な乱数（線形合同法）。 */
const seeded = (seed: number) => () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646;

/** 文字列の盤面：. 空、/ \ 鏡、# 岩、O レンズ。 */
function board(rows: string[], source: number): Puzzle {
  const cells: Cell[] = rows.flatMap((row) =>
    [...row].map((ch): Cell => {
      if (ch === '/' || ch === '\\') return { kind: 'mirror', m: ch };
      if (ch === '#') return { kind: 'rock' };
      if (ch === 'O') return { kind: 'lens' };
      return null;
    })
  );
  const li = cells.findIndex((c) => c?.kind === 'lens');
  const cols = rows[0].length;
  return { cols, rows: rows.length, cells, source, lens: { r: Math.floor(li / cols), c: li % cols }, par: 0 };
}

describe('trace', () => {
  it('reflects off both mirror types into the lens', () => {
    // 右→＼で下→／で左（盤外）。／を＼へ切替で右→レンズ
    const p = board(['..\\.', '../O'], 0);
    expect(trace(p).hit).toBe(false);
    expect(toggle(p, 1, 2)).toBe(true);
    expect(trace(p).hit).toBe(true);
    expect(toggle(p, 0, 0)).toBe(false);
  });

  it('stops at rocks and at the board edge', () => {
    expect(trace(board(['.#O'], 0)).hit).toBe(false);
    expect(trace(board(['./.', '..O'], 0)).hit).toBe(false);
  });
});

describe('minMoves', () => {
  it('counts the fewest flips to reach the lens', () => {
    expect(minMoves(board(['..\\.', '..\\O'], 0))).toBe(0);
    expect(minMoves(board(['..\\.', '../O'], 0))).toBe(1);
    expect(minMoves(board(['../.', '../O'], 0))).toBe(2);
    expect(minMoves(board(['.#.O'], 0))).toBe(Infinity);
  });
});

describe('generate', () => {
  it('keeps every night within its move range and unsolved at the start', () => {
    const rand = seeded(42);
    for (let night = 1; night <= LEVELS.length + 1; night++) {
      const L = levelOf(night);
      for (let i = 0; i < 8; i++) {
        const p = generate(night, rand);
        expect([p.cols, p.rows]).toEqual([L.cols, L.rows]);
        expect(trace(p).hit).toBe(false);
        expect(p.par).toBeGreaterThanOrEqual(L.par[0]);
        expect(p.par).toBeLessThanOrEqual(L.par[1]);
        expect(minMoves(p)).toBe(p.par);
      }
    }
  });
});

describe('scoreOf', () => {
  it('rewards solving in the fewest moves and raises the multiplier on a streak', () => {
    expect(scoreOf(2, 2, 0)).toEqual({ points: 60, best: true });
    expect(scoreOf(2, 3, 4)).toEqual({ points: 20, best: false });
    expect(scoreOf(2, 2, 4).points).toBe(180);
    expect(scoreOf(1, 1, 99).points).toBe(240);
  });
});
