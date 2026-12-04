<script lang="ts">
  import { t } from '$lib/i18n';
  import PixelTitle from '$lib/components/PixelTitle.svelte';
  import ImageTranslate, { type ImageInput } from '$lib/components/ImageTranslate.svelte';
  import FileSubtitle from '$lib/components/FileSubtitle.svelte';
  import { onDestroy, onMount, untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import { goto, replaceState } from '$app/navigation';
  import { page as appPage } from '$app/state';
  import { Captions, ChevronLeft, ChevronRight, Clapperboard, FileDown, FileText, FolderOpen, ImageIcon, Pause, Play, Square, Trash2, X } from 'lucide-svelte';
  import type { MenuAction } from '$lib/context-menu';
  import MenuButton from '$lib/components/MenuButton.svelte';
  import {
    cancelFileSubtitle,
    removeFileSubtitle,
    resumeFileSubtitle,
    clearFileSubtitle,
    fileSubtitleCues,
    fileSubtitleMediaUrl,
    fileSubtitleStatus,
    onFileSubtitle,
    pickInputFiles,
    readImageFile,
    exportDocumentText,
    exportDocumentPdf,
    readPdfFile,
    startFileSubtitle,
    translateDocumentPage,
    translateImage,
    openHistoryFile,
    type HistoryFile,
    type CaptureFlowResult
  } from '$lib/ipc';
  import {
    IDLE,
    PHASE_LABELS,
    applyUpdate,
    isJob,
    statusOf,
    type FileSubtitleCue,
    type FileSubtitleStatus
  } from '$lib/file-subtitle';
  import { fileEntries, mediaEntryId, sheetEntryId, sheetState, type FileChoice, type FileEntry, type SheetFile } from '$lib/file-list';
  import { entryDetail } from '$lib/file-status';
  import StatusDetail from '$lib/components/StatusDetail.svelte';
  import { statusMark } from '$lib/status';
  import { MEDIA_MARKS } from '$lib/file-list';
  import { markDetail } from '$lib/file-status';
  import { MAX_IMAGE_BYTES, baseName, firstImageFile } from '$lib/image-translate';
  import { fileKind, initialView, type FileView } from '$lib/file-open';
  import { errorText, parseError, type UiError } from '$lib/errors';
  import { notify, notifyError } from '$lib/toast.svelte';
  import { BatchReset, SheetBatch } from '$lib/sheet-batch.svelte';
  import { documentText, documentTextName, type DocumentTextContent } from '$lib/document-text';
  import { buildPdf, pointsOfPixels, translatedPdfName, type PdfPageImage } from '$lib/pdf-export';
  import { paintTranslatedPage, paintTranslation } from '$lib/translated-page';
  import { fileDrop, takeDropped } from '$lib/file-drop.svelte';
  import { openPdf, type PdfDocument, type RenderedPage } from '$lib/pdf-document';
  import { contextTail, isComplete } from '$lib/pdf-lines';
  import { SheetCache } from '$lib/sheet-cache';
  import { normalTurn, rotateImage } from '$lib/image-rotate';
  import { fileSplit } from '$lib/file-split.svelte';

  /** 表示中の画面。ファイルの種別で確定（画像：画像翻訳、動画・音声：字幕生成）。 */
  let view = $state<FileView>('idle');
  let image = $state<ImageInput | null>(null);
  /** 字幕生成のジョブ（画像の表示中も本体側で継続）。 */
  let status = $state<FileSubtitleStatus>(IDLE);
  const job = $derived(isJob(status) ? status : null);
  /** 表示中の音声・動画（ファイルの通番）。null：処理対象（次のファイルへ追従）。 */
  let mediaFile = $state<number | null>(null);
  /** 表示中の音声・動画の状態（処理中・終了済み）。 */
  const shownJob = $derived(statusOf(status, mediaFile) ?? job);
  /** 表示中の音声・動画の字幕の全件（再生画面の同期表示・一覧用）。 */
  let cues = $state<FileSubtitleCue[]>([]);
  /** 表示中の音声・動画の再生用 URL。 */
  let media = $state<string | null>(null);
  let error = $state<UiError | null>(null);
  const dragging = $derived(fileDrop.dragging);
  /**
   * 表示対象の一覧（ファイル選択・ドロップ）と表示中の番号。画像は 1 件、PDF はページ単位
   * （`page`：1 始まり）。ペースト画像は一覧外。
   */
  type Sheet = { path: string; page: number | null; pages: number };
  let sheets = $state<Sheet[]>([]);
  let sheetAt = $state(0);
  /** 利用者の中止（ファイル単位）：一括翻訳の対象外のファイルのパス。 */
  const heldPaths = new SvelteSet<string>();
  /** 開いた PDF 文書（ファイルの追加で追記、一覧の消去で破棄）。 */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  let docs = new Map<string, PdfDocument>();
  /** 項目の翻訳結果（キー：訳文言語・回転・項目）。再表示時の再翻訳を回避、一括翻訳の書出しへ使用。 */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  let results = new Map<string, CaptureFlowResult>();
  /** 未翻訳のブロックが残る結果（途中の失敗、キーは `results` と同一）。書出しのみに使用（原文で出力）。 */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  let partials = new Map<string, CaptureFlowResult>();
  const resultKey = (target: string, turn: number, key: string) => `${target}|${turn}|${key}`;
  /** 項目単位の回転（時計回り、キー：`sheetKey`）。PDF の未指定のページは文字方向から自動判定。 */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  let turns = new Map<string, number>();
  const sheetKey = (path: string, page: number | null) => `${page ?? 0}|${path}`;
  /** ファイル単位の除外の世代（除外前の処理中の翻訳による結果・回転の再登録を抑止）。 */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  const removals = new Map<string, number>();
  /** ペースト画像（回転時の再表示用、一覧外）。 */
  let pasted = $state.raw<{ bytes: Uint8Array; name: string } | null>(null);
  const PASTED = 'pasted';
  /** 履歴から開いたファイルの訳文言語（初回の表示で使用、以降は選択中の言語）。 */
  let historyTarget: string | null = null;
  /** 画面の初期化（ジョブの状態の取得）の完了。ドロップの処理は完了後。 */
  let ready = $state(false);
  let opened = 0;
  const unlisteners: (() => void)[] = [];

  /** 画像を表示。表示の可否を返却（不可の場合は理由を通知）。 */
  function showImage(bytes: Uint8Array, name: string): boolean {
    if (bytes.byteLength > MAX_IMAGE_BYTES) {
      error = { code: 'error', message: t('common:image_too_large_limit_40_mb'), fix: null };
      return false;
    }
    image = { id: ++opened, bytes, name };
    view = 'image';
    return true;
  }

  /** 項目の表示画像（PDF：描画結果、画像：回転後の画像）。 */
  type Loaded = { bytes: Uint8Array; rendered: RenderedPage | null };
  /**
   * 作成済みの表示画像（キー：回転・項目、PDF の自動判定は `auto`）。再表示・回転の復帰・
   * 先読み・一括翻訳での再作成を回避。容量の上限超過時は最終使用の古い順に破棄。
   */
  const loaded = new SheetCache<Loaded>(64 * 1024 * 1024, (v) => v.bytes.byteLength);

  /** 項目の表示画像（`turn`：回転、省略時は保持中の回転、PDF の未指定は自動判定）。 */
  function loadSheet(item: Sheet, turn = turns.get(sheetKey(item.path, item.page))): Promise<Loaded> {
    const key = sheetKey(item.path, item.page);
    const doc = item.page == null ? null : docs.get(item.path);
    const page = item.page;
    if (doc && page != null) {
      return loaded
        .get(`${turn ?? 'auto'}|${key}`, async () => {
          const rendered = await doc.page(page, turn);
          return { bytes: rendered.png, rendered };
        })
        .then((v) => {
          if (turn == null && v.rendered) loaded.alias(`${v.rendered.turn}|${key}`, v);
          return v;
        });
    }
    const t = turn ?? 0;
    return loaded.get(`${t}|${key}`, async () => ({
      bytes: await rotateImage(new Uint8Array(await readImageFile(item.path)), t),
      rendered: null
    }));
  }

  /** 先読みの世代：後発の表示で従前の先読みを中止。 */
  let prefetches = 0;

  /**
   * 表示中の項目の周辺の先読み（次・前の項目、表示中の項目の次の回転）。表示の完了後に 1 件ずつ実行。
   */
  async function prefetchAround(index: number) {
    const seq = ++prefetches;
    const list = sheets;
    await new Promise((ok) => setTimeout(ok, 0));
    const turnOf = (item: Sheet | undefined) => (item ? turns.get(sheetKey(item.path, item.page)) : undefined);
    const shown = list[index];
    // 順序：次の項目、回転、前の項目（前方への移動時は前の項目が保持済み）
    const near: [Sheet | undefined, number | undefined][] = [
      [list[index + 1], turnOf(list[index + 1])],
      [shown, normalTurn((turnOf(shown) ?? 0) + 90)],
      [list[index - 1], turnOf(list[index - 1])]
    ];
    for (const [item, turn] of near) {
      if (!item) continue;
      if (seq !== prefetches || sheets !== list) return;
      await loadSheet(item, turn).catch(() => {});
    }
  }

  /** 項目の名称（PDF：ファイル名＋ページ番号）。 */
  function sheetName(item: Sheet): string {
    return item.page != null && item.pages > 1
      ? t('file:pdf_page_name', { name: baseName(item.path), page: item.page })
      : baseName(item.path);
  }

  /** 項目の翻訳結果（現在の回転）。 */
  function resultOf(item: Sheet, target: string): CaptureFlowResult | null {
    const key = sheetKey(item.path, item.page);
    return results.get(resultKey(target, turns.get(key) ?? 0, key)) ?? null;
  }

  /** 書出し用の翻訳結果：完了した結果、なければ途中の失敗を含む結果（未翻訳のブロックは原文で出力）。 */
  function exportResultOf(item: Sheet, target: string): CaptureFlowResult | null {
    const key = sheetKey(item.path, item.page);
    return resultOf(item, target) ?? partials.get(resultKey(target, turns.get(key) ?? 0, key)) ?? null;
  }

  /**
   * 項目の翻訳（一括翻訳の実処理）：PDF は描画（表示中は描画済み）・前ページの訳文を文脈へ付与、
   * 画像は回転後の画像。未翻訳のブロックが残る結果（途中の失敗）は保持せず、再表示時に再翻訳。
   */
  async function translateSheet(index: number, target: string, run: number, bytes?: Uint8Array) {
    const item = sheets[index];
    if (!item) throw new Error('sheet unavailable');
    const key = sheetKey(item.path, item.page);
    const removal = removals.get(item.path) ?? 0;
    const live = () => (removals.get(item.path) ?? 0) === removal;
    let turn = turns.get(key) ?? 0;
    let result: CaptureFlowResult;
    const doc = item.page == null ? null : docs.get(item.path);
    if (doc && item.page != null) {
      const { rendered } = await loadSheet(item);
      if (!rendered) throw new Error('page unavailable');
      if (live()) turns.set(key, rendered.turn);
      turn = rendered.turn;
      const before = sheetKey(item.path, item.page - 1);
      const earlier = results.get(resultKey(target, turns.get(before) ?? 0, before))?.blocks ?? [];
      result = await translateDocumentPage(
        rendered.png,
        {
          lines: rendered.lines,
          earlier: contextTail(earlier),
          document: { path: item.path, page: item.page, turn }
        },
        run,
        target
      );
    } else {
      const image = bytes ?? (await loadSheet(item, turn)).bytes;
      result = await translateImage(image, run, target, { path: item.path, turn });
    }
    if (live()) {
      const at = resultKey(target, turn, key);
      if (isComplete(result)) {
        results.set(at, result);
        partials.delete(at);
      } else partials.set(at, result);
    }
    return result;
  }

  /** 一括翻訳：一覧の全項目を先頭から順次翻訳（表示中の項目を優先）。 */
  const batch = new SheetBatch<CaptureFlowResult>({
    translate: translateSheet,
    done: (index, target) => {
      const item = sheets[index];
      return !!item && resultOf(item, target) !== null;
    },
    variant: (index) => {
      const item = sheets[index];
      return item ? (turns.get(sheetKey(item.path, item.page)) ?? 0) : 0;
    },
    held: (index) => {
      const item = sheets[index];
      return !!item && heldPaths.has(item.path);
    }
  });

  /** 一覧の項目を翻訳の対象として表示（翻訳は一括翻訳の経由、翻訳済みは保持の結果）。 */
  function showSheet(index: number, bytes: Uint8Array) {
    pasted = null;
    const item = sheets[index];
    const key = sheetKey(item.path, item.page);
    const turn = turns.get(key) ?? 0;
    // 履歴からの再表示の初回：保存済みの結果の言語で表示
    const preferred = historyTarget;
    historyTarget = null;
    image = {
      id: ++opened,
      bytes,
      name: sheetName(item),
      target: preferred ?? undefined,
      // 一覧の番号は他のファイルの除外で変化：要求時に項目の現在の番号を解決（除外済みは破棄）
      translate: (shown, run, target) => {
        const at = sheets.findIndex((x) => x.path === item.path && x.page === item.page);
        return at < 0 ? Promise.reject(new BatchReset()) : batch.request(at, target, run, shown);
      },
      cached: (target) => {
        const kept = results.get(resultKey(target, turn, key)) ?? null;
        // 翻訳済みの表示も訳文言語の切替（出力・一括翻訳の言語を表示へ同期）。
        // 未翻訳は直後の表示の要求で切替（表示の項目を優先、進行通知も表示側）
        if (kept) batch.use(target);
        return kept;
      }
    };
    view = 'image';
  }

  /** 出力前の全項目の翻訳の待機中。 */
  let exportWaiting = $state(false);

  /**
   * 出力前の翻訳：未翻訳の項目（中止中・失敗済みを含む）を一括翻訳し、完了まで待機。
   * 中止・一覧の入替時は出力を取消（false）。出力対象の翻訳不可の項目の残存は件数を通知（原文で出力）。
   */
  async function translateAllForExport(from: number, to: number): Promise<boolean> {
    if (exportWaiting || pdfProgress) return false;
    const list = sheets;
    // 出力対象のファイルの中止を解除（出力前に翻訳）
    const path = sheets[from]?.path;
    if (path != null) heldPaths.delete(path);
    exportWaiting = true;
    try {
      if (!(await batch.drain()) || sheets !== list) return false;
      // 出力待機中の当該ファイルの中止（ファイル単位・全ファイル）：出力を取消
      if (path != null && heldPaths.has(path)) return false;
    } finally {
      exportWaiting = false;
    }
    let failed = 0;
    for (let i = from; i < to; i++) if (batch.failedAt(i)) failed++;
    if (failed > 0) notify(t('file:untranslated_exported_as_source', { n: failed }));
    return true;
  }

  /** 表示中のファイルの書出し（出力前に未翻訳の項目を翻訳）。 */
  async function exportText(content: DocumentTextContent) {
    const { start, end } = range;
    if (!(await translateAllForExport(start, end))) return;
    const list = sheets.slice(start, end);
    const target = batch.target ?? 'ja';
    const text = documentText(
      list.map((item) => ({ title: sheetName(item), blocks: exportResultOf(item, target)?.blocks ?? [] })),
      content
    );
    try {
      const first = list[0]?.path ?? null;
      const path = await exportDocumentText(documentTextName(first ?? '', target, content), first, text);
      if (path) notify(t('common:exported_file', { file: baseName(path) }));
    } catch (e) {
      notifyError(t('common:export_failed_error', { error: errorText(e) }));
    }
  }

  /** 翻訳済み PDF の出力の進行（null：出力なし）。 */
  let pdfProgress = $state<{ done: number; total: number } | null>(null);
  /** 翻訳済み PDF の出力の中止の要求。 */
  let pdfCancel = false;
  /** 出力の不可（出力前の翻訳・PDF の作成中、訳文言語の未確定）。 */
  const exporting = $derived(exportWaiting || pdfProgress !== null || batch.target == null);

  /**
   * 翻訳済み PDF の出力：出力前に全項目を翻訳し、1 ページずつ訳文を重ね描き（翻訳不可の項目は原画像）。
   * 対象は表示中のファイル。PDF のページは原寸（ポイント）、画像は 96 dpi 換算。一覧の入替時は中断。
   */
  async function exportPdf() {
    const { start, end } = range;
    if (!(await translateAllForExport(start, end))) return;
    const all = sheets;
    const list = all.slice(start, end);
    const target = batch.target ?? 'ja';
    const fontFamily =
      getComputedStyle(document.documentElement).getPropertyValue('--ml-font-plain').trim() || 'sans-serif';
    pdfProgress = { done: 0, total: list.length };
    pdfCancel = false;
    // JPEG 変換の待機中（変換は描画と別処理）は次項目の描画を並行実行。待機は常に 1 件まで（メモリ抑制）
    let pending: Promise<void> | null = null;
    let live = true;
    try {
      const pages: PdfPageImage[] = [];
      const encode = async (canvas: HTMLCanvasElement, width: number, height: number) => {
        try {
          const blob = await new Promise<Blob | null>((ok) => canvas.toBlob(ok, 'image/jpeg', 0.92));
          if (!blob) throw new Error('page image unavailable');
          pages.push({ jpeg: new Uint8Array(await blob.arrayBuffer()), width, height });
        } finally {
          canvas.width = canvas.height = 0;
        }
        if (live && sheets === all && !pdfCancel) pdfProgress = { done: pages.length, total: list.length };
      };
      for (const item of list) {
        const key = sheetKey(item.path, item.page);
        const doc = item.page == null ? null : docs.get(item.path);
        let canvas: HTMLCanvasElement;
        let points: [number, number] | null = null;
        if (doc && item.page != null) {
          // 描画結果へ直接重ね描き（PNG の変換・再読込とテキスト層の取得を省略）
          const drawn = await doc.draw(item.page, turns.get(key));
          canvas = drawn.canvas;
          points = drawn.points;
          try {
            await paintTranslation(canvas, exportResultOf(item, target), fontFamily);
          } catch (e) {
            canvas.width = canvas.height = 0;
            throw e;
          }
        } else {
          const image = await rotateImage(new Uint8Array(await readImageFile(item.path)), turns.get(key) ?? 0);
          canvas = await paintTranslatedPage(image, exportResultOf(item, target), fontFamily);
        }
        const [width, height] = points ?? pointsOfPixels(canvas.width, canvas.height);
        await pending;
        pending = null;
        if (sheets !== all || pdfCancel) {
          canvas.width = canvas.height = 0;
          return;
        }
        pending = encode(canvas, width, height);
      }
      await pending;
      pending = null;
      if (sheets !== all || pdfCancel) return;
      const first = list[0]?.path ?? '';
      const name = translatedPdfName(first, target);
      const pdf = await buildPdf(pages, name.replace(/\.pdf$/, ''));
      if (pdfCancel) return;
      const path = await exportDocumentPdf(name, first || null, pdf);
      if (path) notify(t('common:exported_file', { file: baseName(path) }));
    } catch (e) {
      // 変換中の項目の失敗は破棄（未処理の例外を回避）
      pending?.catch(() => {});
      notifyError(t('common:export_failed_error', { error: errorText(e) }));
    } finally {
      live = false;
      pdfProgress = null;
    }
  }

  /** ファイル単位の最後に表示のページ（一覧上の番号、ファイルの切替時の復帰用）。 */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  const lastPage = new Map<string, number>();

  /** 画像・PDF のファイル単位の集計（一覧の状態表示用）。 */
  const sheetFiles = $derived.by((): SheetFile[] => {
    void batch.finished;
    void batch.failed;
    const target = batch.target;
    const out: SheetFile[] = [];
    sheets.forEach((item, i) => {
      let f = out.at(-1);
      if (!f || f.path !== item.path) {
        f = {
          path: item.path,
          name: baseName(item.path),
          first: i,
          pages: 0,
          translated: 0,
          failed: 0,
          held: heldPaths.has(item.path)
        };
        out.push(f);
      }
      f.pages++;
      if (target != null && resultOf(item, target)) f.translated++;
      else if (batch.failedAt(i)) f.failed++;
    });
    return out;
  });

  /** 表示中の項目の一覧上の ID（ペースト画像・未表示：null）。 */
  const currentEntry = $derived(
    view === 'image'
      ? !pasted && sheets[sheetAt]
        ? sheetEntryId(sheets[sheetAt].path)
        : null
      : view === 'media' && shownJob
        ? mediaEntryId(shownJob.file)
        : null
  );

  /** 画像・PDF のファイルの未翻訳のページの残存（失敗を除外）。 */
  const pending = (f: SheetFile) => f.translated + f.failed < f.pages;

  /** 全ファイルの中止の可否：翻訳待ちの画像・PDF、処理中・待機中の音声・動画の存在。 */
  const canStopAll = $derived(
    sheetFiles.some((f) => !f.held && pending(f)) || status.phase === 'running' || status.queued.length > 0
  );
  /** 全ファイルの再開の可否：中止・失敗のファイルの存在。 */
  const canResumeAll = $derived(
    sheetFiles.some((f) => (f.held && f.translated < f.pages) || f.failed > 0) ||
      status.finished.some((f) => f.phase === 'cancelled' || f.phase === 'failed')
  );

  /** 全ファイルの翻訳の中止（画像・PDF：処理中の項目の完了後、音声・動画：即時）。 */
  async function stopAll() {
    for (const f of sheetFiles) if (pending(f)) heldPaths.add(f.path);
    if (status.phase !== 'running' && status.queued.length === 0) return;
    try {
      status = await cancelFileSubtitle();
    } catch (e) {
      error = parseError(e);
    }
  }

  /** 全ファイルの翻訳の再開（中止・失敗のファイル、音声・動画は先頭から）。 */
  async function resumeAll() {
    heldPaths.clear();
    batch.resume();
    if (!status.finished.some((f) => f.phase === 'cancelled' || f.phase === 'failed')) return;
    await resumeMedia(null);
  }

  /** 画像・PDF のファイルの中止：一括翻訳の対象外（処理中のページは完了まで継続）。 */
  function stopSheetFile(path: string) {
    heldPaths.add(path);
  }

  /** 画像・PDF のファイルの再開：未翻訳・失敗のページを翻訳。 */
  function resumeSheetFile(f: SheetFile) {
    heldPaths.delete(f.path);
    batch.retry(f.first, f.first + f.pages);
  }

  /** 表示中の音声・動画のファイル（ファイルの通番、非表示：null）。 */
  const shownMedia = () => (view === 'media' && shownJob ? shownJob.file : null);

  /** 音声・動画のファイルの中止（`file`：当該ファイル、待機中は待機の取消）。表示中の場合は当該ファイルの表示を維持。 */
  async function stopMedia(file: number) {
    try {
      const shown = shownMedia() === file;
      status = await cancelFileSubtitle(file);
      if (shown) await showMedia(file);
    } catch (e) {
      error = parseError(e);
    }
  }

  /** 音声・動画の中止・失敗のファイルの再開（先頭から、`file` 未指定：全ファイル）。 */
  async function resumeMedia(file: number | null) {
    try {
      const shown = file != null && shownMedia() === file;
      status = await resumeFileSubtitle(file);
      // 表示中の再開したファイル、または処理対象へ追従中の表示（全ファイルの再開による処理対象の変化）を更新
      if (shown) await showMedia(file);
      else if (file == null && mediaFile == null && view === 'media') await showMedia(null);
    } catch (e) {
      error = parseError(e);
    }
  }

  /**
   * ファイルの一覧からの除外（処理中は中止後に除外）。表示中のファイルの除外後は同じ位置の項目
   * （末尾の場合は直前の項目）を表示、一覧の空の場合はファイル選択の画面。他のファイルの除外は表示を維持。
   */
  async function removeEntry(entry: FileEntry) {
    const before = fileEntries(sheetFiles, status);
    const at = before.findIndex((e) => e.id === entry.id);
    if (at < 0) return;
    const shown = entry.id === currentEntry;
    error = null;
    if (entry.kind === 'sheet') removeSheets(entry.file, shown);
    else {
      try {
        status = await removeFileSubtitle(entry.file);
      } catch (e) {
        error = parseError(e);
        return;
      }
    }
    if (!shown) {
      // 表示中の音声・動画の除外以外：一覧の空の場合のみファイル選択の画面
      if (fileEntries(sheetFiles, status).length === 0 && !pasted) showNothing();
      return;
    }
    const after = fileEntries(sheetFiles, status);
    const next = after[Math.min(at, after.length - 1)];
    if (next) await select(next);
    else showNothing();
  }

  /** 画像・PDF のファイルの一覧からの除外（後続の項目の番号は詰めて維持、`shown`：表示中のファイル）。 */
  function removeSheets(f: SheetFile, shown: boolean) {
    const { path, first, pages } = f;
    const end = first + pages;
    if (shown) {
      shows++;
      pendingAt = null;
    }
    heldPaths.delete(path);
    lastPage.delete(path);
    for (const [p, i] of lastPage) if (i >= end) lastPage.set(p, i - pages);
    docs.get(path)?.close().catch(() => {});
    docs.delete(path);
    // 表示画像・翻訳結果・回転の破棄（同一パスの再取込時は変更後の内容で再作成）
    removals.set(path, (removals.get(path) ?? 0) + 1);
    const ofPath = (key: string) => key.endsWith(`|${path}`);
    loaded.drop(ofPath);
    for (const key of [...results.keys()]) if (ofPath(key)) results.delete(key);
    for (const key of [...partials.keys()]) if (ofPath(key)) partials.delete(key);
    for (const key of [...turns.keys()]) if (ofPath(key)) turns.delete(key);
    prefetches++;
    sheets = [...sheets.slice(0, first), ...sheets.slice(end)];
    batch.remove(first, end, sheets.length);
    if (shown) sheetAt = Math.min(first, Math.max(0, sheets.length - 1));
    else if (sheetAt >= end) sheetAt -= pages;
    if (pendingAt != null && pendingAt >= end) pendingAt -= pages;
  }

  /** 一覧の空の表示（ファイル選択の画面）。 */
  function showNothing() {
    image = null;
    mediaFile = null;
    cues = [];
    media = null;
    view = 'idle';
  }

  /** 行の状態の切替（処理中・待機中：一時停止、一時停止・失敗：再開、以外：空き枠）。 */
  function toggleOf(e: FileEntry): MenuAction {
    const stop = (run: () => unknown): MenuAction => ({ id: 'toggle', icon: Pause, label: t('file-subtitle:pause'), run });
    const resume = (run: () => unknown): MenuAction => ({ id: 'toggle', icon: Play, label: t('subtitle:resume'), run });
    if (e.kind === 'sheet') {
      const f = e.file;
      if (!f.held && pending(f) && sheets.length > 1) return stop(() => stopSheetFile(f.path));
      if ((f.held && f.translated < f.pages) || f.failed > 0) return resume(() => resumeSheetFile(f));
    } else if (e.phase === 'running' || e.phase === 'queued') return stop(() => stopMedia(e.file));
    else if (e.phase === 'cancelled' || e.phase === 'failed') return resume(() => resumeMedia(e.file));
    return { id: 'toggle', icon: Play, label: '', hidden: true, run: () => {} };
  }

  /** 対象欄のファイル一覧（全形式共通）：ファイル名のドロップダウンで切替、行・上端に操作。 */
  const choice = $derived.by((): FileChoice => {
    const entries = fileEntries(sheetFiles, status);
    const at = entries.findIndex((e) => e.id === currentEntry);
    return {
      items: entries.map((e) => ({
        id: e.id,
        label: e.name,
        detail: entryDetail(e),
        run: () => select(e),
        // 状態の直後に状態の切替（中止・再開）、右端に間隔を空けて除外（誤操作の抑止）。
        // 切替の不要な行も空き枠で列の位置を維持
        actions: [toggleOf(e), { id: 'remove', icon: X, label: t('file:remove_from_list'), danger: true, run: () => removeEntry(e) }]
      })),
      // 一覧全体の操作：中止・再開は択一（処理中の有無で片方のみ）、消去は右端に分離
      header: {
        label: t('file:all_files'),
        actions: [
          canStopAll
            ? { id: 'stop-all', icon: Pause, label: t('file:stop_all'), run: stopAll }
            : { id: 'resume-all', icon: Play, label: t('file:resume_all'), hidden: !canResumeAll, run: resumeAll },
          { id: 'clear', icon: Trash2, label: t('file:clear_list'), danger: true, run: clearList }
        ]
      },
      current: currentEntry ?? undefined,
      at: at >= 0 ? at + 1 : undefined,
      count: entries.length
    };
  });

  /** 表示要求の世代：後発の要求（移動・ファイルの選択・ペースト）より前の要求の結果を破棄。 */
  let shows = 0;
  /** 表示中の要求の項目（連続の移動操作は要求中の項目から移動）。 */
  let pendingAt: number | null = null;

  /**
   * 一覧の項目を表示。失敗時は表示中の画面を維持し、理由を通知。
   * 表示の可否を返却（null：後発の要求により破棄）。
   */
  async function showSheetAt(index: number): Promise<boolean | null> {
    const item = sheets[index];
    if (!item) return false;
    const seq = ++shows;
    pendingAt = index;
    error = null;
    try {
      const key = sheetKey(item.path, item.page);
      const { bytes, rendered } = await loadSheet(item);
      if (seq !== shows) return null;
      // 読込中の他のファイルの除外による番号の変化：項目の現在の番号で表示
      const at = sheets.findIndex((s) => s.path === item.path && s.page === item.page);
      if (at < 0) return null;
      if (rendered) {
        turns.set(key, rendered.turn);
        showSheet(at, bytes);
      } else {
        // 容量超過：表示せず理由を通知
        if (bytes.byteLength > MAX_IMAGE_BYTES) {
          showImage(bytes, sheetName(item));
          return false;
        }
        showSheet(at, bytes);
      }
      sheetAt = at;
      lastPage.set(item.path, at);
      void prefetchAround(at);
      return true;
    } catch (e) {
      if (seq !== shows) return null;
      error = item.page == null ? parseError(e) : pdfError(e);
      return false;
    } finally {
      if (seq === shows) pendingAt = null;
    }
  }

  /** 項目の属するファイルの範囲（一覧上の番号、`end` は末尾の次）。 */
  function fileRange(index: number): { start: number; end: number } {
    const path = sheets[index]?.path;
    if (path == null) return { start: 0, end: 0 };
    let start = index;
    while (start > 0 && sheets[start - 1].path === path) start--;
    let end = index + 1;
    while (end < sheets.length && sheets[end].path === path) end++;
    return { start, end };
  }

  /** 表示中のファイルの範囲（PDF のページ送りの対象）。 */
  const range = $derived(fileRange(sheetAt));

  /** 表示中の画像・PDF の集計（対象欄の状態表示：一覧全体でなく表示中のファイル単位）。 */
  const sheetFile = $derived(pasted ? undefined : sheetFiles.find((f) => f.first === range.start));

  /**
   * 表示中のファイル内の前後のページへ移動（`from`：起点、-1 はファイルの先頭の前）。
   * 読込不可のページは理由を通知し、次のページを表示（残りのページへの到達を維持）。
   */
  async function stepSheet(dir: 1 | -1, from = pendingAt ?? sheetAt, within = fileRange(Math.max(0, from))) {
    let skipped: UiError | null = null;
    for (let i = from + dir; i >= within.start && i < within.end; i += dir) {
      const shown = await showSheetAt(i);
      if (shown === null) return;
      if (shown) {
        error = skipped;
        return;
      }
      skipped ??= error;
    }
  }

  /** 表示中の項目（ペースト画像を含む）を時計回りに 90 度回転し、再表示・再翻訳。 */
  async function rotate() {
    if (pasted) {
      const turn = normalTurn((turns.get(PASTED) ?? 0) + 90);
      turns.set(PASTED, turn);
      const seq = ++shows;
      const { bytes, name } = pasted;
      try {
        const turned = await rotateImage(bytes, turn);
        if (seq === shows) showImage(turned, name);
      } catch (e) {
        if (seq === shows) error = parseError(e);
      }
      return;
    }
    const item = sheets[sheetAt];
    if (!item) return;
    const key = sheetKey(item.path, item.page);
    turns.set(key, normalTurn((turns.get(key) ?? 0) + 90));
    batch.recount();
    await showSheetAt(sheetAt);
  }

  /** 表示中のファイル内のページ番号（1 始まり）へ移動。範囲外は端のページ。 */
  async function jumpTo(n: number) {
    if (!Number.isFinite(n) || sheets.length === 0) return;
    const { start, end } = range;
    const index = Math.min(end - 1, Math.max(start, start + Math.round(n) - 1));
    if (index !== sheetAt) await showSheetAt(index);
  }

  /** PDF の読込・描画の失敗の通知。 */
  function pdfError(e: unknown): UiError {
    const name = (e as { name?: string } | null)?.name;
    if (name === 'PasswordException') return { code: 'error', message: t('file:pdf_is_password_protected'), fix: null };
    // 本体側の失敗（読込不可・容量超過）は本体側の理由、以外（文書の解析・描画）は読込不可
    return e instanceof Error ? { code: 'error', message: t('file:could_not_read_the_pdf'), fix: null } : parseError(e);
  }

  /** 開いた PDF 文書・表示中の一覧の破棄。 */
  function closeDocs() {
    for (const doc of docs.values()) doc.close().catch(() => {});
    docs = new Map();
    results = new Map();
    partials = new Map();
    turns = new Map();
    loaded.clear();
    prefetches++;
    pasted = null;
    heldPaths.clear();
    batch.reset(0);
  }

  /**
   * 画像・PDF の一覧を作成（PDF はページへ展開）。開いた文書は呼出し側で採用・破棄。
   * 読込不可の PDF は除外し、最初の理由を返却。
   */
  async function buildSheets(
    paths: string[]
  ): Promise<{ sheets: Sheet[]; docs: Map<string, PdfDocument>; failure: UiError | null }> {
    const out: Sheet[] = [];
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
    const opened = new Map<string, PdfDocument>();
    let failure: UiError | null = null;
    for (const path of paths) {
      if (fileKind(path) === 'image') {
        out.push({ path, page: null, pages: 1 });
        continue;
      }
      try {
        const doc = await openPdf(new Uint8Array(await readPdfFile(path)));
        opened.get(path)?.close().catch(() => {});
        opened.set(path, doc);
        for (let page = 1; page <= doc.pages; page++) out.push({ path, page, pages: doc.pages });
      } catch (e) {
        failure ??= pdfError(e);
      }
    }
    return { sheets: out, docs: opened, failure };
  }

  /** 一覧の世代：一覧の消去・画面の破棄より前の作成結果を破棄（後発の取込とは並存）。 */
  let opens = 0;

  /**
   * ファイルを開始：種別で処理を振分け（画像・PDF：一覧へ追加し順次翻訳、動画・音声：字幕生成の待機列へ追加）。
   * 一覧の既存のファイルは再追加せずに表示。失敗時は表示中の画面を維持し、理由を通知。
   */
  async function open(paths: string[]) {
    if (paths.length === 0) return;
    error = null;
    const sheetPaths = paths.filter((p) => fileKind(p) !== 'media');
    const mediaPaths = paths.filter((p) => fileKind(p) === 'media');
    if (mediaPaths.length > 0) {
      try {
        const next = await startFileSubtitle(mediaPaths);
        const started = !isJob(status) || (status.phase !== 'running' && next.file !== status.file);
        status = next;
        if (started) await showMedia(null);
        else if (sheetPaths.length === 0) view = 'media';
      } catch (e) {
        error = parseError(e);
      }
    }
    if (sheetPaths.length > 0) {
      const seq = opens;
      // 一覧の作成中の後発の表示（ペースト・項目の選択）：追加分は一覧へ追加のみ、表示は維持（未表示の場合を除く）
      const shown = ++shows;
      const failure = error;
      const known = new Set(sheets.map((x) => x.path));
      const fresh = [...new Set(sheetPaths)].filter((p) => !known.has(p));
      const built = await buildSheets(fresh);
      if (seq !== opens) {
        for (const doc of built.docs.values()) doc.close().catch(() => {});
        return;
      }
      // 並行の取込で追加済みのファイルは除外
      const added = new Set(sheets.map((x) => x.path));
      for (const [path, doc] of built.docs) {
        if (added.has(path)) doc.close().catch(() => {});
        else docs.set(path, doc);
      }
      const first = sheets.length;
      const skipped = built.failure;
      sheets = [...sheets, ...built.sheets.filter((x) => !added.has(x.path))];
      batch.extend(sheets.length);
      error = null;
      // 追加分の先頭（全件が既存の場合は最初のファイル）を表示。読込不可の項目は後続のファイルへ移行
      const at = sheets.length > first ? first : sheets.findIndex((x) => x.path === sheetPaths[0]);
      if (at >= 0 && (shown === shows || view === 'idle')) await stepSheet(1, at - 1, { start: at, end: sheets.length });
      // 字幕生成側・PDF の読込の失敗を表示後も通知
      error ??= skipped ?? failure;
    }
  }

  /**
   * 履歴の行をファイル翻訳で開く：保存済みの結果を一覧へ追加し表示（再翻訳なし）。
   * 対象外の行・ファイルの移動・変更は理由を通知。
   */
  async function openFromHistory(id: number) {
    error = null;
    let found: HistoryFile;
    try {
      found = await openHistoryFile(id);
    } catch (e) {
      error = parseError(e);
      return;
    }
    if (found.kind === 'media') {
      status = found.status;
      await showMedia(found.file);
      return;
    }
    for (const p of found.pages) {
      // 画像：ページ 0（一覧上は番号なし）、PDF：1 始まりのページ番号
      const key = sheetKey(found.path, p.page > 0 ? p.page : null);
      turns.set(key, p.turn);
      // 途中の失敗を含む結果は保持せず、表示時に再翻訳（翻訳時と同一の扱い）
      const target = p.result.target_language;
      if (target && isComplete(p.result)) results.set(resultKey(target, p.turn, key), p.result);
    }
    historyTarget = found.pages.find((p) => p.result.target_language)?.result.target_language ?? null;
    await open([found.path]);
  }

  /** 表示中の音声・動画の再生用 URL を取得。失敗時は再生画面を省略（字幕の生成・保存は継続）。 */
  async function loadMedia() {
    const file = mediaFile;
    try {
      const url = await fileSubtitleMediaUrl(file);
      if (file === mediaFile) media = url;
    } catch {
      if (file === mediaFile) media = null;
    }
  }

  /**
   * 音声・動画の表示（`file`：ファイルの通番、null は処理対象へ追従）。字幕・再生対象を入替。
   */
  async function showMedia(file: number | null) {
    // 表示要求中の画像・PDF の項目を破棄（後発の選択を優先）
    shows++;
    pendingAt = null;
    mediaFile = file != null && status.phase === 'running' && file === status.file ? null : file;
    error = null;
    view = 'media';
    reloads++;
    cues = [];
    media = null;
    await Promise.all([reloadCues(), loadMedia()]);
  }

  /** 再取得の世代：古い応答（後発の再取得・新規ジョブの開始より前）の適用を抑止。 */
  let reloads = 0;

  /** 表示中の音声・動画の字幕の全件を取得（表示の切替時・取りこぼしの検知時）。 */
  async function reloadCues() {
    const seq = ++reloads;
    const file = mediaFile;
    try {
      const got = await fileSubtitleCues(file);
      if (seq !== reloads) return;
      cues = got;
      // 処理対象の応答が最新の件数より過少（通知との順序の逆転）：再度取得
      if (file == null && got.length < status.cues) reloadCues();
    } catch {
      /* 次の変化で再試行 */
    }
  }

  async function pick() {
    try {
      await open(await pickInputFiles());
    } catch (e) {
      error = parseError(e);
    }
  }

  /** 一覧の項目の表示（画像・PDF：最後に表示のページ、音声・動画：字幕・再生画面）。 */
  async function select(entry: FileEntry) {
    if (entry.kind === 'media') {
      await showMedia(entry.file);
      return;
    }
    const { first, pages, path } = entry.file;
    const kept = lastPage.get(path);
    const at = kept != null && sheets[kept]?.path === path ? kept : first;
    // 読込不可のページは当該ファイル内の後続のページへ移行
    await stepSheet(1, at - 1, { start: first, end: first + pages });
  }

  /** 一覧の消去：画像・PDF の全件と終了済みの音声・動画（処理中・待機中は維持）。 */
  async function clearList() {
    opens++;
    const seq = ++shows;
    closeDocs();
    sheets = [];
    sheetAt = 0;
    lastPage.clear();
    error = null;
    try {
      status = (await clearFileSubtitle()) ?? IDLE;
    } catch (e) {
      error = parseError(e);
    }
    // 消去の処理中の後発の表示要求（ペースト・取込・選択）を優先
    if (seq !== shows) return;
    image = null;
    if (isJob(status)) await showMedia(null);
    else showNothing();
  }

  async function onPaste(e: ClipboardEvent) {
    if (e.target instanceof Element && e.target.closest('input, textarea, select, [contenteditable]')) return;
    const file = firstImageFile(e.clipboardData?.files);
    if (!file) return;
    e.preventDefault();
    error = null;
    // 一覧は維持（ファイル名のドロップダウンで復帰）
    shows++;
    turns.delete(PASTED);
    const bytes = new Uint8Array(await file.arrayBuffer());
    const name = file.name || t('image:pasted_image');
    if (showImage(bytes, name)) pasted = { bytes, name };
  }

  onMount(async () => {
    fileSplit.start();
    window.addEventListener('paste', onPaste);
    unlisteners.push(() => window.removeEventListener('paste', onPaste));
    try {
      status = (await fileSubtitleStatus()) ?? IDLE;
      if (isJob(status)) await Promise.all([reloadCues(), loadMedia()]);
      if (view === 'idle') view = initialView(status);
      unlisteners.push(
        await onFileSubtitle((update) => {
          const started = !isJob(status) && isJob(update.status);
          // 順番待ちの次のファイルへ移行：処理対象の表示中は字幕・再生対象を入替
          const newFile = isJob(status) && update.status.file !== status.file;
          status = update.status;
          if (mediaFile != null) {
            // 表示中の待機中・終了済みのファイルの開始（再開を含む）：処理対象として追従
            if (status.phase === 'running' && status.file === mediaFile) void showMedia(mediaFile);
            // 終了済みのファイルの表示中：一覧から消去済みの場合は処理対象へ復帰
            else if (!statusOf(status, mediaFile)) void showMedia(null);
            return;
          }
          if (newFile) {
            reloads++;
            cues = [];
            media = null;
            loadMedia();
          }
          // ファイル未選択の表示中にジョブを検知：進行状況へ移行
          if (view === 'idle') view = initialView(status);
          if (started && !media) loadMedia();
          const next = applyUpdate(cues, update);
          if (next.cues !== cues) cues = next.cues;
          if (next.reload) reloadCues();
        })
      );
    } catch {
      /* pure frontend dev */
    }
    ready = true;
    // 履歴の「ファイル翻訳で開く」：対象の行を表示し、再読込時の重複を回避
    const history = Number(appPage.url.searchParams.get('history'));
    if (history > 0) {
      replaceState('/file/', {});
      await openFromHistory(history);
    }
  });

  // ドロップされたファイル（他画面でのドロップを含む）を処理
  $effect(() => {
    if (!ready || !fileDrop.pending) return;
    const paths = takeDropped();
    if (paths) untrack(() => open(paths));
  });

  onDestroy(() => {
    unlisteners.forEach((u) => u());
    // 読込中・描画中の要求を破棄（読込済みの文書は破棄側の分岐で解放）
    opens++;
    shows++;
    closeDocs();
  });
</script>

{#if view === 'image' && image}
  <ImageTranslate
    {image}
    kind={!pasted && sheets[sheetAt]?.page != null ? 'pdf' : 'image'}
    notice={error}
    {dragging}
    onpick={pick}
    onrotate={rotate}
    onstep={!pasted && range.end - range.start > 1 ? (dir) => stepSheet(dir) : undefined}
    ratio={sheetFile && sheetFile.pages > 1 ? sheetFile.translated / sheetFile.pages : undefined}
    status={sheetFile && sheets.length > 1 ? batchStatus : undefined}
    pager={!pasted && range.end - range.start > 1 ? sheetPager : undefined}
    files={choice}
    {actions}
  >
  </ImageTranslate>
{:else if view === 'media' && shownJob}
  <FileSubtitle
    status={shownJob}
    {cues}
    {media}
    notice={error}
    {dragging}
    files={choice}
    onpick={pick}
    onstop={() => stopMedia(shownJob.file)}
    onresume={() => resumeMedia(shownJob.file)}
  />
{:else}
  <main class="px-body mx-auto flex max-w-6xl flex-col gap-4 px-4 py-6 sm:px-6">
    <header class="flex flex-wrap items-end justify-between gap-3">
      <div class="min-w-0">
        <div class="page-title"><PixelTitle text={t('common:file_translation')} tag="h1" height={40} fit /></div>
      </div>
      <div class="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-2">
        <button
          class="inline-flex items-center gap-1.5 rounded-ml-sm border border-accent bg-accent px-3 py-1.5 text-sm font-medium text-white shadow-ml transition hover:opacity-90"
          onclick={pick}
        >
          <FolderOpen class="h-4 w-4" />{t('file:open_file')}
        </button>
      </div>
    </header>

    {#if error}
      <p class="rounded-ml border border-red-500/50 bg-red-500/10 p-3 text-sm break-words text-red-500" role="alert">
        {error.message}
        {#if error.fix}
          <button class="ml-1 text-accent underline-offset-2 hover:underline" onclick={() => goto(error!.fix!.route)}>
            {error.fix.label}
          </button>
        {/if}
      </p>
    {/if}

    <button
      class="flex min-h-72 flex-col items-center justify-center gap-4 rounded-ml border-2 border-dashed p-8 text-center transition {dragging
        ? 'border-accent bg-accent-soft'
        : 'border-ink-faint/50 bg-surface-elevated hover:border-accent/60'}"
      onclick={pick}
    >
      <span class="text-base font-medium">{t('file:drop_a_file')}</span>
      <!-- 種別と処理の対応（振分けは自動） -->
      <span class="kinds text-left text-sm">
        <ImageIcon class="h-6 w-6 text-ink-faint" />
        <span>
          <span class="block font-medium">{t('file:kind_image')}</span>
          <span class="block text-ink-muted">{t('file:kind_image_hint')}</span>
        </span>
        <FileText class="h-6 w-6 text-ink-faint" />
        <span>
          <span class="block font-medium">{t('file:kind_pdf')}</span>
          <span class="block text-ink-muted">{t('file:kind_pdf_hint')}</span>
        </span>
        <Clapperboard class="h-6 w-6 text-ink-faint" />
        <span>
          <span class="block font-medium">{t('file:kind_media')}</span>
          <span class="block text-ink-muted">{t('file:kind_media_hint')}</span>
        </span>
      </span>
      <span class="text-sm text-ink-muted">{t('file:click_to_choose')}</span>
    </button>
  </main>
{/if}

{#snippet sheetPager()}
  <!-- PDF の複数ページ：表示中のファイル内の前後のページへ切替、番号の入力で移動（ファイルの切替は対象欄） -->
  <span class="inline-flex items-center gap-1" data-part="image-pager">
    <button
      class="sbtn icon neutral"
      title={t('file:previous_page')}
      aria-label={t('file:previous_page')}
      disabled={sheetAt <= range.start}
      onclick={() => stepSheet(-1)}
    >
      <ChevronLeft class="h-3.5 w-3.5" />
    </button>
    <input
      class="pager-at rounded-ml-sm border border-border bg-surface px-1 py-0.5 text-right text-xs tabular-nums"
      type="number"
      min="1"
      max={range.end - range.start}
      value={sheetAt - range.start + 1}
      aria-label={t('file:go_to_number')}
      onchange={(e) => {
        const el = e.currentTarget as HTMLInputElement;
        jumpTo(el.valueAsNumber).then(() => (el.value = String(sheetAt - range.start + 1)));
      }}
    />
    <span class="text-xs tabular-nums text-ink-muted">/ {range.end - range.start}</span>
    <button
      class="sbtn icon neutral"
      title={t('file:next_page')}
      aria-label={t('file:next_page')}
      disabled={sheetAt >= range.end - 1}
      onclick={() => stepSheet(1)}
    >
      <ChevronRight class="h-3.5 w-3.5" />
    </button>
  </span>
{/snippet}

{#snippet batchStatus()}
  {#if sheetFile}
    {#each entryDetail(sheetState(sheetFile)) as part, i (i)}<StatusDetail detail={part} />{/each}
  {/if}
{/snippet}

{#snippet actions()}
  <!-- 一括翻訳（複数の画像・ページ）：表示中のファイル単位の中止・再開（失敗の再試行を兼用）。全ファイルはファイル一覧から -->
  {#if sheetFile && sheets.length > 1}
    {#if !sheetFile.held && pending(sheetFile)}
      <button class="sbtn icon neutral" title={t('file-subtitle:pause')} aria-label={t('file-subtitle:pause')} onclick={() => stopSheetFile(sheetFile.path)}>
        <Pause class="h-3.5 w-3.5" />
      </button>
    {:else if (sheetFile.held && sheetFile.translated < sheetFile.pages) || sheetFile.failed > 0}
      <button class="sbtn icon neutral" title={t('subtitle:resume')} aria-label={t('subtitle:resume')} onclick={() => resumeSheetFile(sheetFile)}>
        <Play class="h-3.5 w-3.5" />
      </button>
    {/if}
  {/if}
  {#if exportWaiting}
    <span class="text-sm text-ink-muted" role="status"><StatusDetail detail={statusMark('running', t('file:waiting_to_export'))} /></span>
  {/if}
  <!-- 翻訳済み PDF の出力：進行・中止（字幕合成と同形式） -->
  {#if pdfProgress}
    <button class="sbtn" title={t('common:cancel')} onclick={() => (pdfCancel = true)}>
      <Square class="h-3.5 w-3.5" />{t('file:export_pdf_cancel', { n: Math.floor((pdfProgress.done / Math.max(1, pdfProgress.total)) * 100) })}
    </button>
  {/if}
  {#if sheets.length > 0 && !pasted}
    <!-- 出力：一覧の画像・PDF の全件（ペースト画像の表示中は対象外） -->
    <MenuButton
      icon={FileDown}
      title={t('common:export')}
      label={t('common:export')}
      buttonClass="sbtn"
      items={[
        { id: 'translated', label: t('file:text_translated'), enabled: !exporting, run: () => exportText('translated') },
        { id: 'original', label: t('file:text_source'), enabled: !exporting, run: () => exportText('original') },
        { id: 'both', label: t('file:text_both'), enabled: !exporting, run: () => exportText('both') },
        { id: 'pdf', separator: true, label: t('file:translated_pdf'), enabled: !exporting, run: exportPdf }
      ]}
    />
  {/if}
  {#if job}
    {@const jobLabel = t('file:subtitle_job_state', { state: t(PHASE_LABELS[job.phase]) })}
    <!-- 字幕生成のジョブへの復帰（画像の表示中も本体側で継続）：字幕の図標＋状態の図標（説明はホバー表示・読上げ） -->
    <button class="sbtn" data-action="show-subtitle-job" title={jobLabel} aria-label={jobLabel} onclick={() => showMedia(null)}>
      <Captions class="h-3.5 w-3.5" /><StatusDetail detail={markDetail(MEDIA_MARKS[job.phase])} />
    </button>
  {/if}
{/snippet}

<style>
  .kinds {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    align-items: center;
    gap: var(--ml-sp-3) var(--ml-sp-3);
    max-width: 100%;
  }
  /* 番号の入力：4 桁分、増減ボタンなし */
  .pager-at {
    width: calc(4ch + var(--ml-sp-2));
    appearance: textfield;
    -moz-appearance: textfield;
  }
  .pager-at::-webkit-inner-spin-button,
  .pager-at::-webkit-outer-spin-button {
    appearance: none;
    margin: 0;
  }
</style>
