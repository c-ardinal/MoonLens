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
  let on = $state(false);

  onMount(async () => {
    on = await translationCacheBypassed();
  });

  async function change(v: unknown) {
    const next = !!v;
    on = next;
    await setTranslationCacheBypassed(next);
    on = await translationCacheBypassed();
  }
</script>

<SettingRow id={field.path} help={field.help ? t(field.help) : null}>
  <SettingField {field} compact value={on} defaultValue={false} onChange={change} />
</SettingRow>
