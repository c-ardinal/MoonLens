<script lang="ts">
  import { t } from '$lib/i18n';
  import { tick } from 'svelte';
  import { allowsDrag, editableOf, menuItemsFor, runEditAction } from '$lib/webview-guard';
  import { takeContextItems, type ContextItem } from '$lib/context-menu';

  // 全ウィンドウ共通：組込ブラウザの標準メニューを抑止し、編集操作の専用メニューを表示。
  // 要素固有の項目（`offerContextItems`）の提示時は当該項目を表示。
  let items = $state<ContextItem[]>([]);
  let pos = $state({ x: 0, y: 0 });
  let active = $state(-1);
  let menu = $state<HTMLDivElement | null>(null);
  /** 子メニュー：展開中の親項目の位置（-1：なし）と、子メニュー内の選択位置。 */
  let sub = $state(-1);
  let subActive = $state(-1);
  let subMenu = $state<HTMLDivElement | null>(null);
  let subPos = $state({ x: 0, y: 0 });
  const children = $derived(sub >= 0 ? (items[sub]?.children ?? []) : []);
  /** 要素固有の項目を表示中。 */
  let custom = $state(false);

  const open = $derived(items.length > 0);

  function close() {
    items = [];
    active = -1;
    closeSub();
  }

  async function onContextMenu(e: MouseEvent) {
    // 提示項目は今回の右クリック限り（未使用でも破棄）。
    const offered = takeContextItems();
    // 開発時のみ：Shift + 右クリックで標準メニュー（要素検証用）。
    if (import.meta.env.DEV && e.shiftKey) return;
    e.preventDefault();
    if (menu?.contains(e.target as Node)) return;
    custom = offered !== null;
    if (offered) {
      items = offered;
    } else {
      const target = editableOf(e.target);
      items = menuItemsFor(e.target, window.getSelection()?.toString() ?? '').map((m) => ({
        id: m.action,
        label: m.label,
        enabled: m.enabled,
        run: () => runEditAction(m.action, target)
      }));
    }
    if (!items.length) return close();
    active = -1;
    pos = { x: e.clientX, y: e.clientY };
    await tick();
    if (!menu) return;
    // 画面端：ウィンドウ内へ補正。
    const r = menu.getBoundingClientRect();
    pos = {
      x: Math.max(0, Math.min(pos.x, window.innerWidth - r.width)),
      y: Math.max(0, Math.min(pos.y, window.innerHeight - r.height))
    };
  }

  function onDragStart(e: DragEvent) {
    if (!allowsDrag(e.target)) e.preventDefault();
  }

  const enabled = (item: ContextItem) => item.enabled !== false;

  async function run(item: ContextItem, i = -1) {
    if (!enabled(item)) return;
    if (item.children) return openSub(i, true);
    close();
    await item.run?.();
  }

  function closeSub() {
    sub = -1;
    subActive = -1;
  }

  /** 親項目の右側へ子メニューを展開（右端の超過時は左側）。`focus`：先頭の子項目を選択（キー操作）。 */
  async function openSub(i: number, focus: boolean) {
    if (i < 0 || !items[i]?.children?.length) return closeSub();
    if (sub !== i) subActive = -1;
    sub = i;
    if (focus) subActive = next(items[i].children!, -1, 1);
    await tick();
    const row = menu?.querySelectorAll<HTMLElement>('[role="menuitem"]')[i]?.getBoundingClientRect();
    const r = subMenu?.getBoundingClientRect();
    if (!row || !r) return;
    const right = row.right + 4;
    subPos = {
      x: right + r.width <= window.innerWidth ? right : Math.max(0, row.left - 4 - r.width),
      y: Math.max(0, Math.min(row.top - 4, window.innerHeight - r.height))
    };
  }

  /** `from` の次の有効項目（無ければ `from`）。 */
  function next(list: ContextItem[], from: number, dir: 1 | -1): number {
    const n = list.length;
    for (let k = 1; k <= n; k++) {
      const at = (from + dir * k + n * 2) % n;
      if (enabled(list[at])) return at;
    }
    return from;
  }

  function step(dir: 1 | -1) {
    if (subActive >= 0) subActive = next(children, subActive, dir);
    else active = active < 0 ? next(items, -1, 1) : next(items, active, dir);
  }

  // フォーカスは編集欄に維持（選択範囲の保持）。キー操作はウィンドウ側で先取。
  function onKeyDown(e: KeyboardEvent) {
    if (!open) return;
    const inSub = subActive >= 0;
    if (e.key === 'Escape') {
      if (inSub) closeSub();
      else close();
    }
    else if (e.key === 'ArrowDown') step(1);
    else if (e.key === 'ArrowUp') step(-1);
    else if (e.key === 'ArrowLeft' && inSub) closeSub();
    else if (e.key === 'ArrowRight' && !inSub && active >= 0) openSub(active, true);
    else if (e.key === 'Enter' && inSub) run(children[subActive]);
    else if (e.key === 'Enter' && active >= 0) run(items[active], active);
    else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      /* 子メニューのない位置：無操作 */
    } else return close();
    e.preventDefault();
    e.stopPropagation();
  }

  function onPointerDown(e: PointerEvent) {
    if (open && !menu?.contains(e.target as Node) && !subMenu?.contains(e.target as Node)) close();
  }
