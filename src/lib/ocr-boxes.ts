// 文字認識の検出枠（設定 › 開発者 › developer.ocr_boxes）：ウィンドウ翻訳の段落枠と OCR 行枠の配置計算。
import type { LensBlock, Settings } from '$lib/ipc';

/** 表示条件：開発者機能（一括 ON/OFF）と検出枠の双方が ON。 */
export function ocrBoxesOn(s: Settings | null | undefined): boolean {
  return s?.developer?.enabled === true && s?.developer?.ocr_boxes === true;
}

/** 信頼度の要注意域の境界（未満：橙）。OCR の追加文字体系の再読判定と同値。 */
export const OCR_DOUBTFUL = 0.85;

/** 段落枠の色相：行枠の緑・橙との混同回避のため寒色・紫系のみで巡回。 */
const PARAGRAPH_HUES = [190, 300, 220, 330, 260];

export interface CssBox {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface ParagraphFrame {
  key: string;
  /** 読取順の番号（1 起点、受信順＝翻訳の結合単位の順）。 */
  n: number;
  hue: number;
  rect: CssBox;
}

export interface ReadingFrame {
  key: string;
  confidence: number;
  doubtful: boolean;
  rect: CssBox;
}

const css = ([x, y, w, h]: [number, number, number, number], dpr: number): CssBox => ({
  left: x / dpr,
  top: y / dpr,
  width: w / dpr,
  height: h / dpr
});

/** 表示対象の枠（再読待ちの段落、位置不明の段落は除外）。翻訳対象外（同一言語）の段落も検出結果として表示。 */
export function ocrFrames(
  blocks: LensBlock[],
  hidden: Set<number>,
  dpr: number
): { paragraphs: ParagraphFrame[]; readings: ReadingFrame[] } {
  const paragraphs: ParagraphFrame[] = [];
  const readings: ReadingFrame[] = [];
  blocks.forEach((b, i) => {
    if (hidden.has(i) || b.bbox[2] <= 0 || b.bbox[3] <= 0) return;
    paragraphs.push({
      key: `${i}:${b.source}`,
      n: i + 1,
      hue: PARAGRAPH_HUES[i % PARAGRAPH_HUES.length],
      rect: css(b.bbox, dpr)
    });
    (b.ocr ?? []).forEach((o, j) => {
      readings.push({
        key: `${i}:${j}`,
        confidence: o.confidence,
        doubtful: o.confidence < OCR_DOUBTFUL,
        rect: css(o.bbox, dpr)
      });
    });
  });
  return { paragraphs, readings };
}

/** 信頼度の表示値（小数 2 桁、切捨て：0.849 を 0.85 と誤表示しない）。 */
export function confidenceLabel(c: number): string {
  return (Math.floor(Math.max(0, Math.min(1, c)) * 100 + 1e-6) / 100).toFixed(2);
}
