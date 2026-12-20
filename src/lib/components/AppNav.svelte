<script lang="ts">
  import type { Settings } from '$lib/ipc';
  import { t } from '$lib/i18n';
  import { page } from '$app/state';
  import { History, Home, Maximize2, Minimize2, Minus, Settings as SettingsIcon, X } from 'lucide-svelte';
  import PixelLogo from './PixelLogo.svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { onDestroy, onMount } from 'svelte';
  import { getSettings, hideMain, onSettingsChanged } from '$lib/ipc';
  import { languageAutonym } from '$lib/lens-overlay';
  import { setupGate } from '$lib/setup-gate.svelte';

  // The main window is frameless: this bar is its title bar (drag to
  // move, double-click to maximize) and carries minimize / maximize /
  // close. Close hides to the tray; quitting is in the tray menu and the
  // palette.
  async function minimize() {
    try {
      await getCurrentWindow().minimize();
    } catch {
      /* pure frontend dev */
    }
  }

  /** 最大化状態：翻訳ウィンドウと同一方式（サイズ変更の都度に取得）で追従。 */
  let maximized = $state(false);
  function toggleMaximize() {
    try {
      getCurrentWindow().toggleMaximize().catch(() => {});
    } catch {
      /* pure frontend dev */
    }
  }

  // 機能（翻訳・画像翻訳など）の入口はホームの魔法陣へ一本化。上部は画面単位の経路のみ
  /** label は文言のキー ID（表示時に `t()` で取得）。icon はコマンドパレットの同一項目と共通。 */
  const items = [
    { href: '/', label: 'common:home', icon: Home },
    { href: '/history/', label: 'common:history', icon: History },
    { href: '/settings/', label: 'common:settings', icon: SettingsIcon }
  ];

  /** 翻訳先言語（ライブ字幕・画面翻訳の共通設定）。言語名は自称（表示言語に非依存）。 */
  let targetCode = $state('');
  const target = $derived(targetCode ? languageAutonym(targetCode) : '');
  const apply = (s: Settings) => {
    targetCode = s?.subtitle?.target_language ?? '';
  };
  let unlisten: (() => void) | undefined;
  let unlistenResize: (() => void) | undefined;
  onMount(async () => {
    getSettings().then(apply).catch(() => {});
    try {
      unlisten = await onSettingsChanged(apply);
    } catch {
      /* pure frontend dev */
    }
    try {
      const win = getCurrentWindow();
      const sync = () =>
        win
          .isMaximized()
          .then((m) => (maximized = m))
          .catch(() => {});
      sync();
      unlistenResize = await win.onResized(sync);
    } catch {
      /* pure frontend dev */
    }
  });
  onDestroy(() => {
    unlisten?.();
    unlistenResize?.();
  });

  /** 翻訳・画像翻訳はホーム配下の機能画面：ホームを選択状態で表示。 */
  const HOME_PATHS = ['/', '/translate/', '/file/'];
  const active = (href: string) =>
    href === '/' ? HOME_PATHS.includes(page.url.pathname) : page.url.pathname.startsWith(href);
  /** 選択中タブの位置（該当なしは -1）：括弧カーソルの移動先。 */
  const current = $derived(items.findIndex((item) => active(item.href)));
  /** 初期設定の完了まで画面遷移の要素を非表示。 */
  const shown = $derived(setupGate.locked ? [] : items);

  /**
   * アイコン表示：文言のタブの全幅が欄の幅を超過（見切れ）する場合。
   * 判定は文言表示時の幅（`--text-tab-w`）基準のため、アイコン表示への切替後も判定結果は不変。
   */
  let tabsEl: HTMLUListElement | undefined = $state();
  let tabsWidth = $state(0);
  let compact = $state(false);
  $effect(() => {
    if (!tabsEl) return;
    const ro = new ResizeObserver(() => (tabsWidth = tabsEl?.clientWidth ?? 0));
    ro.observe(tabsEl);
    return () => ro.disconnect();
  });
  $effect(() => {
    void t('common:home'); // 表示言語の切替（タブ幅の変化）へ追従
    void shown.length;
    if (!tabsEl || !tabsWidth) return;
    const css = getComputedStyle(tabsEl);
    const n = shown.length;
    const need = n * parseFloat(css.getPropertyValue('--text-tab-w')) + (n - 1) * parseFloat(css.columnGap) + parseFloat(css.paddingLeft);
    compact = tabsWidth < need;
  });
</script>

