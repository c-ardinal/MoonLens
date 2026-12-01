<script lang="ts">
  import { t } from '$lib/i18n';
  import { tooltip } from '$lib/tooltip';
  import { onMount, type Snippet } from 'svelte';
  import { ChevronDown, EllipsisVertical } from 'lucide-svelte';
  import { planBar, type BarPlan } from '$lib/title-bar';
  import type { BarButton, BarItem, BarSelect } from '$lib/title-bar-items';
  import Switch from './Switch.svelte';

  /**
   * 翻訳ウィンドウ（ウィンドウ翻訳・音声翻訳）共通のタイトルバー。左寄せ：操作、中央：見出し（lead）、
   * 右寄せ：設定・ウィンドウ操作。各側は分類単位で整列し、分類の境界へ区切り線。幅の不足時は保持順位の
   * 低い項目から縦メニューへ収納。高さは 32px 固定（ウィンドウ翻訳：lens::HEADER_CSS）。
   */
  let {
    items,
    label,
    lead,
    children,
    menuOpen = $bindable(false),
    concealed = false,
    locked = false,
    el = $bindable()
  }: {
    items: BarItem[];
    /** 操作群の名称（読上用）。 */
    label: string;
    /** 見出し（中央）。 */
    lead?: Snippet;
    /** タイトルバー直下へ表示するメニュー等（タイトルバーが配置の基準）。 */
    children?: Snippet;
    /** 縦メニューの表示中（表示中はウィンドウ本体でのマウス操作の受付が必要）。 */
    menuOpen?: boolean;
    /** 非表示（自動非表示モード）：寸法は維持し、背面を透視。 */
    concealed?: boolean;
    /** ピン留め中：ドラッグによる移動を無効化。 */
    locked?: boolean;
    el?: HTMLElement;
  } = $props();

  /** ドラッグ領域の指定（ピン留め中は属性なし）。 */
  const drag = $derived(locked ? undefined : '');

  /** 区切り線の占有幅（px、CSS の .sep の幅・左右余白と同値）。 */
  const SEP = 1 + 4 * 2;
  /** 左右の項目間の最小幅（ドラッグ領域の確保、CSS の .gap の min-width と同値）。 */
  const MID = 16;

  let rowEl: HTMLDivElement;
  let leftEl: HTMLDivElement;
  let rightEl: HTMLDivElement;
  let midEl: HTMLDivElement;
  /** 見出しの最大幅（ウィンドウ幅の中央を基準に、左右の項目と重ならない幅）。 */
  let midMax = $state(0);
  /** 見出しの全体が収まる場合のみ表示（断片的な省略表記の回避）。 */
  let midShown = $state(false);

  /** 見出しはウィンドウ幅の中央：左右のうち幅の大きい側の項目幅を両側から除外した幅が上限。 */
  function centre() {
    if (!rowEl || !leftEl || !rightEl || !midEl) return;
    const row = rowEl.getBoundingClientRect();
    const items = (side: HTMLElement) =>
      [...side.children].filter((c) => !c.classList.contains('off') && (c as HTMLElement).offsetWidth > 0);
    const left = Math.max(0, ...items(leftEl).map((c) => c.getBoundingClientRect().right - row.left));
    const right = Math.max(0, ...items(rightEl).map((c) => row.right - c.getBoundingClientRect().left));
    // 見出しと項目の間隔（両側 8px）
    midMax = Math.max(0, row.width - 2 * (Math.max(left, right) + 8));
    const need = Math.max(0, ...[...midEl.children].map((c) => (c as HTMLElement).scrollWidth));
    midShown = need > 0 && need <= midMax;
  }
  let plan = $state<BarPlan>({ visible: [], sepBefore: [] });
  const shownAt = (i: number) => plan.visible[i] ?? items[i]?.kind !== 'more';
  /** 縦メニューへ収納中の項目（表示順）と、直前の区切り線の有無。 */
  const hidden = $derived.by(() => {
    const out: { item: BarButton | BarSelect; sep: boolean }[] = [];
    let group: number | null = null;
    items.forEach((it, i) => {
      if (it.kind === 'more' || shownAt(i)) return;
      out.push({ item: it, sep: group !== null && group !== it.group });
      group = it.group;
    });
    return out;
  });
  const overflow = $derived(hidden.length > 0);

  function measure() {
    if (!rowEl) return;
    const widths = [...rowEl.querySelectorAll<HTMLElement>('[data-slot]')].map((e) => e.offsetWidth);
    if (widths.length !== items.length) return;
    const next = planBar(
      items.map((it, i) => ({
        width: widths[i],
        side: it.side,
        group: it.group,
        keep: it.keep ?? Number.POSITIVE_INFINITY,
        more: it.kind === 'more',
        menu: it.menu
      })),
      rowEl.clientWidth - MID,
      SEP
    );
    const same =
      next.visible.length === plan.visible.length &&
      next.visible.every((v, i) => v === plan.visible[i]) &&
      next.sepBefore.every((v, i) => v === plan.sepBefore[i]);
    if (!same) plan = next;
    queueMicrotask(centre);
  }

  onMount(() => {
    const ro = new ResizeObserver(measure);
    ro.observe(rowEl);
    const co = new ResizeObserver(centre);
    co.observe(leftEl);
    co.observe(rightEl);
    co.observe(midEl);
    return () => {
      ro.disconnect();
      co.disconnect();
    };
  });
  // 項目の幅が変化する更新（言語名・音源名など）の後に再計測
  $effect(() => {
    void items;
    measure();
  });
  $effect(() => {
    if (!overflow) menuOpen = false;
  });

  function outside(e: PointerEvent) {
    if (menuOpen && !(e.target as Element | null)?.closest?.('.wtb-menu, .wtb-more')) menuOpen = false;
  }

  /** 縦メニュー内の ON/OFF 切替は連続操作のためメニューを維持、他の操作は実行後に終了。 */
  function run(b: BarButton, fromMenu: boolean) {
    b.run();
    if (fromMenu && !b.toggle) menuOpen = false;
  }
