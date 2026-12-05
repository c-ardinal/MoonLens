/**
 * ファイル翻訳の画像：時計回りの回転（90 度単位）。回転後の画像（PNG）を OCR・表示へ使用。
 */

/** 回転の正規化（0・90・180・270）。 */
export function normalTurn(turn: number): number {
  return (((Math.round(turn / 90) * 90) % 360) + 360) % 360;
}

/** 回転後の寸法と描画の変換（回転の中心：画像の中心）。 */
export function turnedSize(w: number, h: number, turn: number): { w: number; h: number } {
  return normalTurn(turn) % 180 === 0 ? { w, h } : { w: h, h: w };
}

/** 画像（PNG・JPEG・WebP）を回転し PNG で返却。回転 0 は入力をそのまま返却。 */
export async function rotateImage(bytes: Uint8Array, turn: number): Promise<Uint8Array> {
  const t = normalTurn(turn);
  if (t === 0) return bytes;
  const bitmap = await createImageBitmap(new Blob([bytes as BlobPart]));
  try {
    const size = turnedSize(bitmap.width, bitmap.height, t);
    const canvas = document.createElement('canvas');
    canvas.width = size.w;
    canvas.height = size.h;
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('canvas unavailable');
    ctx.translate(size.w / 2, size.h / 2);
    ctx.rotate((t * Math.PI) / 180);
    ctx.drawImage(bitmap, -bitmap.width / 2, -bitmap.height / 2);
    const blob = await new Promise<Blob | null>((ok) => canvas.toBlob(ok, 'image/png'));
    canvas.width = canvas.height = 0;
    if (!blob) throw new Error('image unavailable');
    return new Uint8Array(await blob.arrayBuffer());
  } finally {
    bitmap.close();
  }
}
