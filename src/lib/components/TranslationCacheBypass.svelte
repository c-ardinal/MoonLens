<script lang="ts">
  import { onMount } from 'svelte';
  import { t } from '$lib/i18n';
  import { setTranslationCacheBypassed, translationCacheBypassed } from '$lib/ipc';
  import type { Field } from '$lib/settings-meta';
  import SettingField from './SettingField.svelte';
  import SettingRow from './SettingRow.svelte';

  // 開発者設定：config.toml へ保存せず、起動時に OFF へ復帰（本体側で保持）
  const field: Field = {
    kind: 'toggle',
    path: 'session.translation_cache_bypass',
    label: 'settings:translation_cache_bypass',
    help: 'settings:translation_cache_bypass_help'
  };
  interface Props {
    /** 開発者機能（developer.enabled）。OFF 中は操作不可、本体側も不使用を解除。 */
    enabled: boolean;
  }
  let { enabled }: Props = $props();
  let on = $state(false);

  onMount(async () => {
    on = await translationCacheBypassed();
  });

  // 一括 OFF の保存後、本体側の解除済み状態を再取得
  $effect(() => {
    if (!enabled) on = false;
  });

  async function change(v: unknown) {
    const next = !!v;
    on = next;
    await setTranslationCacheBypassed(next);
    on = await translationCacheBypassed();
  }
</script>

<SettingRow id={field.path} help={field.help ? t(field.help) : null}>
  <div class="gate" class:off={!enabled} inert={!enabled}>
    <SettingField {field} compact value={on && enabled} defaultValue={false} onChange={change} />
  </div>
</SettingRow>

<style>
  .gate.off {
    opacity: 0.4;
  }
</style>
