<script lang="ts">
  /**
   * 図標ボタン＋展開メニュー（3 点リーダー等）。項目の書式は右クリックメニューと共通（`ContextItem`）。
   */
  import { tick } from 'svelte';
  import type { Icon as IconType } from 'lucide-svelte';
  import type { ContextItem, MenuAction } from '$lib/context-menu';
  import StatusDetail from '$lib/components/StatusDetail.svelte';

  let {
    icon: Icon,
    title,
    label,
    items,
    buttonClass = 'sbtn icon neutral',
    iconClass = 'h-3.5 w-3.5',
    align = 'right',
    current,
    fill = false,
    header
  }: {
    icon: typeof IconType;
    title: string;
    /** ボタンの表示文字列（未指定：図標のみ）。 */
    label?: string;
    items: ContextItem[];
    buttonClass?: string;
    iconClass?: string;
    /** メニューの揃え位置（ボタンの右端・左端）。 */
    align?: 'left' | 'right';
    /** 選択中の項目の ID（強調表示）。 */
    current?: string;
    /** 選択肢の切替用：文字列の後に図標、幅の不足時は文字列を省略表示。 */
    fill?: boolean;
    /** 上端の一覧全体の操作（`label`：対象の名称、操作は右寄せ、破壊的操作は右端へ分離）。 */
    header?: { label: string; actions: MenuAction[] };
  } = $props();

  let open = $state(false);

  /** 表形式（補足・行の操作あり）：名称・補足・操作を列で整列（行の状態に依存しない位置）。 */
  const details = $derived(Math.max(0, ...items.map((i) => i.detail?.length ?? 0)));
  const acts = $derived(Math.max(0, header?.actions.length ?? 0, ...items.map((i) => i.actions?.length ?? 0)));
  const table = $derived(details + acts > 0);
  const columns = $derived(`minmax(0, max-content)${' max-content'.repeat(details + acts)}`);
  let root = $state<HTMLDivElement | null>(null);
  let list = $state<HTMLDivElement | null>(null);

  const buttons = () => [...(list?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? [])];

  /** メニューの最大高（ボタンの下端からウィンドウの下端まで、上限 60vh）。超過分はメニュー内のスクロール。 */
  let maxHeight = $state<number | null>(null);

  async function toggle() {
    open = !open;
    if (!open) return;
    const bottom = root?.getBoundingClientRect().bottom ?? 0;
    maxHeight = Math.max(96, Math.min(window.innerHeight * 0.6, window.innerHeight - bottom - 12));
    await tick();
    // 選択中の項目（無い場合は先頭の項目）へフォーカス
    (list?.querySelector<HTMLButtonElement>('button.current') ?? list?.querySelector<HTMLButtonElement>('[role=menuitem]:not(:disabled)') ?? buttons()[0])?.focus();
  }

  function close(refocus = false) {
    open = false;
    if (refocus) root?.querySelector<HTMLButtonElement>('button')?.focus();
  }

  async function run(item: ContextItem) {
    close(true);
    await item.run?.();
  }

  /** アイコンボタンの実行（メニューは維持、状態の変化を表示）。 */
  async function act(action: MenuAction) {
    await action.run();
  }

  function onKeyDown(e: KeyboardEvent) {
    if (!open) return;
    if (e.key === 'Escape') {
      close(true);
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      const all = buttons();
      const at = all.indexOf(document.activeElement as HTMLButtonElement);
      const dir = e.key === 'ArrowDown' ? 1 : -1;
      all[(at + dir + all.length) % all.length]?.focus();
    } else {
      return;
    }
    e.preventDefault();
  }

  function onPointerDown(e: PointerEvent) {
    if (open && !root?.contains(e.target as Node)) close();
  }
</script>

