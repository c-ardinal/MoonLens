<script lang="ts">
  import { onDestroy, onMount, type Snippet } from 'svelte';
  import { t } from '$lib/i18n';
  import { Pix } from '$lib/pixel/pix';
  import { motion } from '$lib/pixel/motion.svelte';
  import { palette } from '$lib/pixel/palette.svelte';
  import {
    generate,
    PUZZLES_PER_NIGHT,
    scoreOf,
    toggle,
    trace,
    type Puzzle
  } from '$lib/mirror-puzzle';

  /** HUD 右端の追加要素（呼出し側の操作、例：閉じる）。 */
  let { tail }: { tail?: Snippet } = $props();

  /**
   * 鏡面反射：一括取得の待ち時間用パズル。盤面は論理画素の Canvas（整数倍で拡大）、
   * 夜・手数・得点は図標と数値の DOM 表示。鏡はクリック、またはキー操作（矢印で移動、Enter・Space で切替）。
   * 演出（光の走査・鏡の回転・命中・盤面の切替）は段階的な動きで、動き削減・推論中は省略。
   */

  /** 1 マスの論理画素。 */
  const CS = 12;
  /** 盤面の左側（月）の余白。 */
  const LEFT = 20;
  /** 論理寸法：盤面の寸法に追従（夜ごとに盤面が拡大、表示倍率は表示域へ合わせて整数倍）。 */
  const sizeOf = (p: Puzzle) => ({ w: LEFT + p.cols * CS + 2, h: p.rows * CS + 2 });
  /** 光の走査・鏡の回転・命中・盤面の切替の所要時間（ms）。 */
  const SCAN_MS = 160;
  const TURN_MS = 80;
  const WIN_MS = 720;
  const WIPE_MS = 240;
  /** 手数の表示上限（最短手数の超過分）。 */
  const MAX_EXTRA = 4;

  let host: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  let pixRef: Pix | null = null;

  let night = $state(1);
  let solved = $state(0);
  let puzzle = $state<Puzzle>(generate(1));
  let moves = $state(0);
  let streak = $state(0);
  let score = $state(0);
  /** 得点の加算表示（キー変化で再生）。 */
  let pop = $state<{ key: number; points: number; best: boolean } | null>(null);
  let cursor = $state<{ r: number; c: number } | null>(null);
  let keyboard = $state(false);

  /** 演出の状態：光の走査開始、鏡の回転中のマス、命中・切替の開始時刻。 */
  let scanAt = 0;
  let turning: { i: number; at: number } | null = null;
  let winAt = 0;
  let wipeAt = 0;
  let raf = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const won = () => winAt > 0;
  const mult = $derived(Math.min(8, 1 + Math.floor(streak / 2)));
  const extra = $derived(Math.max(0, moves - puzzle.par));

  const origin = () => ({ x: LEFT + 1, y: 1 });
  const lw = $derived(sizeOf(puzzle).w);
  const lh = $derived(sizeOf(puzzle).h);

  function draw(now: number) {
    const p = puzzle;
    const { w: LW, h: LH } = sizeOf(p);
    if (!pixRef || pixRef.w !== LW || pixRef.h !== LH) pixRef = new Pix(canvas, LW, LH);
    const pix = pixRef;
    const { x: ox, y: oy } = origin();
    const anim = motion.on;
    pix.rect(0, 0, LW, LH, 0);
    // 盤面の枠・格子点
    pix.hl(ox - 1, oy - 1, p.cols * CS + 2, 2);
    pix.hl(ox - 1, oy + p.rows * CS, p.cols * CS + 2, 2);
    pix.vl(ox - 1, oy - 1, p.rows * CS + 2, 2);
    pix.vl(ox + p.cols * CS, oy - 1, p.rows * CS + 2, 2);
    for (let r = 0; r < p.rows; r++) for (let c = 0; c < p.cols; c++) pix.px(ox + c * CS + 6, oy + r * CS + 6, 2);
    // 月（光源）
    const my = oy + p.source * CS + 6;
    pix.fcircle(ox - 11, my, 4, 9);
    pix.fcircle(ox - 9, my - 1, 3, 0);
    // 光：走査中は始点から段階的に延伸
    const tr = trace(p);
    // 盤外の終点は枠線上へ（盤外へ光が突出しない表示）
    const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
    const pts = tr.points.map((q, i) => ({
      x: i === 0 ? ox - 6 : clamp(ox + q.c * CS + 6, ox - 1, ox + p.cols * CS),
      y: clamp(oy + q.r * CS + 6, oy - 1, oy + p.rows * CS)
    }));
    const lens = [0];
    for (let i = 1; i < pts.length; i++) lens.push(lens[i - 1] + Math.abs(pts[i].x - pts[i - 1].x) + Math.abs(pts[i].y - pts[i - 1].y));
    const total = lens[lens.length - 1];
    const k = anim && scanAt ? Math.min(1, Math.ceil(((now - scanAt) / SCAN_MS) * 4) / 4) : 1;
    const reach = total * k;
    const beam = won() ? 9 : 6;
    for (let i = 1; i < pts.length && lens[i - 1] < reach; i++) {
      const a = pts[i - 1],
        b = pts[i];
      const f = Math.min(1, (reach - lens[i - 1]) / Math.max(1, lens[i] - lens[i - 1]));
      const ex = a.x + (b.x - a.x) * f,
        ey = a.y + (b.y - a.y) * f;
      pix.line(a.x, a.y, ex, ey, beam);
      if (won()) pix.line(a.x + (a.y === b.y ? 0 : 1), a.y + (a.y === b.y ? 1 : 0), ex + (a.y === b.y ? 0 : 1), ey + (a.y === b.y ? 1 : 0), beam);
    }
    // 盤面の要素
    p.cells.forEach((cell, i) => {
      if (!cell) return;
      const r = Math.floor(i / p.cols),
        c = i % p.cols;
      const x0 = ox + c * CS,
        y0 = oy + r * CS;
      const hot = cursor?.r === r && cursor?.c === c && !won();
      if (cell.kind === 'rock') {
        pix.rect(x0 + 2, y0 + 3, 8, 7, 3);
        pix.rect(x0 + 3, y0 + 4, 3, 2, 4);
        pix.hl(x0 + 2, y0 + 9, 8, 2);
      } else if (cell.kind === 'lens') {
        const col = won() ? 9 : 5;
        pix.circle(x0 + 6, y0 + 6, 4, col);
        pix.rect(x0 + 5, y0 + 5, 2, 2, won() ? 9 : 6);
        if (won() && anim) {
          const step = Math.min(3, Math.floor((now - winAt) / (WIN_MS / 4)));
          for (let s = 1; s <= step; s++) pix.circle(x0 + 6, y0 + 6, 4 + s * 2, s === step ? 6 : 3, [1, 1]);
        }
      } else {
        const col = hot ? 9 : 5;
        // 回転中：縦・横の中間形を 1 段挿入
        if (anim && turning?.i === i && now - turning.at < TURN_MS) {
          if (cell.m === '/') pix.vl(x0 + 6, y0 + 2, 8, 4);
          else pix.hl(x0 + 2, y0 + 6, 8, 4);
        } else if (cell.m === '/') pix.line(x0 + 2, y0 + 9, x0 + 9, y0 + 2, col);
        else pix.line(x0 + 2, y0 + 2, x0 + 9, y0 + 9, col);
      }
    });
    // 照準（キー操作・ホバー中のマス）
    if (cursor && !won()) {
      const x0 = ox + cursor.c * CS,
        y0 = oy + cursor.r * CS;
      const col = keyboard ? 6 : 3;
      for (const [sx, sy] of [
        [0, 0],
        [1, 0],
        [0, 1],
        [1, 1]
      ]) {
        const cx = x0 + sx * (CS - 1),
          cy = y0 + sy * (CS - 1);
        pix.hl(sx ? cx - 2 : cx, cy, 3, col);
        pix.vl(cx, sy ? cy - 2 : cy, 3, col);
      }
    }
    // 盤面の切替：網点で暗転
    if (wipeAt && anim) {
      const level = Math.min(1, Math.ceil(((now - wipeAt) / WIPE_MS) * 4) / 4);
      pix.dither(0, 0, LW, LH, 'transparent', 0, level);
    }
  }

  function frame(now: number) {
    raf = 0;
    draw(now);
    const busy =
      motion.on &&
      ((scanAt && now - scanAt < SCAN_MS) || (turning && now - turning.at < TURN_MS) || winAt || wipeAt);
    if (busy) raf = requestAnimationFrame(frame);
  }
  const redraw = () => {
    if (!raf) raf = requestAnimationFrame(frame);
  };

  function next() {
    solved += 1;
    if (solved >= PUZZLES_PER_NIGHT) {
      solved = 0;
      night += 1;
    }
    puzzle = generate(night);
    moves = 0;
    // マウス操作の照準は解除（キー操作は盤面内へ収めて継続）
    cursor = keyboard && cursor ? { r: Math.min(cursor.r, puzzle.rows - 1), c: Math.min(cursor.c, puzzle.cols - 1) } : null;
    winAt = 0;
    wipeAt = 0;
    scanAt = performance.now();
    turning = null;
    redraw();
  }

  function flipAt(r: number, c: number) {
    if (won()) return;
    const p = puzzle;
    if (!toggle(p, r, c)) return;
    puzzle = p;
    moves += 1;
    const now = performance.now();
    turning = { i: r * p.cols + c, at: now };
    scanAt = now;
    if (trace(p).hit) {
      const s = scoreOf(p.par, moves, streak);
      score += s.points;
      streak = s.best ? streak + 1 : 0;
      pop = { key: now, points: s.points, best: s.best };
      winAt = now;
      // 命中の表示後に暗転、続けて次の問題
      timer = setTimeout(
        () => {
          wipeAt = performance.now();
          redraw();
          timer = setTimeout(next, motion.on ? WIPE_MS : 0);
        },
        motion.on ? WIN_MS : WIN_MS / 2
      );
    }
    redraw();
  }

  function cellAt(e: PointerEvent): { r: number; c: number } | null {
    const rect = canvas.getBoundingClientRect();
    const lx = ((e.clientX - rect.left) / rect.width) * lw;
    const ly = ((e.clientY - rect.top) / rect.height) * lh;
    const { x: ox, y: oy } = origin();
    const c = Math.floor((lx - ox) / CS),
      r = Math.floor((ly - oy) / CS);
    return r >= 0 && r < puzzle.rows && c >= 0 && c < puzzle.cols ? { r, c } : null;
  }

  function onmove(e: PointerEvent) {
    keyboard = false;
    const hit = cellAt(e);
    const mirror = hit && puzzle.cells[hit.r * puzzle.cols + hit.c]?.kind === 'mirror';
    const nextCursor = mirror ? hit : null;
    if (nextCursor?.r !== cursor?.r || nextCursor?.c !== cursor?.c) {
      cursor = nextCursor;
      redraw();
    }
  }

  function onkey(e: KeyboardEvent) {
    const moveBy: Record<string, [number, number]> = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] };
    if (e.key in moveBy) {
      e.preventDefault();
      keyboard = true;
      const [dr, dc] = moveBy[e.key];
      const cur = cursor ?? { r: puzzle.source, c: 0 };
      cursor = {
        r: Math.min(puzzle.rows - 1, Math.max(0, cur.r + dr)),
        c: Math.min(puzzle.cols - 1, Math.max(0, cur.c + dc))
      };
      redraw();
    } else if ((e.key === 'Enter' || e.key === ' ') && cursor) {
      e.preventDefault();
      flipAt(cursor.r, cursor.c);
    }
  }

  let ro: ResizeObserver | null = null;
  let area = $state({ w: 0, h: 0 });
  /** 表示倍率：表示域へ収まる最大の整数倍（1〜6）。 */
  const dot = $derived(Math.max(1, Math.min(6, Math.floor(Math.min(area.w / lw, area.h / lh)))));
  onMount(() => {
    // contentRect：CSS の zoom・変形の影響を受けない要素自身の寸法
    ro = new ResizeObserver(([e]) => {
      area = { w: e.contentRect.width, h: e.contentRect.height };
    });
    ro.observe(host);
    scanAt = performance.now();
    redraw();
  });
  onDestroy(() => {
    ro?.disconnect();
    if (raf) cancelAnimationFrame(raf);
    clearTimeout(timer);
  });

  // 配色（外観設定）の変更時に再描画
  $effect(() => {
    void palette.version;
    redraw();
  });
