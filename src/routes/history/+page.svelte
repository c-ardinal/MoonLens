<script module lang="ts">
  /**
   * 一覧の再読込を要する事象（取消による復元・削除失敗）の発生回数。画面の実体間で共有：
   * 削除後に他画面へ遷移し再表示した場合も、取消の結果を表示中の一覧へ反映。
   */
  let restores = $state(0);
  /** 表示中の「取消」付き通知。全消去時に閉鎖（消去後の単独復元を防止）。 */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  const undoToasts = new Set<number>();
</script>

<script lang="ts">
  import { t } from '$lib/i18n';
  import PixelTitle from '$lib/components/PixelTitle.svelte';
  import SubtitleRecordDetail from '$lib/components/SubtitleRecordDetail.svelte';
  import MenuButton from '$lib/components/MenuButton.svelte';
  import { onDestroy, onMount, untrack } from 'svelte';
  import { replay, type Effect } from '$lib/pixel/transition';
  import { Search, Cloud, Cpu, Copy, EllipsisVertical } from 'lucide-svelte';
  import { offerContextItems, type ContextItem } from '$lib/context-menu';
  import { close as closeToast, copyText, notify, notifyError, undoable } from '$lib/toast.svelte';
  import { errorText } from '$lib/errors';
  import {
    HISTORY_FILTERS,
    applyFilter,
    bothText,
    countByFilter,
    dateLabel,
    kindLabel,
    nextSelection,
    type HistoryFilter
  } from '$lib/history';
  import {
    getSettings,
    exportHistoryEntry,
    getSubtitleRecord,
    listHistory,
    onHistoryChanged,
    deleteHistoryEntry,
    restoreHistoryEntry,
    clearHistory,
    type HistoryEntry,
    type SubtitleExportContent,
    type SubtitleExportFormat,
    type SubtitleRecord
  } from '$lib/ipc';

  let q = $state('');
  let entries = $state<HistoryEntry[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let confirmClear = $state(false);
  let refreshTimer: ReturnType<typeof setTimeout> | undefined;
  let keepHistory = $state<boolean | null>(null);
  let filter = $state<HistoryFilter>('all');
  let selectedId = $state<number | null>(null);

  const visible = $derived(applyFilter(entries, filter));
  const counts = $derived(countByFilter(entries));
  const current = $derived(visible.find((e) => e.id === nextSelection(visible, selectedId)) ?? null);

  type CopyWhich = 'source' | 'result' | 'both';

  async function copy(entry: HistoryEntry, which: CopyWhich) {
    if (which === 'source') {
      if (entry.source_text) void copyText(entry.source_text, t('common:source'));
    } else if (which === 'result') {
      if (entry.result_text) void copyText(entry.result_text, resultLabel(entry));
    } else {
      // 字幕記録：行単位で原文・訳文を交互に配置
      const lines = entry.kind === 'subtitle' ? (await getSubtitleRecord(entry.id).catch(() => null))?.lines : undefined;
      void copyText(bothText(entry, lines), t('history:both_texts'));
    }
  }

  /** 結果欄の名称（QR は翻訳なし）。 */
  const resultLabel = (e: HistoryEntry) => (e.kind === 'qr' ? t('history:content') : t('common:translated_text'));
  const resultCopyLabel = (e: HistoryEntry) => (e.kind === 'qr' ? t('history:copy_content') : t('history:copy_translated_text'));

  const CONTENTS: [SubtitleExportContent, string][] = [
    ['translated', 'common:translated_text'],
    ['original', 'common:source'],
    ['both', 'history:both_texts']
  ];

  async function save(e: HistoryEntry, format: SubtitleExportFormat, content: SubtitleExportContent) {
    const label = format === 'srt' ? 'SRT' : t('common:text');
    try {
      const path = await exportHistoryEntry(e.id, format, content);
      if (path) notify(t('subtitle-record-detail:label_exported_file', { label, file: path.split(/[\\/]/).pop() ?? '' }));
    } catch (err) {
      notifyError(t('subtitle-record-detail:label_export_failed_error', { label, error: errorText(err) }));
    }
  }

  /** 出力の内容（訳文・原文・両文）。対象の文がない内容は無効。 */
  const exportChildren = (e: HistoryEntry, format: SubtitleExportFormat): ContextItem[] =>
    CONTENTS.map(([content, label]) => ({
      id: `${format}-${content}`,
      label: content === 'translated' ? resultLabel(e) : t(label),
      enabled: content === 'translated' ? !!e.result_text : content === 'original' ? !!e.source_text : !!(e.source_text || e.result_text),
      run: () => save(e, format, content)
    }));

  /** 一覧の右クリック：一括コピー・出力・削除。 */
  function onItemMenu(e: HistoryEntry) {
    selectedId = e.id;
    const items: ContextItem[] = [
      { id: 'source', label: t('history:copy_source_text'), enabled: !!e.source_text, run: () => copy(e, 'source') },
      { id: 'result', label: resultCopyLabel(e), enabled: !!e.result_text, run: () => copy(e, 'result') },
      { id: 'both', label: t('history:copy_both'), enabled: !!e.source_text && !!e.result_text, run: () => copy(e, 'both') },
      { id: 'txt', label: t('history:export_text'), separator: true, children: exportChildren(e, 'txt') }
    ];
    if (e.kind === 'subtitle') {
      items.push({ id: 'srt', label: t('history:export_srt'), children: exportChildren(e, 'srt') });
    }
    items.push({ id: 'delete', label: t('common:delete'), danger: true, separator: true, run: () => remove(e) });
    offerContextItems(items);
  }

  /** 一覧の再取得。表示は差替えのみ（「読込中」は初回のみ：自動更新・検索時の点滅を防止）。 */
  async function refresh(query = q) {
    error = null;
    try {
      const next = await listHistory({ limit: 500, query });
      // 表示中の項目を固定：自動更新で先頭へ新規項目が入っても詳細を維持
      if (current) selectedId = current.id;
      entries = next;
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  // 初回表示・取消による復元の都度、一覧を読込（検索語の変更は入力側で処理）
  $effect(() => {
    void restores;
    untrack(() => refresh());
  });
  onMount(() => {
    getSettings()
      .then((s) => (keepHistory = s?.storage?.keep_history ?? true))
      .catch(() => {});
  });
  // 他ウィンドウでの翻訳・音声翻訳の記録中の行追加等：一覧へ自動反映（連続発生時は集約）
  let changeTimer: ReturnType<typeof setTimeout> | undefined;
  const stopListening = onHistoryChanged(() => {
    if (changeTimer) clearTimeout(changeTimer);
    changeTimer = setTimeout(() => refresh(), 300);
  }).catch(() => undefined);
  onDestroy(() => {
    if (refreshTimer) clearTimeout(refreshTimer);
    if (changeTimer) clearTimeout(changeTimer);
    void stopListening.then((un) => un?.());
  });

  function onQueryInput(value: string) {
    q = value;
    // Debounce so the backend is not hit on every keystroke.
    if (refreshTimer) clearTimeout(refreshTimer);
    refreshTimer = setTimeout(() => refresh(value), 180);
  }

  /**
   * 個別削除：即時に削除し、通知の「取消」で元の id・日時のまま復元。
   * 削除は実行済みのため、通知の表示中にアプリを終了しても削除結果は維持。
   */
  async function remove(entry: HistoryEntry) {
    // 選択は隣接項目へ移動（先頭への移動を回避）
    const i = visible.findIndex((e) => e.id === entry.id);
    const neighbour = visible[i + 1] ?? visible[i - 1] ?? null;
    // 応答前に一覧から除外：連打時の同一項目への重複操作を防止
    entries = entries.filter((e) => e.id !== entry.id);
    selectedId = neighbour?.id ?? null;
    let deleted: number;
    let record: SubtitleRecord | null;
    try {
      ({ deleted, record } = await deleteHistoryEntry(entry.id));
    } catch (e) {
      notifyError(t('history:delete_failed_error', { error: errorText(e) }));
      restores += 1;
      return;
    }
    // 削除済みの項目（0 行）：取消の対象なし
    if (deleted === 0) return;
    const toast = undoable({
      text: t('history:1_history_item_deleted'),
      failure: t('common:restore_failed'),
      undo: async () => {
        await restoreHistoryEntry($state.snapshot(entry), record);
        selectedId = entry.id;
        restores += 1;
      }
    });
    undoToasts.add(toast);
  }

  async function wipe() {
    try {
      // 件数は実際の削除行数（検索中・500 件超過時は表示件数と不一致）
      // 消去の発行前に「取消」付き通知を閉鎖：消去後の単独復元を防止
      for (const id of undoToasts) closeToast(id, 'dismiss');
      undoToasts.clear();
      const count = await clearHistory();
      entries = [];
      confirmClear = false;
      notify(t('history:history_cleared_count_items', { count }));
    } catch (e) {
      confirmClear = false;
      error = String(e);
    }
  }

  function when(created: number): string {
    const delta = Date.now() / 1000 - created;
    if (delta < 60) return t('history:n_s_ago', { n: Math.floor(delta) });
    if (delta < 3600) return t('history:n_m_ago', { n: Math.floor(delta / 60) });
    if (delta < 86_400) return t('history:n_h_ago', { n: Math.floor(delta / 3600) });
    return t('history:n_d_ago', { n: Math.floor(delta / 86_400) });
  }

  /** 種別の切替演出：タブの並び順で左右。 */
  const filterIndex = (v: string) => HISTORY_FILTERS.findIndex((f) => f.value === v);
  const filterMotion = (a: string, b: string): Effect => (filterIndex(b) > filterIndex(a) ? 'slide-left' : 'slide-right');
</script>

<!-- 画面高へ固定：一覧・詳細は各自でスクロール（画面全体のはみ出し防止） -->
<main class="px-body history mx-auto flex max-w-5xl flex-col gap-4 px-4 py-6 sm:px-6">
  <header class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
    <div>
      <div class="page-title"><PixelTitle text={t('common:history')} tag="h1" height={40} fit /></div>
      <!-- 件数は種別タブ「全件」に表示済み -->
      {#if loading}<p class="text-sm text-ink-muted">{t('common:loading')}</p>{/if}
    </div>
    <div class="flex min-w-0 items-center gap-2">
      <div class="relative min-w-0 flex-1 sm:flex-none">
        <Search
          class="pointer-events-none absolute left-2 top-1/2 h-4 w-4 -translate-y-1/2 text-ink-faint"
        />
        <input
          value={q}
          oninput={(e) => onQueryInput((e.target as HTMLInputElement).value)}
          placeholder={t('history:search')}
          aria-label={t('history:search_history')}
          class="w-full rounded-ml-sm sm:w-72 border border-border bg-surface-elevated py-1.5 pl-7 pr-3 text-sm"
        />
      </div>
      <MenuButton
        icon={EllipsisVertical}
        iconClass="h-4 w-4"
        buttonClass="inline-flex items-center rounded-ml-sm border border-border bg-surface px-3 py-1.5 text-sm text-ink-muted transition hover:border-accent/60 hover:text-ink"
        title={t('history:more_actions')}
        items={[
          {
            id: 'clear',
            label: t('common:clear_all'),
            danger: true,
            enabled: entries.length > 0,
            run: () => (confirmClear = true)
          }
        ]}
      />
    </div>
  </header>

  {#if error}
    <div
      class="rounded-ml border border-red-500/50 bg-red-500/10 p-3 text-sm text-red-500"
    >
      {t('history:error_error', { error })}
    </div>
  {/if}

  {#if !loading && entries.length === 0}
    <div
      class="rounded-ml border border-dashed border-border bg-surface-elevated p-8 text-center text-ink-muted"
    >
      {#if q.trim().length > 0}
        <p class="break-words">{t('history:no_results_for_q', { q })}</p>
      {:else if keepHistory === false}
        <p>{t('history:history_is_off')}<a href="/settings/#section-history" class="text-accent underline-offset-2 hover:underline">{t('history:change_in_settings')}</a></p>
      {:else}
        <p>{t('history:no_history_yet_translations_appear_here')}</p>
      {/if}
    </div>
  {:else if entries.length > 0}
    <div
      class="scrollbar-minimal flex gap-1 overflow-x-auto"
      role="tablist"
      aria-label={t('history:type')}
    >
      {#each HISTORY_FILTERS.filter((f) => f.value === 'all' || f.value === filter || counts[f.value] > 0) as f (f.value)}
        <button
          role="tab"
          aria-selected={filter === f.value}
          class="inline-flex shrink-0 items-center gap-1.5 rounded-ml-sm px-3 py-1.5 text-sm transition {filter === f.value
            ? 'bg-accent-soft text-ink'
            : 'text-ink-muted hover:bg-surface-muted hover:text-ink'}"
          onclick={() => (filter = f.value)}
        >
          {t(f.label)}
          <span class="text-xs tabular-nums text-ink-faint">{counts[f.value]}</span>
        </button>
      {/each}
    </div>

    <div class="grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)] gap-3 sm:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
      <ul
        class="scrollbar-minimal flex min-h-0 flex-col gap-1.5 overflow-y-auto"
        aria-label={t('history:history_list')}
        use:replay={{ key: filter, effect: filterMotion }}
      >
        {#if visible.length === 0}
          <li class="rounded-ml border border-dashed border-border p-6 text-center text-sm text-ink-muted">
            {t('common:no_results')}
          </li>
        {/if}
        {#each visible as e (e.id)}
          <li>
            <button
              class="w-full rounded-ml border px-2.5 py-[var(--ml-row-pad)] text-left transition {current?.id === e.id
                ? 'border-accent/60 bg-accent-soft'
                : 'border-border bg-surface-elevated hover:border-accent/40'}"
              aria-current={current?.id === e.id ? 'true' : undefined}
              onclick={() => (selectedId = e.id)}
              oncontextmenu={() => onItemMenu(e)}
              onkeydown={(ev) => {
                if (ev.key === 'Delete') {
                  ev.preventDefault();
                  void remove(e);
                }
              }}
            >
              <span class="flex items-center gap-2 text-xs text-ink-faint">
                <span class="rounded-full bg-surface-muted px-2 py-0.5">{kindLabel(e.kind)}</span>
                <time datetime={new Date(e.created_at * 1000).toISOString()}>{when(e.created_at)}</time>
              </span>
              <span class="mt-1 line-clamp-2 break-words text-sm leading-snug">
                {e.result_text ?? e.source_text ?? ''}
              </span>
            </button>
          </li>
        {/each}
      </ul>

      {#if current}
        {#snippet section(label: string, copyLabel: string, text: string, cls: string)}
          <div>
            <div class="mb-1 flex items-center justify-between">
              <h2 class="text-xs font-medium text-ink-muted">{label}</h2>
              <button class="sbtn icon neutral" title={copyLabel} aria-label={copyLabel} onclick={() => copyText(text, label)}>
                <Copy class="h-3.5 w-3.5" />
              </button>
            </div>
            <p class="leading-relaxed break-words whitespace-pre-wrap {cls}">{text}</p>
          </div>
        {/snippet}
        {#snippet plain()}
          {#if current.source_text}
            {@render section(t('common:source'), t('history:copy_source_text'), current.source_text, 'font-mono text-xs text-ink-muted')}
          {/if}
          {#if current.result_text}
            {@render section(resultLabel(current), resultCopyLabel(current), current.result_text, 'text-sm')}
          {/if}
        {/snippet}

        <section
          class="flex min-h-0 min-w-0 flex-col rounded-ml border border-border bg-surface-elevated shadow-ml"
          aria-label={t('history:history_details')}
          use:replay={{ key: current.id, effect: 'open' }}
        >
          {#if current.kind === 'subtitle'}
            <SubtitleRecordDetail entry={current} {plain} />
          {:else}
            <div class="flex flex-wrap items-center gap-2 border-b border-border px-4 py-3 text-xs text-ink-faint">
              <span class="rounded-full bg-surface-muted px-2 py-0.5">{kindLabel(current.kind)}</span>
              <time datetime={new Date(current.created_at * 1000).toISOString()}>{dateLabel(current.created_at)}</time>
              {#if current.provider}
                <span class="inline-flex items-center gap-1 font-mono">
                  {#if current.via_cloud}
                    <Cloud class="h-3 w-3 text-accent" />
                  {:else}
                    <Cpu class="h-3 w-3" />
                  {/if}
                  {current.provider}
                </span>
              {/if}
            </div>
            <div class="scrollbar-minimal flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
              {@render plain()}
            </div>
          {/if}
        </section>
      {/if}
    </div>
  {/if}
</main>

{#if confirmClear}
  <div
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-6"
    role="presentation"
    onclick={() => (confirmClear = false)}
  >
    <div
      class="w-full max-w-md rounded-ml border border-border bg-surface-elevated p-5 shadow-ml-lg"
      role="dialog"
      aria-modal="true"
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
      onkeydown={(e) => e.key === 'Escape' && (confirmClear = false)}
    >
      <h2 class="text-base font-semibold">{t('history:delete_all_history')}</h2>
      <p class="mt-1 text-sm text-ink-muted">{t('history:this_cannot_be_undone')}</p>
      <div class="mt-4 flex justify-end gap-2">
        <button
          class="rounded-ml-sm border border-border bg-surface px-3 py-1.5 text-sm"
          onclick={() => (confirmClear = false)}
        >
          {t('history:cancel')}
        </button>
        <button
          class="rounded-ml-sm bg-red-500 px-3 py-1.5 text-sm font-medium text-white"
          onclick={wipe}
        >
          {t('common:delete')}
        </button>
      </div>
    </div>
  </div>
{/if}

