<script lang="ts">
  import { untrack } from 'svelte';
  import type { CssRect } from '$lib/lens-overlay';
  import {
    bandFont,
    bandWidth,
    hitIndex,
    placeBalloon,
    placeBands,
    placeRuby,
    splitByWeights,
    stackInColumn,
    type Size
  } from '$lib/lens-display';

  /**
   * 原文を遮蔽しない訳文表示（表示形式 `ruby`・`below`・`balloon`、`lens-display.ts`）。
   * ウィンドウ翻訳・ファイル翻訳の共通部品。親要素（原文の範囲、position 指定済）の座標系で描画。
   */
  export type AsideItem = {
    key: string;
    /** 原文の段落（CSS px、親要素基準）。 */
    rect: CssRect;
    text: string;
    /** 原文の行高（CSS px）。訳文帯の文字サイズの基準。 */
    lineHeight: number;
    /** 原文の行（上から順、CSS px）。null：行単位の配置不可（縦書き等、ルビは吹出しへ退避）。 */
    lines: CssRect[] | null;
    /** 原文の文字色・背景色（不明時は null：既定の配色）。 */
    color: string | null;
    background: string | null;
  };

  let {
    mode,
    items,
    obstacles,
    area,
    pointer = null,
    margin = null,
    fontFamily = 'var(--ml-font-plain)',
    weight = null,
    opacity = 1,
    selectable = false,
    zoom = 1,
    onunplaced,
    onextent
  }: {
    mode: 'ruby' | 'below' | 'balloon';
    items: AsideItem[];
    /** 非遮蔽の対象（認識済の全原文）。 */
    obstacles: CssRect[];
    area: Size;
    /** ポインター位置（親要素基準、範囲外：null）。吹出しの対象段落の判定。 */
    pointer?: { x: number; y: number } | null;
    /** 退避用の余白欄（領域の右側の列、`left` は親要素基準）。null：退避先なし。 */
    margin?: { left: number; width: number } | null;
    fontFamily?: string;
    weight?: number | null;
    opacity?: number;
    /** 訳文の選択可（操作モード・ファイル翻訳）。 */
    selectable?: boolean;
    /** 描画先の CSS zoom（本文画面の拡縮）。文字サイズを実寸で確定。 */
    zoom?: number;
    /** 配置不可（退避先なし）の段落数・吹出しの高さ超過の変化。 */
    onunplaced?: (n: number) => void;
    /** 描画の下端（CSS px、親要素基準）。余白欄の帯が領域の下端を超過する場合の表示領域の確保用。 */
    onextent?: (bottom: number) => void;
  } = $props();

  /** 訳文帯の実測の高さ（描画後に確定）。 */
  let heights = $state<Record<string, number>>({});

  const sized = $derived(
    items.map((it) => ({ it, width: bandWidth(it.rect, area), font: bandFont(it.lineHeight * zoom) / zoom }))
  );
  const spots = $derived.by(() => {
    if (mode !== 'below') return null;
    const measured = sized.filter((s) => heights[s.it.key] > 0);
    const placed = placeBands(
      measured.map((s) => ({ source: s.it.rect, size: { width: s.width, height: heights[s.it.key] } })),
      obstacles,
      area
    );
    const out: Record<string, CssRect> = {};
    const rest: { key: string; source: CssRect; height: number }[] = [];
    measured.forEach((s, i) => {
      const p = placed[i];
      if (p) out[s.it.key] = p;
      else rest.push({ key: s.it.key, source: s.it.rect, height: heights[s.it.key] });
    });
    let unplaced = rest.length;
    if (margin && rest.length) {
      // 余白欄：欄の幅で再計測した高さを使用
      const column = stackInColumn(
        rest.map((r) => ({ source: r.source, size: { width: margin.width, height: marginHeights[r.key] ?? r.height } })),
        margin.left,
        4,
        area.height
      );
      rest.forEach((r, i) => (out[r.key] = column[i]));
      unplaced = 0;
    }
    return { out, rest: new Set(rest.map((r) => r.key)), unplaced };
  });
  /** 余白欄の幅での高さ（退避分のみ）。 */
  let marginHeights = $state<Record<string, number>>({});

  let lastExtent = -1;
  $effect(() => {
    const bottom = spots ? Math.max(0, ...Object.values(spots.out).map((r) => r.top + r.height)) : 0;
    if (bottom === lastExtent) return;
    lastExtent = bottom;
    onextent?.(bottom);
  });

  let lastUnplaced = -1;
  $effect(() => {
    const n = (spots?.unplaced ?? 0) + (active && balloonOverflow ? 1 : 0);
    if (n === lastUnplaced) return;
    lastUnplaced = n;
    onunplaced?.(n);
  });

  function measureBand(node: HTMLElement, key: string) {
    const write = () => {
      const h = node.offsetHeight;
      if (heights[key] !== h) heights[key] = h;
    };
    const ro = new ResizeObserver(write);
    ro.observe(node);
    write();
    return { destroy: () => ro.disconnect() };
  }
  function measureColumn(node: HTMLElement, key: string) {
    const write = () => {
      const h = node.offsetHeight;
      if (marginHeights[key] !== h) marginHeights[key] = h;
    };
    const ro = new ResizeObserver(write);
    ro.observe(node);
    write();
    return { destroy: () => ro.disconnect() };
  }
  // 消えた段落の実測値を破棄（長時間の連続読取での累積を回避）
  $effect(() => {
    const keys = new Set(items.map((it) => it.key));
    for (const k of Object.keys(heights)) if (!keys.has(k)) delete heights[k];
    for (const k of Object.keys(marginHeights)) if (!keys.has(k)) delete marginHeights[k];
  });

  /** 行間ルビ：段落単位の配置（余白不足の段落は対象外、吹出しへ退避）。 */
  const ruby = $derived.by(() => {
    if (mode !== 'ruby') return null;
    const out: { it: AsideItem; font: number; parts: { text: string; at: CssRect }[] }[] = [];
    const rest: AsideItem[] = [];
    // 配置済のルビも後続段落の障害物へ追加（段落間のルビの重複を回避）
    const taken = [...obstacles];
    for (const it of items) {
      const layout = it.lines?.length ? placeRuby(it.lines, taken, area, 10 / zoom) : null;
      if (!layout || !it.lines) {
        rest.push(it);
        continue;
      }
      taken.push(...layout.slots);
      const texts = splitByWeights(
        it.text,
        it.lines.map((l) => l.width)
      );
      out.push({
        it,
        font: layout.font,
        parts: layout.slots.map((at, i) => ({ text: texts[i] ?? '', at })).filter((p) => p.text)
      });
    }
    return { out, rest };
  });
  /** ルビ：原文の行幅を超える訳文は横方向へ縮小（下限 0.5 倍）。 */
  type Fit = { width: number; text: string; font: number };
  function fitWidth(node: HTMLElement, fit: Fit) {
    // 訳文・文字サイズの変化でも再計測（引数へ含めて update を発火）
    const apply = ({ width }: Fit) => {
      node.style.transform = '';
      const natural = node.scrollWidth;
      if (natural > width && natural > 0) node.style.transform = `scaleX(${Math.max(0.5, width / natural)})`;
    };
    apply(fit);
    return { update: apply };
  }

  /** 吹出し：ポインター位置の段落（ルビ表示では配置不可の段落のみ）。 */
  const balloonItems = $derived(mode === 'balloon' ? items : mode === 'ruby' ? (ruby?.rest ?? []) : []);
  const hit = $derived(
    pointer ? (balloonItems[hitIndex(balloonItems.map((it) => it.rect), pointer.x, pointer.y)] ?? null) : null
  );
  /**
   * 表示中の吹出しの段落。段落外への移動後も一定時間、吹出し上では継続して維持
   * （吹出しへのポインター移動・訳文の選択を可能化）。
   */
  let activeKey = $state<string | null>(null);
  const BALLOON_KEEP_MS = 400;
  let dropTimer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    const h = hit;
    const p = pointer;
    const at = untrack(() => balloonAt);
    clearTimeout(dropTimer);
    if (h) {
      activeKey = h.key;
      return;
    }
    if (!untrack(() => activeKey)) return;
    if (p && at && hitIndex([at], p.x, p.y) === 0) return;
    dropTimer = setTimeout(() => (activeKey = null), BALLOON_KEEP_MS);
  });
  $effect(() => () => clearTimeout(dropTimer));
  const active = $derived(activeKey ? (balloonItems.find((it) => it.key === activeKey) ?? null) : null);
  let balloonSize = $state<Size>({ width: 0, height: 0 });
  /** 吹出しの訳文が領域の高さを超過（超過分は吹出し内で縦スクロール、退避先へも表示）。 */
  let balloonOverflow = $state(false);
  const balloonAt = $derived(
    active && balloonSize.width > 0 ? placeBalloon(active.rect, balloonSize, obstacles, area) : null
  );
  function measureBalloon(node: HTMLElement) {
    const write = () => {
      const s = { width: node.offsetWidth, height: node.offsetHeight };
      if (s.width !== balloonSize.width || s.height !== balloonSize.height) balloonSize = s;
      const over = node.scrollHeight > node.clientHeight + 1;
      if (over !== balloonOverflow) balloonOverflow = over;
    };
    const ro = new ResizeObserver(write);
    ro.observe(node);
    write();
    return { destroy: () => ro.disconnect() };
  }

  const tone = (it: AsideItem) =>
    `color: ${it.color ?? '#f4f4f5'}; background: ${it.background ?? 'rgba(24, 24, 28, 0.92)'};`;
