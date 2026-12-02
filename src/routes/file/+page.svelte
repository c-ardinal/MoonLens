<script lang="ts">
  import { t } from '$lib/i18n';
  import PixelTitle from '$lib/components/PixelTitle.svelte';
  import ImageTranslate, { type ImageInput } from '$lib/components/ImageTranslate.svelte';
  import FileSubtitle from '$lib/components/FileSubtitle.svelte';
  import { onDestroy, onMount, untrack } from 'svelte';
  import { goto } from '$app/navigation';
  import { Captions, ChevronLeft, ChevronRight, Clapperboard, FileDown, FileText, FolderOpen, ImageIcon, Play, Square } from 'lucide-svelte';
  import MenuButton from '$lib/components/MenuButton.svelte';
  import {
    cancelFileSubtitle,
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
    type CaptureFlowResult
  } from '$lib/ipc';
  import { IDLE, PHASE_LABELS, applyUpdate, isJob, type FileSubtitleCue, type FileSubtitleStatus } from '$lib/file-subtitle';
  import { MAX_IMAGE_BYTES, baseName, firstImageFile } from '$lib/image-translate';
  import { fileKind, initialView, type FileView } from '$lib/file-open';
  import { errorText, parseError, type UiError } from '$lib/errors';
  import { notify, notifyError } from '$lib/toast.svelte';
  import { SheetBatch } from '$lib/sheet-batch.svelte';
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
  /** 生成済みの字幕の全件（再生画面の同期表示・一覧用）。 */
  let cues = $state<FileSubtitleCue[]>([]);
  /** 再生対象の URL（ジョブの開始時に取得）。 */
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
  const sheet = $derived(sheets[sheetAt] ?? null);
  /** 開いた PDF 文書（ファイルの選択・ドロップで入替）。 */
  let docs = new Map<string, PdfDocument>();
  /** 項目の翻訳結果（キー：訳文言語・回転・項目）。再表示時の再翻訳を回避、一括翻訳の書出しへ使用。 */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  let results = new Map<string, CaptureFlowResult>();
  const resultKey = (target: string, turn: number, key: string) => `${target}|${turn}|${key}`;
  /** 項目単位の回転（時計回り、キー：`sheetKey`）。PDF の未指定のページは文字方向から自動判定。 */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- 再描画の対象外（内部管理用）
  let turns = new Map<string, number>();
  const sheetKey = (path: string, page: number | null) => `${page ?? 0}|${path}`;
  /** ペースト画像（回転時の再表示用）。 */
  let pasted: { bytes: Uint8Array; name: string } | null = null;
  const PASTED = 'pasted';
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

  /**
   * 項目の翻訳（一括翻訳の実処理）：PDF は描画（表示中は描画済み）・前ページの訳文を文脈へ付与、
   * 画像は回転後の画像。未翻訳のブロックが残る結果（途中の失敗）は保持せず、再表示時に再翻訳。
   */
  async function translateSheet(index: number, target: string, run: number, bytes?: Uint8Array) {
    const item = sheets[index];
    if (!item) throw new Error('sheet unavailable');
    const key = sheetKey(item.path, item.page);
    let turn = turns.get(key) ?? 0;
    let result: CaptureFlowResult;
    const doc = item.page == null ? null : docs.get(item.path);
    if (doc && item.page != null) {
      const { rendered } = await loadSheet(item);
      if (!rendered) throw new Error('page unavailable');
      turns.set(key, rendered.turn);
      turn = rendered.turn;
      const before = sheetKey(item.path, item.page - 1);
      const earlier = results.get(resultKey(target, turns.get(before) ?? 0, before))?.blocks ?? [];
      result = await translateDocumentPage(
        rendered.png,
        { lines: rendered.lines, earlier: contextTail(earlier), document: { path: item.path, page: item.page } },
        run,
        target
      );
    } else {
      const image = bytes ?? (await loadSheet(item, turn)).bytes;
      result = await translateImage(image, run, target);
    }
    if (isComplete(result)) results.set(resultKey(target, turn, key), result);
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
    }
  });

  /** 一覧の項目を翻訳の対象として表示（翻訳は一括翻訳の経由、翻訳済みは保持の結果）。 */
  function showSheet(index: number, bytes: Uint8Array) {
    const item = sheets[index];
    const key = sheetKey(item.path, item.page);
    const turn = turns.get(key) ?? 0;
    image = {
      id: ++opened,
      bytes,
      name: sheetName(item),
      translate: (shown, run, target) => batch.request(index, target, run, shown),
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
   * 中止・一覧の入替時は出力を取消（false）。翻訳不可の項目の残存は件数を通知（原文で出力）。
   */
  async function translateAllForExport(): Promise<boolean> {
    if (exportWaiting || pdfProgress) return false;
    const list = sheets;
    exportWaiting = true;
    try {
      if (!(await batch.drain()) || sheets !== list) return false;
    } finally {
      exportWaiting = false;
    }
    if (batch.failed > 0) notify(t('file:untranslated_exported_as_source', { n: batch.failed }));
    return true;
  }

  /** 一括翻訳の書出し（出力前に全項目を翻訳）。 */
  async function exportText(content: DocumentTextContent) {
    if (!(await translateAllForExport())) return;
    const target = batch.target ?? 'ja';
    const text = documentText(
      sheets.map((item) => ({ title: sheetName(item), blocks: resultOf(item, target)?.blocks ?? [] })),
      content
    );
    try {
      const first = sheets[0]?.path ?? null;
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
   * PDF のページは原寸（ポイント）、画像は 96 dpi 換算。一覧の入替時は中断。
   */
  async function exportPdf() {
    if (!(await translateAllForExport())) return;
    const list = sheets;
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
        if (live && sheets === list && !pdfCancel) pdfProgress = { done: pages.length, total: list.length };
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
            await paintTranslation(canvas, resultOf(item, target), fontFamily);
          } catch (e) {
            canvas.width = canvas.height = 0;
            throw e;
          }
        } else {
          const image = await rotateImage(new Uint8Array(await readImageFile(item.path)), turns.get(key) ?? 0);
          canvas = await paintTranslatedPage(image, resultOf(item, target), fontFamily);
        }
        const [width, height] = points ?? pointsOfPixels(canvas.width, canvas.height);
        await pending;
        pending = null;
        if (sheets !== list || pdfCancel) {
          canvas.width = canvas.height = 0;
          return;
        }
        pending = encode(canvas, width, height);
      }
      await pending;
      pending = null;
      if (sheets !== list || pdfCancel) return;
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
      if (rendered) {
        turns.set(key, rendered.turn);
        showSheet(index, bytes);
      } else {
        // 容量超過：表示せず理由を通知
        if (bytes.byteLength > MAX_IMAGE_BYTES) {
          showImage(bytes, sheetName(item));
          return false;
        }
        showSheet(index, bytes);
      }
      sheetAt = index;
      void prefetchAround(index);
      return true;
    } catch (e) {
      if (seq !== shows) return null;
      error = item.page == null ? parseError(e) : pdfError(e);
      return false;
    } finally {
      if (seq === shows) pendingAt = null;
    }
  }

  /**
   * 前後の項目へ移動。読込不可の項目は理由を通知し、次の項目を表示（残りの項目への到達を維持）。
   */
  async function stepSheet(dir: 1 | -1, from = pendingAt ?? sheetAt) {
    let skipped: UiError | null = null;
    for (let i = from + dir; i >= 0 && i < sheets.length; i += dir) {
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

  /** 番号（1 始まり）の項目へ移動。範囲外は端の項目。 */
  async function jumpTo(n: number) {
    if (!Number.isFinite(n) || sheets.length === 0) return;
    const index = Math.min(sheets.length - 1, Math.max(0, Math.round(n) - 1));
    if (index !== sheetAt) await showSheetAt(index);
  }

  /** PDF の読込・描画の失敗の通知。 */
  function pdfError(e: unknown): UiError {
    const name = (e as { name?: string } | null)?.name;
    if (name === 'PasswordException') return { code: 'error', message: t('file:pdf_is_password_protected'), fix: null };
    // 本体側の失敗（読込不可・容量超過）は本体側の理由、以外（文書の解析・描画）は読込不可
    return e instanceof Error ? { code: 'error', message: t('file:could_not_read_the_pdf'), fix: null } : parseError(e);
  }

  /** 開いた PDF 文書の破棄。 */
  function closeDocs() {
    for (const doc of docs.values()) doc.close().catch(() => {});
    docs = new Map();
    results = new Map();
    turns = new Map();
    loaded.clear();
    prefetches++;
    pasted = null;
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

  /** 一覧の作成の世代：後発のファイルの選択・ペーストより前の作成結果を破棄。 */
  let opens = 0;

  /**
   * ファイルを開始：種別で処理を振分け（画像・PDF：一覧で順次表示、動画・音声：字幕生成を順次実行）。
   * 失敗時は表示中の画面を維持し、理由を通知。
   */
  async function open(paths: string[]) {
    if (paths.length === 0) return;
    error = null;
    const sheetPaths = paths.filter((p) => fileKind(p) !== 'media');
    const mediaPaths = paths.filter((p) => fileKind(p) === 'media');
    if (mediaPaths.length > 0) {
      try {
        const next = await startFileSubtitle(mediaPaths);
        const newFile = next.file !== status.file;
        status = next;
        if (newFile) {
          reloads++;
          cues = [];
          await loadMedia();
        }
        if (sheetPaths.length === 0) view = 'media';
      } catch (e) {
        error = parseError(e);
      }
    }
    if (sheetPaths.length > 0) {
      const seq = ++opens;
      shows++;
      const failure = error;
      const built = await buildSheets(sheetPaths);
      if (seq !== opens) {
        for (const doc of built.docs.values()) doc.close().catch(() => {});
        return;
      }
      closeDocs();
      docs = built.docs;
      const skipped = built.failure;
      sheets = built.sheets;
      batch.reset(sheets.length);
      error = null;
      await stepSheet(1, -1);
      // 字幕生成側・PDF の読込の失敗を表示後も通知
      error ??= skipped ?? failure;
    }
  }

  /** 再生対象の URL を取得。失敗時は再生画面を省略（字幕の生成・保存は継続）。 */
  async function loadMedia() {
    try {
      media = await fileSubtitleMediaUrl();
    } catch {
      media = null;
    }
  }

  /** 再取得の世代：古い応答（後発の再取得・新規ジョブの開始より前）の適用を抑止。 */
  let reloads = 0;

  /** 取りこぼしの検知時：字幕の全件を再取得。 */
  async function reloadCues() {
    const seq = ++reloads;
    try {
      const got = await fileSubtitleCues();
      if (seq !== reloads) return;
      cues = got;
      // 応答が最新の件数より過少（通知との順序の逆転）：再度取得
      if (got.length < status.cues) reloadCues();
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

  async function stop() {
    try {
      status = await cancelFileSubtitle();
    } catch (e) {
      error = parseError(e);
    }
  }

  async function onPaste(e: ClipboardEvent) {
    if (e.target instanceof Element && e.target.closest('input, textarea, select, [contenteditable]')) return;
    const file = firstImageFile(e.clipboardData?.files);
    if (!file) return;
    e.preventDefault();
    error = null;
    opens++;
    shows++;
    sheets = [];
    closeDocs();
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
          // 順番待ちの次のファイルへ移行：字幕・再生対象を入替
          const newFile = isJob(status) && update.status.file !== status.file;
          status = update.status;
          if (newFile) {
            reloads++;
            cues = [];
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
    kind={sheet?.page != null ? 'pdf' : 'image'}
    notice={error}
    {dragging}
    onpick={pick}
    onrotate={rotate}
    onstep={sheets.length > 1 ? (dir) => stepSheet(dir) : undefined}
    ratio={sheets.length > 1 ? batch.finished / Math.max(1, batch.total) : undefined}
    status={sheets.length > 1 ? batchStatus : undefined}
    pager={sheets.length > 1 ? sheetPager : undefined}
    {actions}
  >
  </ImageTranslate>
{:else if view === 'media' && job}
  <FileSubtitle status={job} {cues} {media} notice={error} {dragging} onpick={pick} onstop={stop} />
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
  <!-- 複数の画像・ページ：前後の項目へ切替、番号の入力で移動 -->
  {@const pdf = sheet?.page != null}
  <span class="inline-flex items-center gap-1" data-part="image-pager">
    <button
      class="sbtn icon neutral"
      title={pdf ? t('file:previous_page') : t('file:previous_image')}
      aria-label={pdf ? t('file:previous_page') : t('file:previous_image')}
      disabled={sheetAt === 0}
      onclick={() => stepSheet(-1)}
    >
      <ChevronLeft class="h-3.5 w-3.5" />
    </button>
    <input
      class="pager-at rounded-ml-sm border border-border bg-surface px-1 py-0.5 text-right text-xs tabular-nums"
      type="number"
      min="1"
      max={sheets.length}
      value={sheetAt + 1}
      aria-label={t('file:go_to_number')}
      onchange={(e) => {
        const el = e.currentTarget as HTMLInputElement;
        jumpTo(el.valueAsNumber).then(() => (el.value = String(sheetAt + 1)));
      }}
    />
    <span class="text-xs tabular-nums text-ink-muted">/ {sheets.length}</span>
    <button
      class="sbtn icon neutral"
      title={pdf ? t('file:next_page') : t('file:next_image')}
      aria-label={pdf ? t('file:next_page') : t('file:next_image')}
      disabled={sheetAt >= sheets.length - 1}
      onclick={() => stepSheet(1)}
    >
      <ChevronRight class="h-3.5 w-3.5" />
    </button>
  </span>
{/snippet}

{#snippet batchStatus()}
  {t('file:batch_progress', { done: batch.finished, total: batch.total })}{#if batch.failed > 0}<span class="text-red-500">・{t('file:batch_failed', { n: batch.failed })}</span>{/if}
{/snippet}

{#snippet actions()}
  <!-- 一括翻訳（複数の画像・ページ）：中止・再開 -->
  {#if sheets.length > 1 && batch.running && !batch.stopped}
    <button class="sbtn" onclick={() => batch.stop()}><Square class="h-3.5 w-3.5" />{t('common:cancel')}</button>
  {:else if sheets.length > 1 && !batch.running && batch.finished < batch.total}
    <button class="sbtn" onclick={() => batch.resume()}><Play class="h-3.5 w-3.5" />{t('subtitle:resume')}</button>
  {/if}
  {#if exportWaiting}
    <span class="text-sm text-ink-muted" role="status">{t('file:waiting_to_export')}</span>
  {/if}
  <!-- 翻訳済み PDF の出力：進行・中止（字幕合成と同形式） -->
  {#if pdfProgress}
    <button class="sbtn" onclick={() => (pdfCancel = true)}>
      <Square class="h-3.5 w-3.5" />{t('file:export_pdf_cancel', { n: Math.floor((pdfProgress.done / Math.max(1, pdfProgress.total)) * 100) })}
    </button>
  {/if}
  {#if sheets.length > 0}
    <!-- 出力：ファイルの画像・PDF（ペースト画像は対象外） -->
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
    <!-- 字幕生成のジョブへの復帰（画像の表示中も本体側で継続） -->
    <button class="sbtn" data-action="show-subtitle-job" onclick={() => ((error = null), (view = 'media'))}>
      <Captions class="h-3.5 w-3.5" />{t('file:subtitle_job_state', { state: t(PHASE_LABELS[job.phase]) })}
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
