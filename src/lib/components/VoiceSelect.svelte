<script lang="ts">
  import { sourceText, t } from '$lib/i18n';
  import { onMount } from 'svelte';
  import { Volume2 } from 'lucide-svelte';
  import { listVoices, speak } from '$lib/ipc';
  import { primaryLanguage, selectableVoices, type Voice } from '$lib/speech';

  /**
   * 日本語の訳文の読上音声（内蔵音声）の選択と試聴。翻訳先言語が日本語以外の場合は
   * 選択不可（他言語は OS の音声を自動選択）。空文字・一覧に無い値：先頭の音声。
   */
  interface Props {
    id: string;
    value: string;
    /** 翻訳先言語。 */
    language: string;
    onChange: (v: string) => void;
  }
  let { id, value, language, onChange }: Props = $props();

  let voices = $state<Voice[]>([]);
  const chosen = $derived(voices.find((v) => v.id === value) ?? voices[0]);
  const disabled = $derived(primaryLanguage(language) !== 'ja' || voices.length === 0);

  onMount(() => {
    listVoices()
      .then((v) => (voices = selectableVoices(v)))
      .catch(() => {});
  });

  function preview() {
    if (chosen) speak(sourceText('speech:sample'), 'ja', undefined, chosen.id).catch(() => {});
  }
</script>

<select
  {id}
  class="max-w-full rounded-ml-sm border border-border bg-surface px-2 py-1.5 text-sm disabled:opacity-50"
  value={chosen?.id ?? ''}
  {disabled}
  onchange={(e) => onChange((e.currentTarget as HTMLSelectElement).value)}
>
  {#each voices as v (v.id)}
    <option value={v.id}>{v.name}</option>
  {/each}
</select>
<button
  type="button"
  class="preview rounded-ml-sm p-1 text-ink-muted transition enabled:hover:bg-surface-muted enabled:hover:text-ink disabled:opacity-50"
  title={t('speech:preview')}
  aria-label={t('speech:preview')}
  {disabled}
  onclick={preview}
>
  <Volume2 class="h-4 w-4" />
</button>

<style>
  /* 設定行の操作列：選択欄のみ伸長（試聴ボタンは固定幅） */
  .preview {
    flex: 0 0 auto !important;
  }
</style>
