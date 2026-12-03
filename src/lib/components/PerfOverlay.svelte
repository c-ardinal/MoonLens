<script lang="ts">
  // 性能表示（設定 › 開発者 › developer.perf_overlay）。メインウィンドウ左下、最前面へ常時表示。
  // 行＝消費元（本体・モデル・WebView・GPU）、列＝負荷・メモリ。
  // 開発者向けの特殊な文脈：図標でなく文言で明示（通常画面の非言語方針の対象外）。
  // マウス操作は透過：下層の画面操作を阻害しない。非表示中は計測自体を停止。
  import { onDestroy, onMount } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { t } from '$lib/i18n';
  import { getSettings, onSettingsChanged, perfSample, type PerfSample, type Settings } from '$lib/ipc';
  import { PERF_INTERVAL_MS, perfBytes, perfPercent, perfRows, type PerfRowKind } from '$lib/perf-overlay';

  const LABELS: Record<PerfRowKind, string> = {
    app: 'perf:app',
    model: 'perf:model',
    webview: 'perf:webview',
    gpu: 'perf:gpu'
  };

  let enabled = $state(false);
  let sample = $state<PerfSample | null>(null);
  let height = $state(0);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let unlisten: (() => void) | undefined;
  let destroyed = false;

  const apply = (s: Settings) => (enabled = s.developer?.perf_overlay === true);

  onMount(async () => {
    try {
      apply(await getSettings());
      unlisten = await onSettingsChanged(apply);
      if (destroyed) unlisten();
    } catch {
      /* バックエンド未接続（画面単体の開発時）：非表示 */
    }
  });

  /** メインウィンドウの表示中（非表示・最小化以外）。状態の取得失敗時は表示中と判定。 */
  async function shown(): Promise<boolean> {
    if (document.hidden) return false;
    try {
      const win = getCurrentWindow();
      return (await win.isVisible()) !== false && (await win.isMinimized()) !== true;
    } catch {
      return true;
    }
  }

  // 表示中のみ計測（前回の取得完了後に次回を予約：遅延時の多重実行を回避）
  $effect(() => {
    if (!enabled) {
      sample = null;
      return;
    }
    let live = true;
    const tick = async () => {
      try {
        // トレイ格納（非表示）・最小化中は計測を省略：確認のみ継続し、再表示時に再開
        if (await shown()) {
          const s = await perfSample();
          if (live) sample = s;
        }
      } catch {
        /* 一時的な取得失敗：前回値を維持 */
      }
      if (live) timer = setTimeout(tick, PERF_INTERVAL_MS);
    };
    tick();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  });

  // 通知（同じく左下）を本表示の上へ退避：画面下端から本表示の上端までの高さ
  let box = $state<HTMLDivElement | null>(null);
  $effect(() => {
    const h = enabled && sample && box ? height + parseFloat(getComputedStyle(box).bottom) : 0;
    document.documentElement.style.setProperty('--ml-perf-h', `${h}px`);
  });

  onDestroy(() => {
    destroyed = true;
    unlisten?.();
    clearTimeout(timer);
    document.documentElement.style.removeProperty('--ml-perf-h');
  });

  const rows = $derived(sample ? perfRows(sample) : []);
</script>

{#if enabled && sample}
  <div class="perf" aria-hidden="true" bind:this={box} bind:clientHeight={height}>
    <span></span>
    <span class="head">{t('perf:load')}</span>
    <span class="head">{t('perf:memory')}</span>
    {#each rows as row (row.kind)}
      <span class="label">{t(LABELS[row.kind])}</span>
      <span class="load">
        {#if row.load != null}
          <i class="meter" style:--v="{Math.min(100, Math.max(0, row.load))}%"></i>
          <span class="num">{perfPercent(row.load)}</span>
        {/if}
      </span>
      <span class="num bytes">{perfBytes(row.bytes)}</span>
    {/each}
  </div>
{/if}

<style>
  .perf {
    position: fixed;
    left: var(--ml-sp-2, 8px);
    bottom: var(--ml-sp-2, 8px);
    /* 最前面：通知（60）、走査線（100）より上位 */
    z-index: 1000;
    pointer-events: none;
    display: grid;
    grid-template-columns: auto 6ch 7ch;
    align-items: center;
    column-gap: var(--ml-sp-2, 8px);
    row-gap: var(--ml-sp-1, 4px);
    padding: var(--ml-sp-1, 4px) var(--ml-sp-2, 8px);
    background: color-mix(in srgb, var(--ml-px-black, #111) 85%, transparent);
    border: 1px solid var(--ml-px-faint, #444);
    color: var(--ml-px-cream, #eee);
    font-family: var(--ml-font-mono, monospace);
    font-size: 14px;
    line-height: 1;
    font-variant-numeric: tabular-nums;
  }
  .label {
    color: var(--ml-px-amber, #ffb547);
    white-space: nowrap;
  }
  .head {
    text-align: right;
    color: var(--ml-px-dim, #aaa);
    white-space: nowrap;
  }
  .num {
    text-align: right;
    white-space: nowrap;
  }
  .load {
    position: relative;
    display: flex;
    justify-content: flex-end;
    align-items: center;
    height: 16px;
    padding-right: 2px;
    /* 目盛の背景（0〜100% の全幅） */
    background: color-mix(in srgb, var(--ml-px-amber, #ffb547) 12%, transparent);
  }
  .load:not(:has(.meter)) {
    background: none;
  }
  .load .num {
    position: relative;
  }
  /* 負荷の目盛：数値の背面へ横棒（変化を動きでも表示） */
  .meter {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: var(--v);
    background: color-mix(in srgb, var(--ml-px-amber, #ffb547) 45%, transparent);
    transition: width 0.4s steps(4, end);
  }
</style>