<svelte:window onpointerdowncapture={onPointerDown} onblur={() => close()} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="relative {fill ? 'min-w-0' : 'shrink-0'}" bind:this={root} onkeydown={onKeyDown}>
  <button
    class="{buttonClass} {fill ? 'fill' : ''}"
    aria-haspopup="menu"
    aria-expanded={open}
    {title}
    aria-label={title}
    onclick={toggle}
  >
    {#if fill}
      <span class="truncate">{label}</span><Icon class="{iconClass} shrink-0" />
    {:else}
      <Icon class={iconClass} />{#if label}{label}{/if}
    {/if}
  </button>
  {#if open}
    <div
      class="menu text-sm"
      class:left={align === 'left'}
      class:table
      style:grid-template-columns={table ? columns : undefined}
      style:--main-span={1 + details}
      style:max-height={maxHeight == null ? undefined : `${maxHeight}px`}
      role="menu"
      aria-label={title}
      bind:this={list}
    >
      {#if header?.actions.some((a) => !a.hidden)}
        <div class="head" data-part="menu-header">
          <span class="text-ink-muted">{header.label}</span>
          {#each header.actions as action (action.id)}
            {@render actionButton(action)}
          {/each}
        </div>
        <div class="sep" role="separator"></div>
      {/if}
      {#each items as item (item.id)}
        {#if item.separator}<div class="sep" role="separator"></div>{/if}
        {#snippet entry()}
          <button
            type="button"
            role="menuitem"
            class:danger={item.danger}
            class:current={item.id === current}
            aria-current={item.id === current ? 'true' : undefined}
            disabled={item.enabled === false}
            onclick={() => run(item)}
          >
            {#if table}
              <span class="truncate">{item.label}</span>
              {#each Array.from({ length: details }, (_, i) => i) as i (i)}
                <span class="detail"><StatusDetail detail={item.detail?.[i] ?? null} /></span>
              {/each}
            {:else}
              {item.label}
            {/if}
          </button>
        {/snippet}
        {#if item.actions?.length}
          <div class="row" data-part="menu-row">
            {@render entry()}
            {#each item.actions as action (action.id)}
              {@render actionButton(action)}
            {/each}
          </div>
        {:else}
          {@render entry()}
        {/if}
      {/each}

    </div>
  {/if}
</div>

{#snippet actionButton(action: MenuAction)}
  <button
    type="button"
    class="act"
    class:destructive={action.danger}
    class:hidden-slot={action.hidden}
    disabled={action.hidden}
    aria-hidden={action.hidden ? 'true' : undefined}
    title={action.hidden ? undefined : action.label}
    aria-label={action.label}
    data-action={action.id}
    onclick={() => act(action)}
  >
    <action.icon class="h-3.5 w-3.5" />
  </button>
{/snippet}

<style>
  .menu {
    position: absolute;
    right: 0;
    top: calc(100% + var(--ml-sp-1));
    z-index: 40;
    min-width: 128px;
    padding: var(--ml-sp-1);
    display: flex;
    flex-direction: column;
    background: var(--ml-surface-elevated);
    color: var(--ml-ink);
    border: var(--ml-border-width, 1px) solid var(--ml-border);
    border-radius: var(--ml-radius-sm);
    box-shadow: var(--ml-shadow);
    max-height: 60vh;
    overflow-y: auto;
  }
  .menu.left {
    left: 0;
    right: auto;
    /* 一覧（名称・状態・操作）の行の省略を抑止：内容幅、上限は max-width */
    width: max-content;
    min-width: min(28rem, 90vw);
    max-width: min(48rem, 90vw);
  }
  .menu .row {
    display: flex;
    flex-shrink: 0;
    align-items: center;
  }
  .menu .row > button:first-child {
    flex: 1;
    min-width: 0;
  }
  .menu .head {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    padding-left: var(--ml-sp-4);
  }
  .menu .head > span {
    flex: 1;
  }
  /* 破壊的操作：直前の操作との間隔で誤操作を抑止 */
  .menu .row > .act.destructive,
  .menu .head > .act.destructive {
    margin-left: var(--ml-sp-3);
  }
  .menu .act.hidden-slot {
    visibility: hidden;
  }
  .menu button.act {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: var(--ml-sp-1) var(--ml-sp-2);
    color: var(--ml-ink-muted);
  }
  .menu button.act:hover,
  .menu button.act:focus-visible {
    color: var(--ml-accent);
  }
  .menu button.act.destructive:hover,
  .menu button.act.destructive:focus-visible {
    color: var(--ml-px-red, #ef4444);
  }
  .menu button {
    /* 最大高の超過時はメニュー内のスクロール（項目の縮小なし） */
    flex-shrink: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* 表形式：行・見出し・区切線は全列へ、名称と補足は親の列を共用（subgrid） */
  .menu.table {
    display: grid;
    column-gap: var(--ml-sp-4);
  }
  .menu.table > * {
    grid-column: 1 / -1;
  }
  .menu.table > .row,
  .menu.table > .head {
    display: grid;
    grid-template-columns: subgrid;
  }
  .menu.table > .row > button:first-child,
  .menu.table > .head > span {
    grid-column: 1 / span var(--main-span);
  }
  .menu.table > .row > button:first-child,
  .menu.table > button {
    display: grid;
    grid-template-columns: subgrid;
    align-items: center;
  }
  .menu.table > button > .truncate {
    grid-column: 1 / -1;
  }
  .menu .detail {
    display: inline-flex;
    color: var(--ml-ink-muted);
  }
  .menu button.current {
    color: var(--ml-accent);
    box-shadow: inset 2px 0 0 var(--ml-accent);
  }
  .fill {
    max-width: 100%;
  }
  button {
    padding: var(--ml-sp-1) var(--ml-sp-4);
    text-align: left;
    white-space: nowrap;
    border-radius: var(--ml-radius-sm);
    outline: none;
  }
  button:hover:not(:disabled),
  button:focus-visible {
    background: var(--ml-accent-soft);
  }
  button.danger:not(:disabled) {
    color: var(--ml-px-red, #ef4444);
  }
  button:disabled {
    color: var(--ml-ink-faint);
  }
  .sep {
    height: 2px;
    margin: var(--ml-sp-1) 0;
    background: var(--ml-border);
  }
</style>
