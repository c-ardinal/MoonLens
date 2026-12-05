<script lang="ts">
  import { t } from '$lib/i18n';
  import { onMount } from 'svelte';
  import { listMicrophones, type Microphone } from '$lib/ipc';

  /**
   * 録音デバイスの選択（対面会話の音源）。空文字：OS の既定。
   * 保存値は OS の表示名。未接続の保存値も選択肢へ残す（勝手に既定へ戻さない）。
   */
  interface Props {
    id: string;
    value: string;
    onChange: (v: string) => void;
  }
  let { id, value, onChange }: Props = $props();

  let devices = $state<Microphone[]>([]);
  let loaded = $state(false);
  const fallback = $derived(devices.find((d) => d.default));
  const chosen = $derived(devices.find((d) => d.name === value));

  onMount(() => {
    listMicrophones()
      .then((d) => (devices = d))
      .catch(() => {})
      .finally(() => (loaded = true));
  });
</script>

<select
  {id}
  class="max-w-full rounded-ml-sm border border-border bg-surface px-2 py-1.5 text-sm"
  value={value ?? ''}
  onchange={(e) => onChange((e.currentTarget as HTMLSelectElement).value)}
>
  <option value="">
    {fallback
      ? t('settings:recording_device_default_named', { name: fallback.name })
      : t('settings:recording_device_default')}
  </option>
  {#if value && !chosen}
    <option {value}>{loaded ? t('settings:recording_device_missing', { name: value }) : value}</option>
  {/if}
  {#each devices as d (d.name)}
    <option value={d.name}>{d.name}</option>
  {/each}
</select>