<nav class="sticky top-0 z-30" aria-label={t('app-nav:main_menu')} data-tauri-drag-region>
  <div class="bar" data-tauri-drag-region>
    <a href={setupGate.locked ? undefined : '/'} class="logo" aria-label={t('app-nav:moonlens_home')}><PixelLogo /></a>
    <ul class="tabs" class:compact bind:this={tabsEl} data-tauri-drag-region>
      {#each shown as item (item.href)}
        <li>
          <a
            href={item.href}
            aria-current={active(item.href) ? 'page' : undefined}
            class="px-chip"
            title={compact ? t(item.label) : undefined}
            aria-label={compact ? t(item.label) : undefined}
          >
            {#if compact}
              <item.icon class="h-6 w-6" aria-hidden="true" />
            {:else}
              {t(item.label)}
            {/if}
          </a>
        </li>
      {/each}
      {#if current >= 0 && !setupGate.locked}
        <li class="cursor" style="--i: {current}" aria-hidden="true"></li>
      {/if}
    </ul>
    {#if target && !setupGate.locked}
      <a href="/settings/" class="px-chip target" title={t('app-nav:target_language_target_change_in_settings', { target })}>{target}<span class="px-tri" aria-hidden="true"></span></a>
    {/if}
    <div class="ctls" data-tauri-drag-region>
      <button class="ctl" title={t('app-nav:minimize')} aria-label={t('app-nav:minimize')} onclick={minimize}>
        <Minus class="h-6 w-6" />
      </button>
      <button
        class="ctl"
        title={maximized ? t('lens-actions:restore_size') : t('common:maximize')}
        aria-label={maximized ? t('lens-actions:restore_size') : t('common:maximize')}
        onclick={toggleMaximize}
      >
        {#if maximized}
          <Minimize2 class="h-6 w-6" />
        {:else}
          <Maximize2 class="h-6 w-6" />
        {/if}
      </button>
      <button class="ctl close" title={t('app-nav:hide_keeps_running_in_the_tray')} aria-label={t('app-nav:hide_keeps_running_in_the_tray')} onclick={() => hideMain().catch(() => {})}>
        <X class="h-6 w-6" />
      </button>
    </div>
  </div>
</nav>

<style>
  nav {
    height: var(--ml-nav-h);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--ml-sp-1);
    height: 100%;
    padding-right: var(--ml-sp-2);
  }
  .logo {
    align-self: flex-start;
    display: block;
    flex-shrink: 0;
  }
  .tabs {
    position: relative;
    display: flex;
    min-width: 0;
    flex: 1;
    gap: var(--ml-sp-1);
    overflow-x: auto;
    padding-left: var(--ml-sp-2);
    scrollbar-width: none;
  }
  .tabs li {
    flex-shrink: 0;
  }
  /* 背景の塗りなし：選択中のタブと翻訳先言語は四隅の括弧（照準枠）で表示 */
  .px-chip {
    padding: 0 var(--ml-sp-3);
    background: none;
  }
  /* 画面切替タブ：等幅で整列（括弧カーソルの移動量は幅＋間隔の整数倍） */
  .tabs {
    --text-tab-w: 124px;
    --tab-w: var(--text-tab-w);
  }
  /* 英語表示：文字数の多い文言（Settings 等）用にタブ幅を拡大 */
  :global(html[lang='en']) .tabs {
    --text-tab-w: 156px;
  }
  /* アイコン表示（文言の見切れ時）：アイコン＋左右の余白の幅 */
  .tabs.compact {
    --tab-w: 56px;
  }
  .tabs .px-chip {
    justify-content: center;
    width: var(--tab-w);
    color: var(--ml-px-mid);
  }
  .tabs .px-chip:hover {
    color: var(--ml-px-cream);
  }
  .cursor,
  .target {
    --corner: var(--ml-px-amber);
    --h: linear-gradient(var(--corner), var(--corner));
    background:
      var(--h) left top / 10px 2px,
      var(--h) left top / 2px 10px,
      var(--h) right top / 10px 2px,
      var(--h) right top / 2px 10px,
      var(--h) left bottom / 10px 2px,
      var(--h) left bottom / 2px 10px,
      var(--h) right bottom / 10px 2px,
      var(--h) right bottom / 2px 10px;
    background-repeat: no-repeat;
  }
  .tabs .px-chip[aria-current] {
    color: var(--ml-px-bone);
  }
  /* 括弧カーソル：画面切替時に選択先のタブへ段階移動。推論中・動き削減時は即時 */
  .cursor {
    position: absolute;
    top: 0;
    left: var(--ml-sp-2);
    width: var(--tab-w);
    height: 100%;
    pointer-events: none;
    transform: translateX(calc(var(--i) * (var(--tab-w) + var(--ml-sp-1))));
    transition: transform 160ms steps(4, start);
  }
  :global(:root:not([data-motion='on'])) .cursor {
    transition: none;
  }
  .target {
    --corner: var(--ml-px-faint);
    flex-shrink: 0;
    margin-right: var(--ml-sp-2);
    color: var(--ml-px-amber);
  }
  .target:hover {
    --corner: var(--ml-px-amber);
    color: var(--ml-px-cream);
  }
  .ctls {
    display: flex;
    flex-shrink: 0;
    gap: var(--ml-sp-1);
  }
  .ctl {
    padding: var(--ml-sp-1);
    color: var(--ml-px-faint);
  }
  .ctl:hover {
    background: var(--ml-px-dim);
    color: var(--ml-px-cream);
  }
  .ctl.close:hover {
    background: var(--ml-px-red);
    color: var(--ml-px-black);
  }
</style>