</script>

{#if spots}
  {#each sized as s (s.it.key)}
    {@const at = spots.out[s.it.key]}
    {@const inColumn = spots.rest.has(s.it.key) && !!margin}
    <!-- 計測用（不可視）：段落の幅での高さ -->
    <div
      class="band measure"
      aria-hidden="true"
      style="width: {s.width}px; font-size: {s.font}px; font-family: {fontFamily}; font-weight: {weight ?? 'normal'};"
      use:measureBand={s.it.key}
    >
      {s.it.text}
    </div>
    {#if inColumn && margin}
      <div
        class="band measure"
        aria-hidden="true"
        style="width: {margin.width}px; font-size: {s.font}px; font-family: {fontFamily}; font-weight: {weight ?? 'normal'};"
        use:measureColumn={s.it.key}
      >
        {s.it.text}
      </div>
    {/if}
    {#if at}
      <div
        class="band"
        class:selectable
        style="left: {at.left}px; top: {at.top}px; width: {at.width}px; min-height: {at.height}px;
               font-size: {s.font}px; font-family: {fontFamily}; font-weight: {weight ?? 'normal'};
               opacity: {opacity}; {tone(s.it)}"
      >
        {s.it.text}
      </div>
    {/if}
  {/each}
{/if}

{#if ruby}
  {#each ruby.out as r (r.it.key)}
    {#each r.parts as p, i (i)}
      <div
        class="ruby"
        class:selectable
        style="left: {p.at.left}px; top: {p.at.top}px; width: {p.at.width}px; height: {p.at.height}px;
               font-size: {r.font}px; font-family: {fontFamily}; font-weight: {weight ?? 'normal'}; opacity: {opacity};
               --ink: {r.it.color ?? '#f4f4f5'}; --halo: {r.it.background ?? 'rgba(24, 24, 28, 0.9)'};"
      >
        <span use:fitWidth={{ width: p.at.width, text: p.text, font: r.font }}>{p.text}</span>
      </div>
    {/each}
  {/each}
{/if}

{#if active}
  <div
    class="mark"
    style="left: {active.rect.left}px; top: {active.rect.top}px; width: {active.rect.width}px; height: {active.rect.height}px;"
    aria-hidden="true"
  ></div>
  <div
    class="balloon"
    class:selectable
    class:measuring={!balloonAt}
    style="left: {balloonAt?.left ?? 0}px; top: {balloonAt?.top ?? 0}px; max-width: {Math.min(420 / zoom, area.width)}px; max-height: {area.height}px; font-size: {14 / zoom}px;
           font-family: {fontFamily}; font-weight: {weight ?? 'normal'}; opacity: {opacity};"
    use:measureBalloon
  >
    {active.text}
  </div>
{/if}

<style>
  .band,
  .balloon {
    position: absolute;
    box-sizing: border-box;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    line-height: 1.35;
    pointer-events: none;
  }
  .band {
    padding: 1px 6px 1px 8px;
    border-left: 3px solid var(--ml-accent, rgb(139, 92, 246));
    border-radius: 2px;
  }
  .band.measure {
    visibility: hidden;
    left: 0;
    top: 0;
  }
  .balloon {
    overflow-y: auto;
    padding: 8px 10px;
    border-radius: 6px;
    color: #f4f4f5;
    background: rgba(24, 24, 28, 0.94);
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
  }
  .balloon.measuring {
    visibility: hidden;
  }
  .selectable {
    pointer-events: auto;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
  }
  /* 行間ルビ：原文の文字色へ強調色を混合、背景色の縁取りで判読性を確保 */
  .ruby {
    position: absolute;
    box-sizing: border-box;
    overflow: visible;
    white-space: nowrap;
    line-height: 1.15;
    pointer-events: none;
    color: color-mix(in srgb, var(--ink) 70%, var(--ml-accent, rgb(139, 92, 246)));
    text-shadow:
      0 0 2px var(--halo),
      0 0 2px var(--halo);
  }
  .ruby.selectable {
    pointer-events: auto;
  }
  .ruby span {
    display: inline-block;
    transform-origin: left center;
  }
  /* 吹出し対象の段落：半透明の強調（原文は非遮蔽） */
  .mark {
    position: absolute;
    pointer-events: none;
    border-radius: 3px;
    background: color-mix(in srgb, var(--ml-accent, rgb(139, 92, 246)) 18%, transparent);
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--ml-accent, rgb(139, 92, 246)) 70%, transparent);
  }
</style>
