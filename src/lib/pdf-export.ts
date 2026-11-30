/**
 * 翻訳済み PDF の作成：ページ画像（JPEG）を 1 ページ 1 枚で配置（pdf-lib）。
 */
import { PDFDocument } from 'pdf-lib';

export interface PdfPageImage {
  /** ページ画像（JPEG）。 */
  jpeg: Uint8Array;
  /** ページの寸法（ポイント）。 */
  width: number;
  height: number;
}

/** 画像の画素の寸法からページの寸法（ポイント、96 dpi 換算）。 */
export const pointsOfPixels = (width: number, height: number): [number, number] => [width * 0.75, height * 0.75];

/** ページ画像の一覧から PDF を作成。 */
export async function buildPdf(pages: readonly PdfPageImage[], title?: string): Promise<Uint8Array> {
  const pdf = await PDFDocument.create();
  if (title) pdf.setTitle(title);
  pdf.setProducer('MoonLens');
  for (const p of pages) {
    const image = await pdf.embedJpg(p.jpeg);
    const page = pdf.addPage([p.width, p.height]);
    page.drawImage(image, { x: 0, y: 0, width: p.width, height: p.height });
  }
  return pdf.save();
}

/** 翻訳済み PDF の既定のファイル名：先頭のファイル名の拡張子を除いた名称＋訳文言語。 */
export function translatedPdfName(firstPath: string, target: string): string {
  const base = firstPath.split(/[\\/]/).pop() || 'document';
  const stem = base.replace(/\.[^.]+$/, '') || base;
  return `${stem}.${target}.pdf`;
}
