<!-- 語句対応モデル：他の役割と同一の選択式部品（候補 1 件）。取得済みで原文・訳文の語句対応の強調が有効。 -->
<script lang="ts">
  import { t } from '$lib/i18n';
  import { onDestroy, onMount } from 'svelte';
  import {
    alignModelStatus,
    cancelAlignDownload,
    deleteAlignModel,
    installAlignModel,
    onAlignModelChanged,
    onAlignProgress,
    type AlignModelStatus
  } from '$lib/ipc';
  import { errorText } from '$lib/errors';
  import { notify } from '$lib/toast.svelte';
  import ModelChoice from './ModelChoice.svelte';
  import SettingRow from './SettingRow.svelte';

  let data = $state<AlignModelStatus | null>(null);
  let progress = $state<number | undefined>(undefined);
  let busy = $state(false);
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
      await deleteAlignModel();
      notify(t('common:name_deleted', { name: data?.label ?? '' }));
    });

  const row = $derived(
    data && {
      id: data.id,
      label: data.label,
      size: data.size,
      note: 'align-model:note',
      installed: data.installed,
      downloading: data.downloading,
      partial_bytes: data.partial_bytes,
      license: data.license,
      license_url: data.license_url
    }
  );
</script>

{#if data && !data.supported}
  <SettingRow id="align:{data.id}" help={t('align-model:not_supported')}>
    <div class="srow">
      <span class="row-label">{data.label}</span>
      <span class="row-ctl"><span class="stag off">{t('align-model:not_supported')}</span></span>
    </div>
  </SettingRow>
{:else if row}
  <ModelChoice
    key="align"
    feature={t('settings:phrase_links')}
    rows={[row]}
    selected={row.id}
    progress={{ [row.id]: progress }}
    busy={{ [row.id]: busy }}
    onselect={async () => {}}
    oninstall={install}
    oncancel={() => void cancelAlignDownload()}
    onremove={remove}
  />
{/if}
{#if error}
  <div class="srow error"><p class="row-label">{error}</p></div>
{/if}
