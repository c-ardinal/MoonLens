/**
 * 1 ブロックの訳文の配置の入力（画面の重ね表示・翻訳済みのページ画像の共用）と、
 * 訳文の箱の描画対象の判定（ウィンドウ翻訳・画像翻訳・ページ画像の共用）。
 * DOM・Tauri へ非依存。
 */
import type { LensBlock } from './ipc';
import { flowColumns, flowLayout, wordCap, writesVertically, type FlowOptions, type FlowResult, type Row } from './flow-layout';
import { padOf, type TextLook } from './lens-overlay';

/**
 * 訳文の箱を描画するブロック：面積が有り、翻訳先の言語と異なる原文。
 * 訳文の無いブロックは翻訳中のみ（原文の遮蔽）。終了・失敗後は原文を表示。
 */
export function paintsBlock(b: LensBlock, translating: boolean): boolean {
  return b.bbox[2] > 0 && b.bbox[3] > 0 && !b.same_language && (b.translation != null || translating);
}

/** 原文の行（箱の左上が原点、描画先の画素）。`scale`：結果の座標 ÷ 描画先の画素。 */
export function rowsOf(b: LensBlock, scale: number, pad = padOf(b)): Row[] {
  const [bx, by] = b.bbox;
  return (b.lines ?? []).map(([x, y, w, h], i) => {
    const limit = b.row_limits?.[i];
    return {
      left: (x - bx) / scale + pad,
      top: (y - by) / scale + pad,
      width: w / scale,
      height: h / scale,
      ...(limit == null ? {} : { limit: (limit - bx) / scale + pad })
    };
  });
}

/** 訳文の配置の入力。 */
export interface FlowInput {
  block: LensBlock;
  text: string;
  scale: number;
  look: TextLook;
  /** 字幅の計測（字幅の倍率の適用後）。 */
  measure: (text: string) => number;
  /** 箱の右側の伸長可能な幅（描画先の画素）。 */
  grow: number;
  pad?: number;
}

/** 配置の関数と入力。`flow(text, { ...options, maxFont })` で上限の変更後の再配置。 */
export interface FlowPlan {
  flow: (text: string, options: FlowOptions) => FlowResult;
  options: FlowOptions;
}

/**
 * 訳文の配置の計画。縦書きの原文：日本語・中国語の訳文は原文の列へ縦書き、
 * それ以外は箱の中央へ横書き（単語の途中の改行の回避のため文字サイズを制限）。
 */
export function flowPlan({ block, text, scale, look, measure, grow, pad = padOf(block) }: FlowInput): FlowPlan {
  const columns = !!block.vertical && writesVertically(text);
  const across = !!block.vertical && !columns;
  const width = block.bbox[2] / scale + pad * 2;
  const height = block.bbox[3] / scale + pad * 2;
  return {
    flow: columns ? flowColumns : flowLayout,
    options: {
      width,
      height,
      rows: across ? [] : rowsOf(block, scale, pad),
      align: across ? 'center' : (block.align ?? 'left'),
      maxFont: across ? Math.min(look.maxFont, wordCap(text, width - pad * 2, measure)) : look.maxFont,
      fillMax: look.fillMax,
      grow: block.vertical ? 0 : grow,
      measure
    }
  };
}

/** 計画どおりの配置と、上限 `cap`（見出し群の共通サイズ）の適用後の配置。 */
export function placeWithCap(text: string, plan: FlowPlan, fit: FlowResult, cap: number | undefined): FlowResult {
  return cap != null && cap < fit.fontSize ? plan.flow(text, { ...plan.options, maxFont: cap, fillMax: cap }) : fit;
}