</script>

<svelte:window
  oncontextmenu={onContextMenu}
  ondragstartcapture={onDragStart}
  onkeydowncapture={onKeyDown}
  onpointerdowncapture={onPointerDown}
  onblur={close}
  onresize={close}
  onwheel={close}
/>

{#if open}
  <!-- mousedown の既定動作を抑止：編集欄のフォーカスと選択範囲を維持 -->
  <div
    bind:this={menu}
    class="ctx-menu"
    role="menu"
    tabindex="-1"
    aria-label={custom ? t('context-menu:item_menu') : t('context-menu:edit_menu')}
    style:left="{pos.x}px"
    style:top="{pos.y}px"
    onmousedown={(e) => e.preventDefault()}
  >
    {#each items as item, i (item.id)}
      {#if item.separator}<div class="sep" role="separator"></div>{/if}
      <button
        type="button"
        role="menuitem"
        tabindex="-1"
        class:active={i === active}
        class:danger={item.danger}
        disabled={!enabled(item)}
        class:parent={!!item.children}
        aria-haspopup={item.children ? 'menu' : undefined}
        aria-expanded={item.children ? sub === i : undefined}
        onmouseenter={() => {
          active = enabled(item) ? i : -1;
          if (enabled(item) && item.children) openSub(i, false);
          else closeSub();
        }}
        onclick={() => run(item, i)}
      >
        {item.label}
      </button>
    {/each}
  </div>
  {#if children.length}
    <div
      bind:this={subMenu}
      class="ctx-menu"
      role="menu"
      tabindex="-1"
      aria-label={items[sub]?.label}
      style:left="{subPos.x}px"
      style:top="{subPos.y}px"
      onmousedown={(e) => e.preventDefault()}
    >
      {#each children as child, j (child.id)}
        {#if child.separator}<div class="sep" role="separator"></div>{/if}
        <button
          type="button"
          role="menuitem"
          tabindex="-1"
          class:active={j === subActive}
          class:danger={child.danger}
          disabled={!enabled(child)}
          onmouseenter={() => (subActive = enabled(child) ? j : -1)}
          onclick={() => run(child)}
        >
          {child.label}
        </button>
      {/each}
    </div>
  {/if}
{/if}

<style>
  .ctx-menu {
    position: fixed;
    z-index: 1000;
    min-width: 128px;
    padding: 4px;
    display: flex;
    flex-direction: column;
    background: var(--ml-surface-elevated);
    color: var(--ml-ink);
    border: var(--ml-border-width, 1px) solid var(--ml-border);
    border-radius: var(--ml-radius-sm);
    box-shadow: var(--ml-shadow);
    font-family: var(--ml-font-ui);
    font-size: 16px;
    line-height: 24px;
    user-select: none;
    -webkit-user-select: none;
  }
  /* メインウィンドウ：文字サイズの設定へ追従（本文と同寸法） */
  :global([data-skin='pixel']) .ctx-menu {
    font-size: calc(32px * var(--ml-body-zoom, 0.75));
    line-height: calc(36px * var(--ml-body-zoom, 0.75));
  }
  button {
    padding: 4px 12px;
    text-align: left;
    white-space: nowrap;
    border-radius: var(--ml-radius-sm);
    outline: none;
  }
  button.active {
    background: var(--ml-accent-soft);
  }
  /* 子メニュー付きの項目：右端へ展開の印（三角） */
  button.parent {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
  }
  button.parent::after {
    content: '';
    border-left: 4px solid currentColor;
    border-top: 4px solid transparent;
    border-bottom: 4px solid transparent;
  }
  button.danger:not(:disabled) {
    color: var(--ml-px-red, #ef4444);
  }
  .sep {
    height: 1px;
    margin: 4px 0;
    background: var(--ml-border);
  }
  button:disabled {
    color: var(--ml-ink-faint);
    cursor: default;
  }
</style>