</script>

<svelte:window onpointerdown={outside} onblur={() => (menuOpen = false)} />

{#snippet select(s: BarSelect, inMenu: boolean)}
  <label class={inMenu ? 'mi sel-row' : 'tb sel-row'} use:tooltip={{ head: s.label, body: s.help }}>
    {#if inMenu}<s.icon class="h-4 w-4" /><span class="lb">{s.label}</span>{:else if s.prefix}<s.prefix
        class="h-3 w-3 flex-none opacity-70"
        aria-hidden="true"
      />{/if}
    <span class="sel">
      <select
        aria-label={s.label}
        style="width: calc({s.widthEm}em + 2px)"
        value={s.value}
        onchange={(e) => s.onchange((e.currentTarget as HTMLSelectElement).value)}
      >
        {#each s.options as o (o.value)}
          <option value={o.value}>{o.label}</option>
        {/each}
      </select>
      <ChevronDown class="h-3 w-3 opacity-70" />
    </span>
  </label>
{/snippet}

{#snippet slot(it: BarItem, i: number)}
  {#if plan.sepBefore[i]}<span class="sep" aria-hidden="true"></span>{/if}
  {#if it.kind === 'select'}
    <span class="item" class:off={!shownAt(i)} data-slot data-action={it.key}>{@render select(it, false)}</span>
  {:else if it.kind === 'more'}
    <button
      class="tb wtb-more"
      class:off={!shownAt(i)}
      data-slot
      aria-haspopup="menu"
      aria-expanded={menuOpen}
      aria-pressed={menuOpen}
      onclick={() => (menuOpen = !menuOpen)}
      use:tooltip={t('lens-actions:more_actions')}
    >
      <EllipsisVertical class="h-4 w-4" />
    </button>
  {:else}
    <button
      class="tb"
      class:text={!!it.text}
      class:off={!shownAt(i)}
      data-slot
      data-action={it.key}
      aria-pressed={it.popup ? undefined : it.pressed}
      aria-haspopup={it.popup ? 'menu' : undefined}
      aria-expanded={it.popup ? it.pressed : undefined}
      aria-label={it.label}
      disabled={it.disabled}
      onclick={() => run(it, false)}
      use:tooltip={{ head: it.title, body: it.help }}
    >
      <it.icon class="h-4 w-4 flex-none {it.spin ? 'animate-spin' : ''}" />
      {#if it.text}<span class="tx">{it.text}</span>{/if}
      {#if it.popup}<ChevronDown class="chev h-3 w-3 flex-none" />{/if}
    </button>
  {/if}
{/snippet}

<header class="wtb" class:wtb-hidden={concealed} bind:this={el} data-tauri-drag-region={drag}>
  <div class="row" bind:this={rowEl} role="group" aria-label={label} data-tauri-drag-region={drag}>
    <div class="side" bind:this={leftEl} data-tauri-drag-region={drag}>
      {#each items as it, i (it.key)}
        {#if it.side === 0}{@render slot(it, i)}{/if}
      {/each}
    </div>
    <div class="gap" data-tauri-drag-region={drag}></div>
    <div class="side right" bind:this={rightEl} data-tauri-drag-region={drag}>
      {#each items as it, i (it.key)}
        {#if it.side === 1}{@render slot(it, i)}{/if}
      {/each}
    </div>
  </div>

  <!-- 見出し：ウィンドウ幅の中央（左右の項目数に非依存） -->
  <div
    class="mid"
    class:shown={midShown}
    bind:this={midEl}
    style="max-width: {midMax}px"
    data-tauri-drag-region={drag}
  >
    {@render lead?.()}
  </div>

  {#if menuOpen && overflow}
    <div class="wtb-menu" role="menu" aria-label={t('lens-actions:more_actions')}>
      {#each hidden as { item: it, sep } (it.key)}
        {#if sep}<span class="msep" role="separator"></span>{/if}
        {#if it.kind === 'select'}
          {@render select(it, true)}
        {:else}
          <button
            class="mi"
            data-action={it.key}
            class:sw-row={it.toggle}
            role={it.pressed === undefined || it.popup ? 'menuitem' : 'menuitemcheckbox'}
            aria-checked={it.popup ? undefined : it.pressed}
            disabled={it.disabled}
            onclick={() => run(it, true)}
            use:tooltip={{ head: it.title, body: it.help }}
          >
            <it.icon class="h-4 w-4 {it.spin ? 'animate-spin' : ''}" /><span class="lb">{it.text ?? it.label}</span>
            {#if it.toggle}<Switch on={!!it.pressed} />{/if}
          </button>
        {/if}
      {/each}
    </div>
  {/if}
  {@render children?.()}
</header>

<style>
  .wtb {
    /* 縦メニュー・吸着メニュー等の配置基準 */
    position: relative;
    box-sizing: border-box;
    height: 32px;
    flex: none;
    display: flex;
    align-items: center;
    padding: 0 4px;
    background: rgba(24, 24, 28, 0.92);
    border-radius: 8px 8px 0 0;
    user-select: none;
    color: #f4f4f5;
    /* 縦メニューを本文・字幕行・リサイズ部より前面へ */
    z-index: 5;
  }
  /* 自動非表示：高さは維持（翻訳範囲・字幕位置の不変） */
  .wtb.wtb-hidden,
  .wtb.wtb-hidden .mid.shown {
    visibility: hidden;
  }
  /* 左側・ドラッグ領域・右側。余白はウィンドウのドラッグ領域。 */
  .row {
    flex: 1 1 0;
    min-width: 0;
    align-self: stretch;
    display: flex;
    align-items: center;
  }
  .side {
    position: relative;
    flex: none;
    align-self: stretch;
    display: flex;
    align-items: center;
  }
  .gap {
    flex: 1 1 0;
    min-width: 16px;
    align-self: stretch;
  }
  /* 見出し：タイトルバー（ウィンドウ幅）の中央。左右の項目と重なる幅では非表示。
     マウス操作は背面のドラッグ領域へ透過。 */
  .mid {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 50%;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    overflow: hidden;
    pointer-events: none;
    visibility: hidden;
  }
  .mid.shown {
    visibility: visible;
  }
  .sep {
    flex: none;
    width: 1px;
    height: 16px;
    margin: 0 4px;
    background: rgba(255, 255, 255, 0.18);
  }
  .item {
    flex: none;
    display: inline-flex;
  }
  /* 縦メニューへ収納中の項目：幅の計測用に配置は維持し、表示・操作の対象から除外。
     絶対配置の縮小を防止し、表示時と同一の幅で計測 */
  .off {
    position: absolute;
    left: 0;
    top: 0;
    width: max-content;
    visibility: hidden;
    pointer-events: none;
  }
  .tb {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border-radius: 6px;
    padding: 4px;
    font-size: 11px;
    white-space: nowrap;
    transition: background 120ms;
  }
  /* 名称併記のボタン（音源選択など）：名称は最大 12em、超過分は省略表記 */
  .tb.text {
    padding: 4px 8px;
    background: rgba(255, 255, 255, 0.08);
  }
  .tx {
    max-width: 12em;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .tb :global(.chev) {
    opacity: 0.7;
  }
  .tb:hover:not(:disabled),
  .mi:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.12);
  }
  .tb[aria-pressed='true'],
  .tb[aria-expanded='true'],
  .mi[aria-checked='true'] {
    background: color-mix(in srgb, var(--ml-accent) 45%, transparent);
  }
  .tb:disabled,
  .mi:disabled {
    opacity: 0.4;
  }
  .sel {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  /* 独自描画。選択肢は文字色・背景色を対で指定（背景色なしでは OS の配色設定の既定色となり、
     暗色設定で文字が判読不可） */
  .sel-row select {
    appearance: none;
    -webkit-appearance: none;
    background: transparent;
    color: inherit;
    border: none;
    outline: none;
    font: inherit;
    cursor: pointer;
    padding: 0;
  }
  .sel-row select option {
    color: #111;
    background-color: #fff;
  }
  /* 縦メニュー：タイトルバー直下の右端。ウィンドウの高さ不足時は内部スクロール。 */
  .wtb-menu {
    position: absolute;
    top: calc(100% + 4px);
    right: 4px;
    z-index: 10;
    display: flex;
    flex-direction: column;
    min-width: min(148px, calc(100vw - 8px));
    max-width: calc(100vw - 8px);
    /* ウィンドウの高さ − タイトルバー（32px）− 上下の余白 */
    max-height: calc(100vh - 40px);
    box-sizing: border-box;
    overflow-y: auto;
    border-radius: 8px;
    padding: 4px;
    background: rgb(24, 24, 28);
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.4);
  }
  .msep {
    flex: none;
    height: 1px;
    margin: 4px;
    background: rgba(255, 255, 255, 0.14);
  }
  .mi {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    border-radius: 6px;
    padding: 4px 8px;
    font-size: 12px;
    text-align: left;
    white-space: nowrap;
    transition: background 120ms;
  }
  .mi :global(svg) {
    flex: none;
  }
  .mi.sel-row .sel {
    margin-left: auto;
  }
  /* ON/OFF：状態は右端のスイッチで表示（行の強調表示なし） */
  .mi.sw-row {
    gap: 8px;
  }
  .mi.sw-row .lb {
    flex: 1;
    margin-right: 12px;
  }
  .mi.sw-row[aria-checked='true'] {
    background: transparent;
  }
  .mi.sw-row[aria-checked='true']:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.12);
  }
</style>
