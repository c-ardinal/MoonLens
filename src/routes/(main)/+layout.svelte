<script lang="ts">
  // メインウィンドウ専用の部品・外観（ナビ、コマンドパレット、通知、ドット絵外観、画面遷移の演出）。
  // 翻訳ウィンドウ類（ウィンドウ翻訳・音声翻訳・訳文欄）は本レイアウトの対象外：
  // 未使用の部品・CSS の読込を回避（ウィンドウの表示までの時間短縮）。
  import '$lib/design/pixel.css';
  import '$lib/design/pixel-motion.css';
  import { onDestroy, onMount } from 'svelte';
  import { page } from '$app/state';
  import { afterNavigate, goto } from '$app/navigation';
  import { onNavigate } from '$lib/ipc';
  import { applyPixelSkin } from '$lib/pixel/skin';
  import { motion, watchMotion } from '$lib/pixel/motion.svelte';
  import { pageWipe } from '$lib/pixel/transition';
  import AppNav from '$lib/components/AppNav.svelte';
  import CommandPalette from '$lib/components/CommandPalette.svelte';
  import Toaster from '$lib/components/Toaster.svelte';
  import PerfOverlay from '$lib/components/PerfOverlay.svelte';
  import { watchFileDrop } from '$lib/file-drop.svelte';
  import { loadSetupGate, setupGate } from '$lib/setup-gate.svelte';
  import { holdReady } from '$lib/window-ready';

  let { children } = $props();
  const unlisteners: (() => void)[] = [];
  // 初回起動の判定（初期設定画面への誘導）の完了まで表示を保留
  const ready = holdReady();

  // 配色の変更（外観設定）時は背景タイルを再生成（palette.version を追跡）
  $effect(() => applyPixelSkin(true));
  // 演出：推論中・動き削減設定時は停止（CSS 側は data-motion で同期）
  $effect(() => watchMotion());
  $effect(() => {
    document.documentElement.dataset.motion = motion.on ? 'on' : 'off';
  });

  // 画面遷移の演出：新画面（ナビゲーション直後の要素）を斜めの帯の通過に合わせて表示。
  // 初回表示・同一画面内の移動（ハッシュ変更）は対象外。
  let band = $state<HTMLDivElement | null>(null);
  let shownPath: string | null = null;
  afterNavigate(() => {
    const prev = shownPath;
    shownPath = location.pathname;
    if (prev === null || prev === shownPath || !band) return;
    const pageEl = document.querySelector<HTMLElement>('.app-root > nav + *');
    if (pageEl && pageEl !== band) pageWipe(pageEl, band);
  });

  onMount(async () => {
    // ファイルのドロップ：メインウィンドウの全画面で受付、ファイル翻訳で処理
    watchFileDrop(() => !setupGate.locked && page.url.pathname !== '/file/' && goto('/file/'))
      .then((stop) => unlisteners.push(stop))
      .catch(() => {});
    try {
      // Tray menu, hotkeys and other windows open main-window pages.
      // Only the main window receives this event.
      unlisteners.push(await onNavigate((path) => goto(path)));
      // 初回起動：初期設定画面で開始（バックエンドで判定）。完了まで他画面への遷移を抑止。
      await loadSetupGate();
    } catch {
      /* backend not reachable during pure-frontend dev; keep defaults */
    }
    ready();
  });
  onDestroy(() => unlisteners.forEach((u) => u()));
</script>

<AppNav />
{@render children()}
<CommandPalette />
<Toaster />
<PerfOverlay />
<div class="px-wipe" aria-hidden="true" bind:this={band}></div>
