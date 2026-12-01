/**
 * ファイル翻訳の PDF：文書の読込・ページの描画・テキスト層の取得（画面側、pdfjs-dist）。
 *
 * 読込器は初回の使用時に読込（画像・動画の翻訳での読込を回避）。付属データは本体へ同梱
 * （`static/pdfjs/`、`vite.config.ts`）。文書内のスクリプト・フォーム・XFA は不使用。
 */
import type { PDFDocumentProxy } from 'pdfjs-dist';
import { normalTurn } from './image-rotate';
import { buildLines, renderScale, uprightTurn, usableLines, type PageLine, type TextPiece } from './pdf-lines';

type PdfJs = typeof import('pdfjs-dist');
type PdfPage = Awaited<ReturnType<PDFDocumentProxy['getPage']>>;
type TextContent = Awaited<ReturnType<PdfPage['getTextContent']>>;
type PageViewport = ReturnType<PdfPage['getViewport']>;
let loading: Promise<PdfJs> | null = null;

async function pdfjs(): Promise<PdfJs> {
  loading ??= (async () => {
    const [lib, worker] = await Promise.all([
      import('pdfjs-dist'),
      import('pdfjs-dist/build/pdf.worker.min.mjs?url')
    ]);
    lib.GlobalWorkerOptions.workerSrc = worker.default;
    return lib;
  })();
  return loading;
}

/** 開いた PDF 文書。 */
export interface PdfDocument {
  pages: number;
  /**
   * ページ（1 始まり）の描画画像とテキスト層の行。`turn`：時計回りの回転（90 度単位）、
   * 省略時はテキスト層の文字方向から自動判定（回転した図面等を横書きへ）。
   */
  page(n: number, turn?: number): Promise<RenderedPage>;
  /**
   * ページ（1 始まり）の描画結果（canvas）のみ（PNG 変換・テキスト層の行の作成を省略、PDF 出力用）。
   * canvas の解放は呼出し側。`turn` は `page` と同一。
   */
  draw(n: number, turn?: number): Promise<DrawnPage>;
  close(): Promise<void>;
}

export interface RenderedPage {
  /** 描画画像（PNG）。 */
  png: Uint8Array;
  /** テキスト層の行（描画画像の画素座標）。空：OCR で読取り。 */
  lines: PageLine[];
  /** 適用した回転（時計回り、ページ自体の回転指定に加算）。 */
  turn: number;
  /** 回転後のページの寸法（ポイント）。 */
  points: [number, number];
}

export interface DrawnPage {
  canvas: HTMLCanvasElement;
  /** 適用した回転（時計回り、ページ自体の回転指定に加算）。 */
  turn: number;
  /** 回転後のページの寸法（ポイント）。 */
  points: [number, number];
}

/** PDF の内容（ファイルの全体）から文書を開始。暗号化・破損は例外。 */
export async function openPdf(data: Uint8Array): Promise<PdfDocument> {
  const lib = await pdfjs();
  const base = new URL('/pdfjs/', location.href).href;
  const task = lib.getDocument({
    data,
    cMapUrl: `${base}cmaps/`,
    cMapPacked: true,
    standardFontDataUrl: `${base}standard_fonts/`,
    wasmUrl: `${base}wasm/`,
    iccUrl: `${base}iccs/`,
    enableXfa: false
  });
  let doc: PDFDocumentProxy;
  try {
    doc = await task.promise;
  } catch (e) {
    // 暗号化・破損等の失敗時も読込器の資源を解放
    await task.destroy().catch(() => {});
    throw e;
  }
  return {
    pages: doc.numPages,
    page: (n, turn) => renderPage(lib, doc, n, turn),
    draw: (n, turn) => drawPage(lib, doc, n, turn),
    close: () => doc.loadingTask.destroy()
  };
}

/** テキスト層の文字列片（`viewport` の画素座標）。 */
function textPieces(lib: PdfJs, content: TextContent, viewport: PageViewport): TextPiece[] {
  const pieces: TextPiece[] = [];
  for (const item of content.items) {
    if (!('str' in item)) continue;
    const tx = lib.Util.transform(viewport.transform, item.transform);
    pieces.push({
      text: item.str,
      x: tx[4],
      y: tx[5],
      width: item.width * viewport.scale,
      size: Math.hypot(tx[2], tx[3]),
      angle: Math.atan2(tx[1], tx[0]),
      vertical: content.styles[item.fontName]?.vertical,
      eol: item.hasEOL
    });
  }
  return pieces;
}

/** ページの描画（`turn` の省略時のみテキスト層を取得し向きを判定）。 */
async function paint(
  lib: PdfJs,
  page: PdfPage,
  turn: number | undefined,
  content: TextContent | null
): Promise<DrawnPage & { viewport: PageViewport }> {
  let applied: number;
  if (turn != null) applied = normalTurn(turn);
  else {
    content ??= await page.getTextContent();
    applied = normalTurn(uprightTurn(textPieces(lib, content, page.getViewport({ scale: 1 }))));
  }
  const rotation = (page.rotate + applied) % 360;
  const base = page.getViewport({ scale: 1, rotation });
  const viewport = page.getViewport({ scale: renderScale(base.width, base.height), rotation });
  const canvas = document.createElement('canvas');
  canvas.width = Math.ceil(viewport.width);
  canvas.height = Math.ceil(viewport.height);
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('canvas unavailable');
  // 透過部分は白（紙面の既定）
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  try {
    await page.render({ canvas, canvasContext: ctx, viewport, annotationMode: lib.AnnotationMode.ENABLE }).promise;
  } catch (e) {
    canvas.width = canvas.height = 0;
    throw e;
  }
  return { canvas, viewport, turn: applied, points: [base.width, base.height] };
}

async function drawPage(lib: PdfJs, doc: PDFDocumentProxy, n: number, turn?: number): Promise<DrawnPage> {
  const page = await doc.getPage(n);
  try {
    const { canvas, turn: applied, points } = await paint(lib, page, turn, null);
    return { canvas, turn: applied, points };
  } finally {
    page.cleanup();
  }
}

async function renderPage(lib: PdfJs, doc: PDFDocumentProxy, n: number, turn?: number): Promise<RenderedPage> {
  const page = await doc.getPage(n);
  try {
    const content = await page.getTextContent();
    const { canvas, viewport, turn: applied, points } = await paint(lib, page, turn, content);
    const blob = await new Promise<Blob | null>((ok) => canvas.toBlob(ok, 'image/png'));
    canvas.width = canvas.height = 0;
    if (!blob) throw new Error('page image unavailable');
    const png = new Uint8Array(await blob.arrayBuffer());
    return { png, lines: usableLines(buildLines(textPieces(lib, content, viewport))), turn: applied, points };
  } finally {
    page.cleanup();
  }
}