</script>

<div class="mp">
  <div class="hud">
    <span class="night" aria-label={t('setup:puzzle_night', { n: night })}>
      <svg class="moon" viewBox="0 0 8 8" aria-hidden="true" shape-rendering="crispEdges">
        <path d="M3 0h3v1H3zM2 1h2v1H2zM1 2h2v4H1zM2 6h2v1H2zM3 7h3v1H3z" />
      </svg>
      {#key night}<span class="num pulse">{night}</span>{/key}
      <span class="pips" aria-hidden="true">
        {#each { length: PUZZLES_PER_NIGHT } as _, i (i)}<i class:on={i < solved}></i>{/each}
      </span>
    </span>
    <span class="moves" aria-label={t('setup:puzzle_moves', { moves, par: puzzle.par })}>
      <svg class="mirror" viewBox="0 0 8 8" aria-hidden="true" shape-rendering="crispEdges">
        <path d="M6 0h2v2H6zM4 2h2v2H4zM2 4h2v2H2zM0 6h2v2H0z" />
      </svg>
      <span class="pips" aria-hidden="true">
        {#each { length: puzzle.par } as _, i (i)}<i class:on={i < moves}></i>{/each}
        {#each { length: Math.min(extra, MAX_EXTRA) } as _, i (i)}<i class="over"></i>{/each}
      </span>
    </span>
    <span class="score" aria-label={t('setup:puzzle_score', { n: score })}>
      {#if mult > 1}<span class="mult">×{mult}</span>{/if}
      <span class="num">{String(score).padStart(6, '0')}</span>
      {#if pop}{#key pop.key}<span class="pop" class:best={pop.best} aria-hidden="true">+{pop.points}</span>{/key}{/if}
    </span>
    {@render tail?.()}
  </div>
  <div class="board" bind:this={host}>
    <canvas
      bind:this={canvas}
      style:width="{lw * dot}px"
      style:height="{lh * dot}px"
      tabindex="0"
      aria-label={t('setup:mini_game')}
      onpointermove={onmove}
      onpointerleave={() => {
        if (!keyboard && cursor) {
          cursor = null;
          redraw();
        }
      }}
      onpointerdown={(e) => {
        const hit = cellAt(e);
        if (hit) flipAt(hit.r, hit.c);
      }}
      onkeydown={onkey}
    ></canvas>
  </div>
</div>

<style>
  .mp {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
    gap: var(--ml-sp-2);
    height: 100%;
    min-height: 0;
  }
  .hud {
    display: flex;
    align-items: center;
    gap: var(--ml-sp-6);
    color: var(--ml-px-cream);
    font-variant-numeric: tabular-nums;
  }
  .hud > span {
    display: inline-flex;
    align-items: center;
    gap: var(--ml-sp-2);
  }
  .score {
    position: relative;
    margin-left: auto;
  }
  svg {
    width: 24px;
    height: 24px;
    fill: var(--ml-px-amber);
  }
  .pips {
    display: inline-flex;
    gap: var(--ml-sp-1);
  }
  .pips i {
    width: 12px;
    height: 12px;
    border: 2px solid var(--ml-px-dim);
  }
  .pips i.on {
    border-color: var(--ml-px-amber);
    background: var(--ml-px-amber);
  }
  .pips i.over {
    border-color: var(--ml-px-red);
    background: var(--ml-px-red);
  }
  .mult {
    color: var(--ml-px-amber);
  }
  .pop {
    position: absolute;
    top: 100%;
    right: 0;
    color: var(--ml-px-mid);
    pointer-events: none;
    animation: rise 640ms steps(4, end) forwards;
  }
  .pop.best {
    color: var(--ml-px-bone);
  }
  .pulse {
    animation: blink 480ms steps(2, end) 2;
  }
  @keyframes rise {
    from {
      transform: translateY(0);
      opacity: 1;
    }
    to {
      transform: translateY(-16px);
      opacity: 0;
    }
  }
  @keyframes blink {
    50% {
      color: var(--ml-px-amber);
    }
  }
  /* 演出停止時：加算表示は省略、夜の明滅は無効 */
  :global(:root:not([data-motion='on'])) .pop {
    display: none;
  }
  :global(:root:not([data-motion='on'])) .pulse {
    animation: none;
  }
  .board {
    display: grid;
    place-items: center;
    min-height: 0;
    overflow: hidden;
  }
  canvas {
    display: block;
    image-rendering: pixelated;
    cursor: pointer;
    outline: none;
  }
  canvas:focus-visible {
    outline: 2px solid var(--ml-px-amber);
    outline-offset: 2px;
  }
</style>
