/**
 * 鏡面反射（一括取得の待ち時間用パズル）の盤面生成・光路計算。UI 非依存（単体テスト対象）。
 * 左端の月から右向きに出る光を、鏡（／・＼）の向きの切替でレンズへ導く。
 * 問題は生成時に全ての反転の組合せを検査して最短手数を実測し、夜ごとの範囲内のみ採用。
 */

export type Mirror = '/' | '\\';
export type Cell = { kind: 'mirror'; m: Mirror } | { kind: 'rock' } | { kind: 'lens' } | null;

export interface Puzzle {
  cols: number;
  rows: number;
  /** 行優先（rows × cols）。 */
  cells: Cell[];
  /** 光の入射行（左端）。 */
  source: number;
  lens: { r: number; c: number };
  /** 最短手数（生成時の実測値）。 */
  par: number;
}

export interface Level {
  cols: number;
  rows: number;
  /** 正解の光路の反射回数。 */
  turns: number;
  /** 無関係な鏡の数。 */
  decoys: number;
  rocks: number;
  /** 最短手数の範囲 [下限, 上限]。 */
  par: [number, number];
}

/** 夜ごとの難度（最終段を以降の夜で継続）。 */
export const LEVELS: readonly Level[] = [
  { cols: 10, rows: 5, turns: 2, decoys: 2, rocks: 0, par: [1, 1] },
  { cols: 10, rows: 5, turns: 3, decoys: 3, rocks: 0, par: [2, 2] },
  { cols: 12, rows: 6, turns: 3, decoys: 4, rocks: 1, par: [2, 3] },
  { cols: 13, rows: 6, turns: 4, decoys: 5, rocks: 2, par: [3, 3] },
  { cols: 14, rows: 7, turns: 5, decoys: 6, rocks: 2, par: [3, 4] },
  { cols: 16, rows: 7, turns: 6, decoys: 6, rocks: 3, par: [4, 5] }
];
/** 1 夜の問題数。 */
export const PUZZLES_PER_NIGHT = 3;

export const levelOf = (night: number): Level => LEVELS[Math.min(Math.max(night, 1), LEVELS.length) - 1];

type Dir = readonly [number, number];
const flip = (m: Mirror): Mirror => (m === '/' ? '\\' : '/');
/** 反射：／は (dx, dy) → (−dy, −dx)、＼は (dx, dy) → (dy, dx)（y は下向き）。 */
const reflect = (m: Mirror, [dx, dy]: Dir): Dir => (m === '/' ? [-dy, -dx] : [dy, dx]);

export interface Trace {
  /** 光の折れ点（マス座標、始点は盤外の左端 c = −1）。 */
  points: { r: number; c: number }[];
  hit: boolean;
}

/** 光路の計算：盤外・岩で停止、レンズ到達で命中。 */
export function trace(p: Pick<Puzzle, 'cols' | 'rows' | 'cells' | 'source'>): Trace {
  let r = p.source,
    c = -1;
  let d: Dir = [1, 0];
  const points = [{ r, c }];
  // 鏡 1 枚あたり最大 4 方向の通過：盤面の全マス × 4 で循環を打切り
  for (let i = 0; i < p.cols * p.rows * 4 + 1; i++) {
    c += d[0];
    r += d[1];
    if (c < 0 || c >= p.cols || r < 0 || r >= p.rows) {
      points.push({ r, c });
      return { points, hit: false };
    }
    const cell = p.cells[r * p.cols + c];
    if (cell?.kind === 'lens') {
      points.push({ r, c });
      return { points, hit: true };
    }
    if (cell?.kind === 'rock') {
      points.push({ r: r - d[1] / 2, c: c - d[0] / 2 });
      return { points, hit: false };
    }
    if (cell?.kind === 'mirror') {
      points.push({ r, c });
      d = reflect(cell.m, d);
    }
  }
  return { points, hit: false };
}

/** 鏡の向きを切替（鏡以外は無変化）。戻り値：切替の有無。 */
export function toggle(p: Puzzle, r: number, c: number): boolean {
  const cell = p.cells[r * p.cols + c];
  if (cell?.kind !== 'mirror') return false;
  p.cells[r * p.cols + c] = { kind: 'mirror', m: flip(cell.m) };
  return true;
}

