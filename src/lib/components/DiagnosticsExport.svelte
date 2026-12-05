<script lang="ts">
  import { t } from '$lib/i18n';
  import { exportDiagnostics } from '$lib/ipc';
  import { errorText } from '$lib/errors';
  import { notify, notifyError } from '$lib/toast.svelte';
  import SettingRow from './SettingRow.svelte';

  /** 収集・書込中（二重実行の防止）。 */
  let busy = $state(false);

  async function run() {
    busy = true;
    try {
      const path = await exportDiagnostics();
      if (path) notify(t('common:exported_file', { file: path.split(/[\\/]/).pop() ?? '' }));
    } catch (e) {
      notifyError(t('common:export_failed_error', { error: errorText(e) }));
    } finally {
      busy = false;
    }
  }
</script>

<SettingRow id="developer:diagnostics" help={t('settings:diagnostics_help')}>
  <div class="srow">
    <span class="row-label">{t('settings:diagnostics')}</span>
    <span class="row-ctl">
      <button class="sbtn" disabled={busy} aria-busy={busy} onclick={run}>{t('common:export')}</button>
    </span>
  </div>
</SettingRow>
