/**
 * 翻訳済みのページ画像：原画像へ訳文を重ね描き（画面の重ね表示と同一の配置）。
 * 配置の計算（`pageLayout`）は純粋関数、描画（`paintTranslatedPage`）は canvas。
 */
import type { CaptureFlowResult, LensBlock } from '$lib/ipc';
import { flowColumns, flowLayout, wordCap, writesVertically, type FlowResult, type Row } from '$lib/flow-layout';
import {
  blockCssRect,
  blockPaint,
  groupFontCaps,
  growRoom,
  fontOf,
  maskBands,
  sizeGroupKey,
  textLook,
  type BlockPaint,
  type CssRect,
  type FittedSize,
  type MaskBand,
  type TextLook,
  padOf
} from '$lib/lens-overlay';

/** 1 ブロックの描画内容（描画先の画素、箱の左上が原点）。 */
export interface BlockLayout {
  rect: CssRect;
  paint: BlockPaint;
  /** 箱の切抜き（画像の横の行）。空：箱全体。 */
  bands: MaskBand[];
  layout: FlowResult;
  /** 原文準拠の書式（ウェイト・字幅・斜体）。 */
  look: TextLook;
  /** 行内の揃え（縦書きの原文を横書きの訳文で描画する場合は中央）。 */
  align: 'left' | 'center' | 'right';
  /** 箱の余白（描画先の画素）。 */
  pad: number;
}

/** 字幅の計測（フォントサイズ 1 px の幅、字幅の倍率は適用前）。 */
export type MeasureFor = (look: TextLook) => (text: string) => number;

function rowsOf(b: LensBlock, scale: number): Row[] {
  const [bx, by] = b.bbox;
  // 箱の余白（描画先の画素、画面の重ね表示と同一）。
  const PAD = padOf(b);
  return (b.lines ?? []).map(([x, y, w, h], i) => {
    const limit = b.row_limits?.[i];
    return {
      left: (x - bx) / scale + PAD,
      top: (y - by) / scale + PAD,
      width: w / scale,
      height: h / scale,
      ...(limit == null ? {} : { limit: (limit - bx) / scale + PAD })
    };
  });
}

/**
 * ページの全ブロックの配置。`scale`：結果の座標（取込み画像の画素）÷描画先の画素。
 * 同一の字形の見出し群（`size_group`）は画面と同一の共通サイズ。
 */
export function pageLayout(result: CaptureFlowResult, scale: number, measureFor: MeasureFor): BlockLayout[] {
  const blocks = result.blocks ?? [];
  const [imageW, imageH] = result.image_size ?? [0, 0];
  const crop = { x: 0, y: 0, w: imageW, h: imageH };
  const drawn = blocks
    .map((b, i) => ({ b, i }))
    .filter(({ b }) => b.bbox[2] > 0 && !b.same_language && b.translation != null && b.translation.trim() !== '');

  const plan = drawn.map(({ b, i }) => {
    const text = b.translation ?? '';
    const look = textLook(b, scale);
    const plain = measureFor(look);
    const measure = (t: string) => plain(t) * look.stretch;
    const columns = !!b.vertical && writesVertically(text);
    const across = !!b.vertical && !columns;
    const PAD = padOf(b);
    const width = b.bbox[2] / scale + PAD * 2;
    const height = b.bbox[3] / scale + PAD * 2;
    const maxFont = look.maxFont;
    const options = {
      width,
      height,
      rows: across ? [] : rowsOf(b, scale),
      align: across ? 'center' : (b.align ?? 'left'),
      maxFont: across ? Math.min(maxFont, wordCap(text, width - PAD * 2, measure)) : maxFont,
      fillMax: look.fillMax,
      grow: b.vertical ? 0 : growRoom(blocks, i, imageW) / scale,
      measure
    } as const;
    const flow = columns ? flowColumns : flowLayout;
    const fit = flow(text, options);
    return { b, i, text, look, flow, options, fit, across };
  });

  const fits = new Map<string, FittedSize>(
    plan.map((p) => [String(p.i), { group: sizeGroupKey(p.b), fit: p.fit.fontSize }])
  );
  const caps = groupFontCaps(fits);

  return plan.map((p) => {
    const cap = caps.get(String(p.i));
    const layout = cap != null && cap < p.fit.fontSize ? p.flow(p.text, { ...p.options, maxFont: cap, fillMax: cap }) : p.fit;
    return {
      rect: blockCssRect(p.b, crop, scale),
      paint: blockPaint(p.b, scale),
      bands: maskBands(p.b, scale),
      layout,
      look: p.look,
      align: p.b.vertical && !layout.vertical ? 'center' : (p.b.align ?? 'left'),
      pad: padOf(p.b)
    };
  });
}

const loadImage = (src: string) =>
  new Promise<HTMLImageElement>((ok, fail) => {
    const img = new Image();
    img.onload = () => ok(img);
    img.onerror = () => fail(new Error('image unavailable'));
    img.src = src;
  });

