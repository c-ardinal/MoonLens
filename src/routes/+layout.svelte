<script lang="ts">
  // 全ウィンドウ共通：外観・表示言語・文字設定の適用、右クリックメニュー、表示時機の通知。
  // メインウィンドウ専用の部品は `(main)/+layout.svelte`。
  import type { Settings } from '$lib/ipc';
  import '../app.css';
  import { onDestroy, onMount } from 'svelte';
  import { getSettings, onSettingsChanged, windowReady } from '$lib/ipc';
  import { applyAppearance } from '$lib/appearance';
  import { applyWindowText } from '$lib/window-text.svelte';
  import { applyLocale, localeReady } from '$lib/i18n';
  import '$lib/i18n/reactive.svelte';
  import { readyHolds } from '$lib/window-ready';
  import MacOnboarding from '$lib/components/MacOnboarding.svelte';
  import ContextMenu from '$lib/components/ContextMenu.svelte';

  let { children } = $props();
  const unlisteners: (() => void)[] = [];

  onMount(async () => {
    try {
      const apply = (s: Settings) => {
        applyAppearance(s);
        applyWindowText(s);
        return applyLocale(s);
      };
      await apply(await getSettings());
      unlisteners.push(await onSettingsChanged((s) => void apply(s)));
    } catch {
      /* backend not reachable during pure-frontend dev; keep defaults */
    }
    // 画面構築・外観適用の完了時点でウィンドウを表示（Rust 側が通知を待機）。
    await localeReady;
    await readyHolds();
    windowReady().catch(() => {});
  });
  onDestroy(() => unlisteners.forEach((u) => u()));
</script>

{@render children()}
<MacOnboarding />
<ContextMenu />
