<!-- 語句対応モデル（任意取得）：取得・中止・削除。取得済みで原文・訳文の語句対応の強調が有効。 -->
<script lang="ts">
  import { t } from '$lib/i18n';
  import { onDestroy, onMount } from 'svelte';
  import { Trash2 } from 'lucide-svelte';
  import {
    alignModelStatus,
    cancelAlignDownload,
    deleteAlignModel,
    installAlignModel,
    onAlignModelChanged,
    onAlignProgress,
    type AlignModelStatus
  } from '$lib/ipc';
  import { formatBytes } from '$lib/model-setup';
  import { errorText } from '$lib/errors';
  import { notify } from '$lib/toast.svelte';
  import SettingRow from './SettingRow.svelte';

  let data = $state<AlignModelStatus | null>(null);
  let progress = $state<number | undefined>(undefined);
  let busy = $state(false);
  let confirmDelete = $state(false);
  let error = $state<string | null>(null);
  let unlisten: (() => void)[] = [];

  async function refresh() {
    data = await alignModelStatus();
  }

  async function guard(task: () => Promise<void>) {
    error = null;
    try {
      await task();
    } catch (e) {
      if (!String(e).includes('cancelled')) error = errorText(e);
    }
    await refresh().catch((e) => (error = errorText(e)));
  }

  onMount(async () => {
    await guard(async () => {});
    unlisten = await Promise.all([
      onAlignProgress((p) => (progress = p.fraction)),
      // 取得の終了（完了・失敗・中止）：取得中に再表示した場合も状態を更新
      onAlignModelChanged(() => {
        progress = undefined;
        refresh().catch((e) => (error = errorText(e)));
      })
    ]);
  });
  onDestroy(() => unlisten.forEach((f) => f()));

  const loading = $derived(busy || !!data?.downloading || progress !== undefined);

  const install = () =>
    guard(async () => {
      busy = true;
      try {
        await installAlignModel();
      } finally {
        busy = false;
        progress = undefined;
      }
    });

  const remove = () =>
    guard(async () => {
      confirmDelete = false;
      await deleteAlignModel();
      notify(t('common:name_deleted', { name: data?.label ?? '' }));
    });

  const help = $derived(
    !data?.supported
      ? t('align-model:not_supported')
      : t('model-choice:note', { note: t('align-model:note') }) + (data.installed ? '' : t('model-choice:not_downloaded_sentence'))
  );
</script>

{#if data}
  <SettingRow
    id="align:{data.id}"
    {help}
    link={data.license_url ? { href: data.license_url, label: t('model-choice:license_license', { license: data.license }) } : null}
  >
    <div class="srow">
      <span class="row-label">{data.label}</span>
      <span class="row-ctl">
        <span class="row-value">{progress !== undefined ? `${Math.round(progress * 100)}%` : formatBytes(data.size)}</span>
        {#if !data.supported}
          <span class="stag off">{t('align-model:not_supported')}</span>
        {:else if loading}
          <button class="sbtn" onclick={() => cancelAlignDownload()}>{t('common:cancel')}</button>
        {:else if !data.installed}
          <button class="sbtn on" onclick={install}>
            {data.partial_bytes > 0 ? t('model-choice:resume_download') : t('common:download')}
          </button>
        {:else if confirmDelete}
          <button class="sbtn danger" onclick={remove} onblur={() => (confirmDelete = false)}>{t('common:confirm_delete')}</button>
        {:else}
          <button
            class="sbtn icon"
            title={t('common:delete')}
            aria-label={t('model-choice:delete_label', { label: data.label })}
            onclick={() => (confirmDelete = true)}
          >
            <Trash2 class="h-4 w-4" />
          </button>
        {/if}
      </span>
    </div>
    {#if progress !== undefined}
      <div class="sprogress" aria-hidden="true"><span style="width: {(progress * 100).toFixed(1)}%"></span></div>
    {/if}
  </SettingRow>
{/if}
{#if error}
  <div class="srow error"><p class="row-label">{error}</p></div>
{/if}