/** 箱の切抜きの経路（画像の横の行は行の右端まで）。 */
function clipPath(ctx: CanvasRenderingContext2D, l: BlockLayout) {
  ctx.beginPath();
  if (l.bands.length === 0) {
    ctx.rect(0, 0, l.rect.width, l.rect.height);
    return;
  }
  for (const band of l.bands) ctx.rect(0, band.top, band.right, band.bottom - band.top);
}

function drawText(ctx: CanvasRenderingContext2D, text: string, x: number, y: number, outline: string | null, size: number) {
  if (outline) {
    ctx.save();
    ctx.strokeStyle = outline;
    ctx.lineWidth = size * 0.12;
    ctx.lineJoin = 'round';
    ctx.strokeText(text, x, y);
    ctx.restore();
  }
  ctx.fillText(text, x, y);
}

/** 1 ブロックの描画：原文の消去（背景色の塗り・消去画像）と訳文。 */
async function paintBlock(ctx: CanvasRenderingContext2D, l: BlockLayout, fontFamily: string) {
  const { rect, paint, layout } = l;
  ctx.save();
  ctx.translate(rect.left, rect.top);
  // 箱の切抜き（画像の横の行）、縦方向は箱の範囲のみ（横方向は右側への伸長を許容）
  if (l.bands.length > 0) {
    clipPath(ctx, l);
    ctx.clip();
  } else {
    ctx.beginPath();
    ctx.rect(-rect.left, 0, ctx.canvas.width + rect.left, rect.height);
    ctx.clip();
  }
  if (paint.erase) {
    const img = await loadImage(paint.erase.src);
    const r = paint.erase.rect;
    ctx.drawImage(img, r.left, r.top, r.width, r.height);
  } else {
    ctx.fillStyle = paint.background;
    ctx.fillRect(0, 0, rect.width, rect.height);
  }
  const size = layout.fontSize;
  ctx.font = fontOf(l.look, size, fontFamily);
  ctx.textBaseline = 'middle';
  for (const line of layout.lines) {
    if (layout.vertical) {
      // 縦書き：列の中央へ 1 字ずつ（上→下）
      ctx.textAlign = 'center';
      ctx.fillStyle = paint.color;
      let y = line.top + size / 2;
      for (const ch of line.text) {
        drawText(ctx, ch, line.left + line.width / 2, y, paint.outline, size);
        y += size;
      }
      continue;
    }
    // 行幅を超える訳文：右側の背景を塗り（画面の重ね表示と同一）
    if (line.textWidth > line.width && paint.background !== 'transparent') {
      ctx.fillStyle = paint.background;
      ctx.fillRect(line.left, line.top, line.textWidth + l.pad, line.height);
    }
    const room = Math.max(line.width, line.textWidth);
    const x = l.align === 'center' ? line.left + room / 2 : l.align === 'right' ? line.left + room : line.left;
    ctx.textAlign = l.align === 'center' ? 'center' : l.align === 'right' ? 'right' : 'left';
    ctx.fillStyle = paint.color;
    // 長体：行の起点を基準に横方向へ縮小。
    const squeeze = l.look.stretch;
    ctx.save();
    ctx.translate(x, 0);
    ctx.scale(squeeze, 1);
    drawText(ctx, line.text, 0, line.top + line.height / 2, paint.outline, size);
    ctx.restore();
  }
  ctx.restore();
}

/** 原画像（PNG・JPEG 等）へ訳文を重ね描きした canvas。`result` が null の場合は原画像のみ。 */
export async function paintTranslatedPage(
  image: Uint8Array,
  result: CaptureFlowResult | null,
  fontFamily: string
): Promise<HTMLCanvasElement> {
  const bitmap = await createImageBitmap(new Blob([image as BlobPart]));
  const canvas = document.createElement('canvas');
  canvas.width = bitmap.width;
  canvas.height = bitmap.height;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('canvas unavailable');
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.drawImage(bitmap, 0, 0);
  bitmap.close();
  await paintTranslation(canvas, result, fontFamily);
  return canvas;
}

/** 原画像の描画済みの canvas へ訳文を重ね描き。`result` が null の場合は変更なし。 */
export async function paintTranslation(
  canvas: HTMLCanvasElement,
  result: CaptureFlowResult | null,
  fontFamily: string
): Promise<void> {
  if (!result?.image_size) return;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('canvas unavailable');
  const scale = result.image_size[0] / canvas.width;
  const probe = document.createElement('canvas').getContext('2d');
  if (!probe) throw new Error('canvas unavailable');
  const measureFor: MeasureFor = (look) => {
    const font = fontOf(look, 100, fontFamily);
    return (text) => {
      probe.font = font;
      return probe.measureText(text).width / 100;
    };
  };
  for (const l of pageLayout(result, scale, measureFor)) await paintBlock(ctx, l, fontFamily);
}
