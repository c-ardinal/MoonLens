<script lang="ts">
  import { t } from '$lib/i18n';
  // 読込済みモデルの一覧と解放（設定 › 開発者）。表示中のみ 1 秒間隔で取得。
  import { onDestroy, onMount } from 'svelte';
  import { loadedModels, releaseModels, type LoadedModel } from '$lib/ipc';
  import { errorText } from '$lib/errors';
  import { perfBytes } from '$lib/perf-overlay';
  import { LOADED_MODELS_INTERVAL_MS, ROLE_LABEL, deviceText, releasable, stateText, totals, type TextRef } from '$lib/loaded-models';
  import SettingRow from './SettingRow.svelte';

  let models = $state<LoadedModel[] | null>(null);
  let error = $state<string | null>(null);
  let timer: ReturnType<typeof setInterval> | undefined;

  const text = (r: TextRef) => t(r.key, r.values);
  const total = $derived(totals(models ?? []));

  async function refresh() {
    try {
      models = await loadedModels();
      error = null;
    } catch (e) {
      error = errorText(e);
    }
  }

  async function release(ids?: number[]) {
    try {
      await releaseModels(ids);
    } catch (e) {
      error = errorText(e);
    }
    await refresh();
  }

  onMount(() => {
    refresh();
    timer = setInterval(refresh, LOADED_MODELS_INTERVAL_MS);
  });
  onDestroy(() => clearInterval(timer));
</script>

<!-- 見出し行：合計（起動後メモリの内訳確認用）と一括解放。一括解放は各行の解放と同じ列へ配置 -->
<SettingRow id="info:loaded-models" help={t('loaded-models:list_help')}>
  <div class="mgrid">
    <span class="row-label">{t('loaded-models:total')}</span>
    <span></span>
    <button class="sbtn danger" disabled={!models || releasable(models).length === 0} onclick={() => release()}>
      {t('loaded-models:release_all')}
    </button>
    <span class="metrics span">
      <span class="metric"><span class="cap">{t('loaded-models:memory')}</span>{perfBytes(total.ram)}</span>
      <span class="metric"><span class="cap">{t('loaded-models:gpu_memory')}</span>{perfBytes(total.vram)}</span>
    </span>
  </div>
</SettingRow>
{#if models && models.length === 0}
  <div class="srow"><span class="row-label">{t('loaded-models:none')}</span></div>
{/if}
{#each models ?? [] as m (m.id)}
  {@const st = stateText(m.state)}
  <SettingRow id="loaded-model:{m.id}" help={t('loaded-models:row_help')}>
    <!-- 1 行目：用途・状態・解放。2 行目以降：ファイル名・実行デバイス・メモリ -->
    <div class="mgrid">
      <span class="row-label">{t(ROLE_LABEL[m.role])}</span>
      <span class="state" data-state={m.state.kind}>{text(st.main)}</span>
      <button class="sbtn danger" disabled={m.state.kind === 'releasing'} onclick={() => release([m.id])}>
        {t('loaded-models:release')}
      </button>
      <span class="sub ellipsis" title={m.name}>{m.name}</span>
      <span class="sub">{st.sub ? text(st.sub) : ''}</span>
      <span class="sub span">{text(deviceText(m.device))}</span>
      <span class="metrics span">
        <span class="metric"><span class="cap">{t('loaded-models:memory')}</span>{perfBytes(m.ram_bytes)}</span>
        <span class="metric">
          <span class="cap">{t('loaded-models:gpu_memory')}</span>
          {#if m.vram}{perfBytes(m.vram.bytes)}{#if m.vram.estimated}<span class="cap">{t('loaded-models:estimated')}</span>{/if}{:else}—{/if}
        </span>
      </span>
    </div>
  </SettingRow>
{/each}
{#if error}
  <div class="srow error"><p class="row-label">{error}</p></div>
{/if}

<style>
  /* 列：名称（可変）・状態・操作。状態と操作は固定幅（em）で全行を揃え、文字サイズ設定へ追従 */
  .mgrid {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 7em 5em;
    column-gap: var(--ml-sp-6);
    align-items: baseline;
    padding: var(--ml-sp-2) 0;
  }
  .mgrid > .sbtn {
    grid-row: span 2;
    align-self: center;
    justify-content: center;
  }
  .mgrid .row-label {
    color: var(--ml-px-cream);
  }
  .span {
    grid-column: 1 / 3;
  }
  .state {
    color: var(--ml-px-mid);
    white-space: nowrap;
  }
  /* 処理中・解放予約：状態の変化を強調色で表示 */
  [data-state='busy'],
  [data-state='releasing'] {
    color: var(--ml-px-amber);
  }
  .sub {
    color: var(--ml-px-faint);
    font-size: 0.75em;
    overflow-wrap: anywhere;
  }
  .sub.ellipsis {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* メモリ・GPU メモリ：項目名＋値の組を固定幅で並べ、全行の位置を統一 */
  .metrics {
    display: flex;
    flex-wrap: wrap;
    column-gap: var(--ml-sp-6);
    color: var(--ml-px-mid);
    font-size: 0.75em;
    font-variant-numeric: tabular-nums;
  }
  .metric {
    display: inline-flex;
    gap: var(--ml-sp-2);
    min-width: 13em;
    white-space: nowrap;
  }
  .cap {
    color: var(--ml-px-faint);
  }
  /* 選択帯（琥珀）上：補足・数値を黒系へ反転（SettingRow の他項目と同一） */
  :global(.row.active) .sub,
  :global(.row.active) .state,
  :global(.row.active) .metrics,
  :global(.row.active) .cap {
    color: var(--ml-px-black);
  }
</style>
