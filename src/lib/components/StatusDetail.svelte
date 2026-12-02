<script lang="ts">
  /**
   * 状態の 1 区分（図標＋数値、説明はホバー表示・読上げ）：メニューの行・対象欄で共用。
   * 動きで状態を表示：継続中の状態（`motion`）は常時、状態の変化（図標の切替）・件数の増加は単発。
   * 表示直後（メニューの展開等）は単発の演出なし。
   */
  import type { MenuDetail } from '$lib/context-menu';

  let { detail }: { detail: MenuDetail | null } = $props();

  /** 単発の演出（完了：拡大、失敗：振動、件数の増加：明滅）。 */
  let cue = $state<'pop' | 'shake' | 'tick' | null>(null);
  let prev: { icon: unknown; text: string | undefined } | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => {
    const now = { icon: detail?.icon, text: detail?.text };
    const before = prev;
    prev = now;
    if (!before) return;
    if (now.icon && now.icon !== before.icon) cue = detail?.tone === 'danger' ? 'shake' : 'pop';
    else if (now.text !== before.text && now.text != null) cue = 'tick';
    else return;
    clearTimeout(timer);
    timer = setTimeout(() => (cue = null), 240);
  });
  $effect(() => () => clearTimeout(timer));
</script>

{#if detail}
  <span
    class="part {detail.motion ?? ''} {cue ?? ''}"
    class:danger={detail.tone === 'danger'}
    title={detail.title}
    aria-label={detail.title}
    role="img"
  >
    {#if detail.icon}<detail.icon class="icon h-3.5 w-3.5 shrink-0" aria-hidden="true" />{/if}
    {#if detail.text}<span class="num tabular-nums" aria-hidden="true">{detail.text}</span>{/if}
  </span>
{:else}
  <span aria-hidden="true"></span>
{/if}

<style>
  /* 動き：steps() の段階変化（ドット絵外観の演出と同一の方針）、transform・opacity のみ */
  .part {
    display: inline-flex;
    align-items: center;
    gap: var(--ml-sp-1);
    white-space: nowrap;
  }
  .danger {
    color: var(--ml-px-red, #ef4444);
  }
  /* 処理中：8 段の回転 */
  .spin :global(.icon) {
    animation: st-spin 960ms steps(8, start) infinite;
  }
  /* 待機中：静止後に砂時計の反転 */
  .wait :global(.icon) {
    animation: st-wait 1600ms steps(4, start) infinite;
  }
  /* 配信中：図標の脈動（放送中の表示） */
  .live :global(.icon) {
    animation: st-live 1600ms steps(4, start) infinite;
  }
  /* 一時停止：件数の点滅（再生機器の一時停止表示） */
  .blink {
    animation: st-blink 1200ms steps(1, end) infinite;
  }
  /* 状態の変化：完了＝拡大からの収束、失敗＝横振動 */
  .pop :global(.icon) {
    animation: st-pop 200ms steps(3, start);
  }
  .shake :global(.icon) {
    animation: st-shake 200ms steps(4, start);
  }
  /* 件数の増加：強調色からの復帰 */
  .tick .num {
    animation: st-tick 240ms steps(2, start);
  }
  @keyframes st-spin {
    to {
      transform: rotate(360deg);
    }
  }
  @keyframes st-wait {
    0%,
    75% {
      transform: rotate(0deg);
    }
    100% {
      transform: rotate(180deg);
    }
  }
  @keyframes st-live {
    50% {
      transform: scale(0.75);
      opacity: 0.6;
    }
  }
  @keyframes st-blink {
    50% {
      opacity: 0.25;
    }
  }
  @keyframes st-pop {
    from {
      transform: scale(1.75);
    }
  }
  @keyframes st-shake {
    25% {
      transform: translateX(-3px);
    }
    50% {
      transform: translateX(3px);
    }
    75% {
      transform: translateX(-2px);
    }
  }
  @keyframes st-tick {
    from {
      color: var(--ml-accent);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .part,
    .part :global(.icon),
    .part .num {
      animation: none !important;
    }
  }
</style>
