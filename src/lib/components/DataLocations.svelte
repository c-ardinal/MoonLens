<script lang="ts">
  import { t } from '$lib/i18n';
  import { onMount } from 'svelte';
  import { FolderOpen, RotateCcw, Trash2 } from 'lucide-svelte';
  import {
    changeModelsDir,
    checkModelsDir,
    dataLocations,
    deleteOrphanLlmFile,
    listOrphanLlmFiles,
    onModelsMoveProgress,
    pickModelsDir,
    type DataLocations,
    type ModelsDirCheck,
    type OrphanFile
  } from '$lib/ipc';
  import { errorText } from '$lib/errors';
  import { notify } from '$lib/toast.svelte';
  import { modelsDirChanged } from '$lib/models-dir.svelte';
  import SettingRow from './SettingRow.svelte';

  let info = $state<DataLocations | null>(null);
  /** Model files no current catalog entry owns (older versions). */
  let orphans = $state<OrphanFile[]>([]);
  let error = $state<string | null>(null);

  const size = (n: number) =>
    n >= 1_073_741_824 ? `${(n / 1_073_741_824).toFixed(1)} GB` : `${(n / 1_048_576).toFixed(1)} MB`;

  /** 保存先の行：パスは説明欄へ表示（行内は項目名と容量のみ）。 */
  const places = $derived(
    info
      ? [
          { id: 'models', label: t('common:models'), value: size(info.models_bytes), path: info.models_dir },
          { id: 'data', label: t('data-locations:history_cache_extensions'), value: size(info.data_bytes), path: info.data_dir },
          { id: 'config', label: t('data-locations:settings_file'), value: '', path: info.config_dir },
          ...(info.log_dir
            ? [{ id: 'log', label: t('data-locations:logs'), value: t('data-locations:attach_to_bug_reports'), path: info.log_dir }]
            : [])
        ]
      : []
  );

  async function refresh() {
    try {
      [info, orphans] = await Promise.all([dataLocations(), listOrphanLlmFiles()]);
    } catch (e) {
      error = errorText(e);
    }
  }

  onMount(refresh);

  /** 変更先の確認中（既存モデルの移動・移動せず変更の選択待ち）。 */
  let pending = $state<{ arg: string; check: ModelsDirCheck } | null>(null);
  /** 移動の進捗（0〜100）。null：未実行。 */
  let movePct = $state<number | null>(null);
  const busy = $derived(movePct !== null);

  onMount(() => {
    const off = onModelsMoveProgress((p) => {
      if (movePct !== null) movePct = Math.floor((p.copied * 100) / Math.max(1, p.total));
    });
    return () => void off.then((f) => f());
  });

  /** `arg`：変更先（空文字列：既定の保存先）。 */
  async function prepare(arg: string) {
    error = null;
    try {
      const check = await checkModelsDir(arg);
      if (check.problem) {
        error = check.problem;
        return;
      }
      if (!check.has_models) await apply(arg, false, check.path);
      else pending = { arg, check };
    } catch (e) {
      error = errorText(e);
    }
  }

  async function pick() {
    const path = await pickModelsDir().catch((e) => {
      error = errorText(e);
      return null;
    });
    if (path) await prepare(path);
  }

  async function apply(arg: string, move: boolean, path: string) {
    pending = null;
    error = null;
    if (move) movePct = 0;
    try {
      const left = await changeModelsDir(arg, move);
      modelsDirChanged();
      notify(t(move ? 'data-locations:models_moved' : 'data-locations:models_folder_changed', { path }));
      if (left > 0) notify(t('data-locations:old_files_remain'));
    } catch (e) {
      error = errorText(e);
    } finally {
      movePct = null;
    }
    await refresh();
  }

  async function removeOrphan(name: string) {
    error = null;
    try {
      await deleteOrphanLlmFile(name);
      notify(t('common:name_deleted', { name }));
    } catch (e) {
      error = errorText(e);
    }
    await refresh();
  }
</script>

{#if info}
  <SettingRow id="data:version" help={t('data-locations:version_version', { version: info.version })}>
    <div class="srow">
      <span class="row-label">{t('data-locations:version')}</span>
      <span class="row-ctl"><span class="row-value">{info.version}</span></span>
    </div>
  </SettingRow>
  {#each places as p (p.id)}
    <SettingRow id="data:{p.id}" help={t('data-locations:location_path', { path: p.path })}>
      <div class="srow">
        <span class="row-label">{p.label}</span>
        <span class="row-ctl">
          {#if p.id === 'models'}
            <span class="row-value">
              {movePct !== null ? t('data-locations:moving_percent', { p: movePct }) : p.value}
            </span>
            {#if info.models_dir_custom}
              <button
                class="sbtn icon"
                disabled={busy}
                title={t('data-locations:use_builtin_folder')}
                aria-label={t('data-locations:use_builtin_folder')}
                onclick={() => prepare('')}
              >
                <RotateCcw class="h-4 w-4" />
              </button>
            {/if}
            <button
              class="sbtn icon"
              disabled={busy}
              title={t('data-locations:change_models_folder')}
              aria-label={t('data-locations:change_models_folder')}
              onclick={pick}
            >
              <FolderOpen class="h-4 w-4" />
            </button>
          {:else}
            <span class="row-value">{p.value}</span>
          {/if}
        </span>
      </div>
    </SettingRow>
    {#if p.id === 'models' && pending}
      {@const c = pending.check}
      <SettingRow
        id="data:models-move"
        help={c.move_problem ?? t('data-locations:move_or_switch_help', { path: c.path })}
      >
        <div class="srow">
          <span class="row-label" title={c.path}>
            {c.move_problem ?? t('data-locations:existing_models_size', { size: size(c.move_bytes) })}
          </span>
          <span class="row-ctl">
            {#if !c.move_problem}
              <button class="sbtn" onclick={() => apply(pending!.arg, true, c.path)}>{t('data-locations:move')}</button>
            {/if}
            <button class="sbtn" onclick={() => apply(pending!.arg, false, c.path)}>
              {t('data-locations:switch_without_moving')}
            </button>
            <button class="sbtn" onclick={() => (pending = null)}>{t('common:cancel')}</button>
          </span>
        </div>
      </SettingRow>
    {/if}
  {/each}
  {#each orphans as o (o.name)}
    <SettingRow id="data:orphan:{o.name}" help={t('data-locations:a_model_from_an_earlier_version_no', { name: o.name })}>
      <div class="srow">
        <span class="row-label" title={o.name}>{t('data-locations:old_model_name', { name: o.name })}</span>
        <span class="row-ctl">
          <span class="row-value">{size(o.size)}</span>
          <button class="sbtn icon" title={t('common:delete')} aria-label={t('common:delete_name', { name: o.name })} onclick={() => removeOrphan(o.name)}>
            <Trash2 class="h-4 w-4" />
          </button>
        </span>
      </div>
    </SettingRow>
  {/each}
{:else if !error}
  <p class="srow"><span class="row-label">{t('common:loading')}</span></p>
{/if}
{#if error}
  <div class="srow error"><p class="row-label">{error}</p></div>
{/if}