/** 最短手数：反転数の少ない組合せから検査。limit 超過は Infinity。 */
export function minMoves(p: Puzzle, limit = Infinity): number {
  const idx = p.cells.flatMap((cell, i) => (cell?.kind === 'mirror' ? [i] : []));
  const init = idx.map((i) => (p.cells[i] as { m: Mirror }).m);
  const cells = [...p.cells];
  const probe = { ...p, cells };
  let best = Infinity;
  for (let mask = 0; mask < 1 << idx.length; mask++) {
    let pc = 0;
    for (let b = mask; b; b &= b - 1) pc++;
    if (pc >= best || pc > limit) continue;
    idx.forEach((ci, k) => (cells[ci] = { kind: 'mirror', m: (mask >> k) & 1 ? flip(init[k]) : init[k] }));
    if (trace(probe).hit) best = pc;
  }
  return best;
}

/**
 * 問題の生成。正解の光路を作成後、無関係な鏡（光路の隣接マスを優先）・岩を配置し、
 * 全ての鏡の向きを乱数で反転。最短手数が夜の範囲外なら再生成。
 */
export function generate(night: number, rand: () => number = Math.random): Puzzle {
  const L = levelOf(night);
  const { cols, rows } = L;
  const pick = <T>(a: readonly T[]) => a[Math.floor(rand() * a.length)];
  const key = (r: number, c: number) => r * cols + c;
  let fallback: Puzzle | null = null;
  for (let attempt = 0; attempt < 5000; attempt++) {
    const cells: Cell[] = Array(cols * rows).fill(null);
    const path = new Set<number>();
    const source = Math.floor(rand() * rows);
    let r = source,
      c = -1;
    let d: Dir = [1, 0];
    let lens: { r: number; c: number } | null = null;
    let ok = true;
    for (let t = 0; t <= L.turns && ok; t++) {
      const len = 1 + Math.floor(rand() * 3);
      for (let k = 0; k < len; k++) {
        c += d[0];
        r += d[1];
        if (c < 0 || c >= cols || r < 0 || r >= rows || path.has(key(r, c))) {
          ok = false;
          break;
        }
        path.add(key(r, c));
      }
      if (!ok) break;
      if (t === L.turns) {
        lens = { r, c };
        break;
      }
      const turnsFrom: Dir[] = d[0] ? [[0, 1], [0, -1]] : [[1, 0], [-1, 0]];
      const nd = pick(turnsFrom);
      cells[key(r, c)] = { kind: 'mirror', m: nd[0] === -d[1] && nd[1] === -d[0] ? '/' : '\\' };
      d = nd;
    }
    // 右端寄りのレンズ：左端付近では光路が短く単調
    if (!ok || !lens || lens.c < 3) continue;
    cells[key(lens.r, lens.c)] = { kind: 'lens' };

    const near: number[] = [];
    const far: number[] = [];
    for (let rr = 0; rr < rows; rr++)
      for (let cc = 0; cc < cols; cc++) {
        if (path.has(key(rr, cc))) continue;
        const adj = [
          [1, 0],
          [-1, 0],
          [0, 1],
          [0, -1]
        ].some(([dr, dc]) => {
          const ar = rr + dr,
            ac = cc + dc;
          return ar >= 0 && ar < rows && ac >= 0 && ac < cols && path.has(key(ar, ac));
        });
        (adj ? near : far).push(key(rr, cc));
      }
    const shuffle = (a: number[]) => {
      for (let i = a.length - 1; i > 0; i--) {
        const j = Math.floor(rand() * (i + 1));
        [a[i], a[j]] = [a[j], a[i]];
      }
      return a;
    };
    const pool = [...shuffle(near), ...shuffle(far)];
    for (let i = 0; i < L.decoys && pool.length; i++) cells[pool.shift()!] = { kind: 'mirror', m: rand() < 0.5 ? '/' : '\\' };
    for (let i = 0; i < L.rocks && pool.length; i++) cells[pool.shift()!] = { kind: 'rock' };
    for (let i = 0; i < cells.length; i++) {
      const cell = cells[i];
      if (cell?.kind === 'mirror' && rand() < 0.5) cells[i] = { kind: 'mirror', m: flip(cell.m) };
    }
    const puzzle: Puzzle = { cols, rows, cells, source, lens, par: 0 };
    const best = minMoves(puzzle, L.par[1]);
    if (best === Infinity || best === 0) continue;
    puzzle.par = best;
    if (best >= L.par[0]) return puzzle;
    fallback ??= puzzle;
  }
  // 範囲内の問題が無い場合（乱数の偏り）：下限未満の問題で代替
  if (fallback) return fallback;
  throw new Error('mirror puzzle generation failed');
}

/** 得点：最短手数の解答は基本点 × 最短手数 × 倍率（連続最短で上昇、最大 ×8）。 */
export function scoreOf(par: number, moves: number, streak: number): { points: number; best: boolean } {
  const best = moves <= par;
  const mult = best ? Math.min(8, 1 + Math.floor(streak / 2)) : 1;
  return { points: (best ? 30 : 10) * par * mult, best };
}
