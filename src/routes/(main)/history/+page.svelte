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
  import VirtualList from '$lib/components/VirtualList.svelte';
  import HistoryText from '$lib/components/HistoryText.svelte';
  import StepTimingTable from '$lib/components/StepTimingTable.svelte';
  import { onDestroy, onMount, untrack } from 'svelte';
  import { goto } from '$app/navigation';
  import { replay, type Effect } from '$lib/pixel/transition';
  import { Search, EllipsisVertical } from 'lucide-svelte';
  import InfoButton from '$lib/components/InfoButton.svelte';
  import { historyInfo } from '$lib/info-rows';
  import { offerContextItems, type ContextItem } from '$lib/context-menu';
  import { close as closeToast, copyText, notify, notifyError, undoable } from '$lib/toast.svelte';
  import { errorText } from '$lib/errors';
  import { formatDate } from '$lib/date-format.svelte';
  import {
    HISTORY_FILTERS,
    applyFilter,
    bothText,
    countByFilter,
    hasRecord,
    hasTimedRecord,
    kindLabel,
    nextSelection,
    rangeIds,
    reopenable,
    relativeLabel,
    selectedEntries,
    toggleId,
    type HistoryFilter
  } from '$lib/history';
  import {
    getSettings,
    exportHistoryEntries,
    getHistoryEntry,
    getSubtitleRecord,
    listHistory,
    onHistoryChanged,
    deleteHistoryEntry,
    restoreHistoryEntry,
    clearHistory,
    type HistoryEntry,
    type HistoryPage,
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
  /** 開発者機能（developer.enabled）：履歴詳細へ処理時間の内訳を表示。 */
  let developer = $state(false);
  let filter = $state<HistoryFilter>('all');
  /** 詳細欄の表示項目（最後にクリックした項目）。 */
  let selectedId = $state<number | null>(null);
  /** 複数選択（Ctrl・Shift＋クリック）。空は詳細欄の項目のみ選択。 */
  let selectedIds = $state<number[]>([]);
  /** Shift＋クリックの範囲の起点。 */
  let anchorId: number | null = null;

  const visible = $derived(applyFilter(entries, filter));
  const counts = $derived(countByFilter(entries));
  const current = $derived(visible.find((e) => e.id === nextSelection(visible, selectedId)) ?? null);
  /** 操作対象（表示順、表示外は除外）。 */
  const targets = $derived(selectedEntries(visible, selectedIds, current));
  const targetIds = $derived(targets.map((e) => e.id));

  /** 1 件の選択（通常のクリック・未選択項目の右クリック）。 */
  function selectOne(id: number | null) {
    selectedId = id;
    selectedIds = id === null ? [] : [id];
    anchorId = id;
  }

  function onItemClick(e: HistoryEntry, ev: MouseEvent) {
    if (ev.shiftKey) {
      selectedIds = rangeIds(visible, anchorId ?? current?.id ?? null, e.id);
    } else if (ev.ctrlKey || ev.metaKey) {
      selectedIds = toggleId(targetIds, e.id);
      anchorId = e.id;
    } else {
      selectOne(e.id);
      return;
    }
    selectedId = e.id;
  }

  let listEl = $state<HTMLDivElement | null>(null);

  /** 全文の行（一覧の項目は先頭のみ）。全文の項目はそのまま。 */
  async function fullOf(e: HistoryEntry): Promise<HistoryEntry> {
    if (!e.truncated) return e;
    return (await getHistoryEntry(e.id).catch(() => null)) ?? e;
  }

  /** 詳細欄の項目の全文（読込中は null）。 */
  let detail = $state<HistoryEntry | null>(null);
  $effect(() => {
    const e = current;
    if (!e) {
      detail = null;
      return;
    }
    if (!e.truncated) {
      detail = e;
      return;
    }
    if (untrack(() => detail?.id) !== e.id) detail = null;
    fullOf(e).then((full) => {
      if (current?.id === full.id) detail = full;
    });
  });
  /** 一覧のキー操作（一覧へのフォーカス中のみ）：Ctrl＋A で表示中の全件、Esc で選択解除。 */
  function onListKey(ev: KeyboardEvent) {
    if (!listEl?.contains(document.activeElement)) return;
    if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === 'a') {
      ev.preventDefault();
      selectedIds = visible.map((e) => e.id);
    } else if (ev.key === 'Escape') {
      selectOne(current?.id ?? null);
    }
  }

  type CopyWhich = 'source' | 'result' | 'both';

  /** コピー：複数件は表示順で連結（項目間は空行区切り）。 */
  async function copy(list: HistoryEntry[], which: CopyWhich) {
    const parts = await Promise.all(
      list.map(async (item) => {
        const e = await fullOf(item);
        if (which === 'source') return e.source_text ?? '';
        if (which === 'result') return e.result_text ?? '';
        // 字幕記録：行単位で原文・訳文を交互に配置
        const lines = hasRecord(e.kind) ? (await getSubtitleRecord(e.id).catch(() => null))?.lines : undefined;
        return bothText(e, lines);
      })
    );
    const text = parts.filter(Boolean).join('\n\n');
    if (!text) return;
    const label = which === 'source' ? t('common:source') : which === 'result' ? resultLabel(list) : t('common:both');
    void copyText(text, label);
  }

  /** 結果欄の名称（QR は翻訳なし）。複数件は全件 QR の場合のみ「内容」。 */
  const isQr = (list: HistoryEntry[]) => list.length > 0 && list.every((e) => e.kind === 'qr');
  const resultLabel = (list: HistoryEntry[]) => (isQr(list) ? t('history:content') : t('common:translated_text'));
  const resultCopyLabel = (list: HistoryEntry[]) => (isQr(list) ? t('history:copy_content') : t('common:copy_translation'));

  /** 内容の選択肢（コピー・出力で共通の順序：訳文・原文・併記）。 */
  const CONTENTS: [SubtitleExportContent, string][] = [
    ['translated', 'common:translated_text'],
    ['original', 'common:source'],
    ['both', 'common:both']
  ];
  const COPY_OF: Record<SubtitleExportContent, CopyWhich> = { translated: 'result', original: 'source', both: 'both' };

  async function save(list: HistoryEntry[], format: SubtitleExportFormat, content: SubtitleExportContent) {
    const label = format === 'srt' ? 'SRT' : t('common:text');
    try {
      const path = await exportHistoryEntries(
        list.map((e) => e.id),
        format,
        content
      );
      if (path) notify(t('subtitle-record-detail:label_exported_file', { label, file: path.split(/[\\/]/).pop() ?? '' }));
    } catch (err) {
      notifyError(t('subtitle-record-detail:label_export_failed_error', { label, error: errorText(err) }));
    }
  }

  /**
   * コピー・出力の内容の副メニュー（訳文・原文・併記）。対象の文が 1 件もない内容は無効。
   * 併記のコピーは選択全体に原文・訳文の双方が必要（片方のみは訳文・原文のコピーと同一）。
   */
  function contentChildren(
    list: HistoryEntry[],
    prefix: string,
    run: (content: SubtitleExportContent) => void,
    bothNeedsBoth: boolean
  ): ContextItem[] {
    const has = (pick: (e: HistoryEntry) => boolean) => list.some(pick);
    return CONTENTS.map(([content, label]) => ({
      id: `${prefix}-${content}`,
      label: content === 'translated' ? resultLabel(list) : t(label),
      enabled:
        content === 'translated'
          ? has((e) => !!e.result_text)
          : content === 'original'
            ? has((e) => !!e.source_text)
            : bothNeedsBoth
              ? has((e) => !!e.source_text) && has((e) => !!e.result_text)
              : has((e) => !!(e.source_text || e.result_text)),
      run: () => run(content)
    }));
  }

  /**
   * 一覧の右クリック：コピー・出力（各内容の副メニュー）・削除。
   * 選択中の項目上は選択全体、未選択の項目上は当該 1 件へ選択を変更。SRT は 1 件のみ。
   */
  function onItemMenu(e: HistoryEntry) {
    if (!targetIds.includes(e.id)) selectOne(e.id);
    const list = selectedEntries(visible, selectedIds, current);
    const items: ContextItem[] = [
      { id: 'copy', label: t('common:copy'), children: contentChildren(list, 'copy', (c) => copy(list, COPY_OF[c]), true) },
      {
        id: 'txt',
        label: t('common:export_text'),
        separator: true,
        children: contentChildren(list, 'txt', (c) => save(list, 'txt', c), false)
      }
    ];
    if (list.some((x) => hasTimedRecord(x.kind))) {
      items.push({
        id: 'srt',
        label: t('common:export_srt'),
        enabled: list.length === 1,
        children: contentChildren(list, 'srt', (c) => save(list, 'srt', c), false)
      });
    }
    // ファイル翻訳の画像・文書・音声・動画（翻訳元のファイルの記録あり）：保存済みの結果を再表示
    if (list.length === 1 && reopenable(list[0])) {
      const id = list[0].id;
      items.push({ id: 'open-file', label: t('history:open_in_file'), separator: true, run: () => goto(`/file/?history=${id}`) });
    }
    items.push({ id: 'delete', label: t('common:delete'), danger: true, separator: true, run: () => remove(list) });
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
      .then((s) => {
        keepHistory = s?.storage?.keep_history ?? true;
        developer = s?.developer?.enabled === true;
      })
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
   * 削除（複数件は一括）：即時に削除し、通知の「取消」で元の id・日時のまま全件復元。
   * 削除は実行済みのため、通知の表示中にアプリを終了しても削除結果は維持。
   */
  async function remove(list: HistoryEntry[]) {
    if (list.length === 0) return;
    const ids = list.map((e) => e.id);
    // 選択は隣接項目へ移動（先頭への移動を回避）
    const last = visible.findIndex((e) => e.id === ids[ids.length - 1]);
    const rest = (from: HistoryEntry[]) => from.find((e) => !ids.includes(e.id)) ?? null;
    const neighbour = rest(visible.slice(last + 1)) ?? rest(visible.slice(0, Math.max(0, last)).reverse());
    const snapshots = list.map((e) => $state.snapshot(e));
    // 応答前に一覧から除外：連打時の同一項目への重複操作を防止
    entries = entries.filter((e) => !ids.includes(e.id));
    selectOne(neighbour?.id ?? null);
    const done: { entry: HistoryEntry; record: SubtitleRecord | null; pages: HistoryPage[] }[] = [];
    let failure: unknown = null;
    for (const entry of snapshots) {
      try {
        const deleted = await deleteHistoryEntry(entry.id);
        // 削除済みの項目（0 行）：取消の対象なし。取消は削除前の全文で復元（一覧の項目は先頭のみ）
        if (deleted.deleted > 0) done.push({ entry: deleted.entry ?? entry, record: deleted.record, pages: deleted.pages });
      } catch (e) {
        failure = e;
      }
    }
    if (failure !== null) {
      notifyError(t('history:delete_failed_error', { error: errorText(failure) }));
      restores += 1;
    }
    if (done.length === 0) return;
    const toast = undoable({
      text: done.length === 1 ? t('history:1_history_item_deleted') : t('history:n_items_deleted', { count: done.length }),
      failure: t('common:restore_failed'),
      undo: async () => {
        for (const d of done) await restoreHistoryEntry(d.entry, d.record, d.pages);
        selectedId = done[0].entry.id;
        selectedIds = done.map((d) => d.entry.id);
        anchorId = selectedId;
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
      selectOne(null);
      confirmClear = false;
      notify(t('history:history_cleared_count_items', { count }));
    } catch (e) {
      confirmClear = false;
      error = String(e);
    }
  }

  /** 種別の切替演出：タブの並び順で左右。 */
  const filterIndex = (v: string) => HISTORY_FILTERS.findIndex((f) => f.value === v);
  const filterMotion = (a: string, b: string): Effect => (filterIndex(b) > filterIndex(a) ? 'slide-left' : 'slide-right');
</script>

<svelte:window onkeydown={onListKey} />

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
    <div class="flex min-w-0 items-center gap-2">
    <div
      class="scrollbar-minimal flex min-w-0 gap-1 overflow-x-auto"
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
    {#if targets.length > 1}
      <span class="ml-auto shrink-0 text-sm tabular-nums text-ink-muted" role="status">{t('history:n_selected', { n: targets.length })}</span>
    {/if}
    </div>

    <div class="grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)] gap-3 sm:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
      <div class="flex min-h-0 flex-col" use:replay={{ key: filter, effect: filterMotion }}>
        <VirtualList
          items={visible}
          key={(e) => e.id}
          estimate={64}
          gap={6}
          class="scrollbar-minimal min-h-0 flex-1"
          label={t('history:history_list')}
          bind:element={listEl}
        >
          {#snippet empty()}
            <div class="rounded-ml border border-dashed border-border p-6 text-center text-sm text-ink-muted" role="listitem">
              {t('common:no_results')}
            </div>
          {/snippet}
          {#snippet row(e)}
            <button
              class="w-full rounded-ml border px-2.5 py-[var(--ml-row-pad)] text-left transition {targetIds.includes(e.id)
                ? 'border-accent/60 bg-accent-soft'
                : 'border-border bg-surface-elevated hover:border-accent/40'}"
              aria-current={current?.id === e.id ? 'true' : undefined}
              aria-pressed={targetIds.includes(e.id)}
              onclick={(ev) => onItemClick(e, ev)}
              oncontextmenu={() => onItemMenu(e)}
              onkeydown={(ev) => {
                if (ev.key === 'Delete') {
                  ev.preventDefault();
                  // 対象は強調表示中の選択（フォーカス位置の行ではない）
                  if (targets.length > 0) void remove(targets);
                }
              }}
            >
              <span class="flex items-center gap-2 text-xs text-ink-faint">
                <span class="rounded-full bg-surface-muted px-2 py-0.5">{kindLabel(e.kind)}</span>
                <time datetime={new Date(e.created_at * 1000).toISOString()}>{relativeLabel(e.created_at)}</time>
              </span>
              <span class="mt-1 line-clamp-2 break-words text-sm leading-snug">
                {e.result_text ?? e.source_text ?? ''}
              </span>
            </button>
          {/snippet}
        </VirtualList>
      </div>

      {#if current}
        {#snippet plain()}
          {#if detail}
            <HistoryText entry={detail} resultLabel={resultLabel([detail])} resultCopyLabel={resultCopyLabel([detail])} />
          {:else}
            <p class="p-4 text-sm text-ink-muted">{t('common:loading')}</p>
          {/if}
        {/snippet}

        <section
          class="flex min-h-0 min-w-0 flex-col rounded-ml border border-border bg-surface-elevated shadow-ml"
          aria-label={t('history:history_details')}
          use:replay={{ key: current.id, effect: 'open' }}
        >
          {#if hasRecord(current.kind)}
            {#if detail}
              <SubtitleRecordDetail entry={detail} {plain} />
            {:else}
              <p class="p-4 text-sm text-ink-muted">{t('common:loading')}</p>
            {/if}
          {:else}
            <div class="flex flex-wrap items-center gap-2 border-b border-border px-4 py-3 text-xs text-ink-faint">
              <time datetime={new Date(current.created_at * 1000).toISOString()}>{formatDate(current.created_at)}</time>
              <span class="ml-auto"><InfoButton rows={historyInfo(current)} /></span>
            </div>
            {@render plain()}
            <!-- 開発者機能：処理時間の内訳（本文の下、常時表示） -->
            {#if developer && detail?.timing}
              <StepTimingTable timing={detail.timing} />
            {/if}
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
        <button class="sbtn" onclick={() => (confirmClear = false)}>{t('common:cancel')}</button>
        <button class="sbtn danger" onclick={wipe}>{t('common:delete')}</button>
      </div>
    </div>
  </div>
{/if}

