<script lang="ts">
  /**
   * 図標ボタン＋展開メニュー（3 点リーダー・出力形式の選択等）。
   * 項目の書式は右クリックメニューと共通（`ContextItem`）。`heading` は選択不可の見出し行。
   */
  import { tick } from 'svelte';
  import type { Icon as IconType } from 'lucide-svelte';
  import type { ContextItem } from '$lib/context-menu';

  type Item = ContextItem | { heading: string; separator?: boolean };

  let {
    icon: Icon,
    title,
    items,
    up = false,
    buttonClass = 'sbtn icon neutral',
    iconClass = 'h-3.5 w-3.5'
  }: {
    icon: typeof IconType;
    title: string;
    items: Item[];
    /** 上方向へ展開（画面下端の操作列）。 */
    up?: boolean;
    buttonClass?: string;
    iconClass?: string;
  } = $props();

  let open = $state(false);
  let root = $state<HTMLDivElement | null>(null);
  let list = $state<HTMLDivElement | null>(null);

  const isHeading = (i: Item): i is { heading: string; separator?: boolean } => 'heading' in i;
  const buttons = () => [...(list?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? [])];

  async function toggle() {
    open = !open;
    if (!open) return;
    await tick();
    buttons()[0]?.focus();
  }

  function close(refocus = false) {
    open = false;
    if (refocus) root?.querySelector<HTMLButtonElement>('button')?.focus();
  }

  async function run(item: ContextItem) {
    close(true);
    await item.run();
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
<div class="relative shrink-0" bind:this={root} onkeydown={onKeyDown}>
  <button
    class={buttonClass}
    aria-haspopup="menu"
    aria-expanded={open}
    {title}
    aria-label={title}
    onclick={toggle}
  >
    <Icon class={iconClass} />
  </button>
  {#if open}
    <div class="menu text-sm" class:up role="menu" aria-label={title} bind:this={list}>
      {#each items as item, i (isHeading(item) ? `h${i}` : item.id)}
        {#if item.separator}<div class="sep" role="separator"></div>{/if}
        {#if isHeading(item)}
          <div class="heading" role="presentation">{item.heading}</div>
        {:else}
          <button
            type="button"
            role="menuitem"
            class:danger={item.danger}
            disabled={item.enabled === false}
            onclick={() => run(item)}
          >
            {item.label}
          </button>
        {/if}
      {/each}
    </div>
  {/if}
</div>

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
  }
  .menu.up {
    top: auto;
    bottom: calc(100% + var(--ml-sp-1));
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
  .heading {
    padding: var(--ml-sp-1) var(--ml-sp-4) 0;
    color: var(--ml-ink-faint);
  }
  .sep {
    height: 2px;
    margin: var(--ml-sp-1) 0;
    background: var(--ml-border);
  }
</style>
