/**
 * 配信用ウィンドウ：吸着先のウィンドウと訳文を合成した取込専用ウィンドウ
 * （バックエンド：`stream.rs`、描画：crate `moonlens-stream`）。
 * 翻訳ウィンドウは表示中の訳文を配置済みの状態で送信し、合成側は同一配置で描画。
 */

import type { FlowLine, FlowResult } from './flow-layout';
import { maskBands, textLook } from './lens-overlay';
import type { LiveBox } from './live';
import { DEFAULT_WINDOW_TEXT, fontWeight, type WindowText } from './window-text';

/** 当該ウィンドウの配信用ウィンドウの状態。 */
export interface StreamState {
  /** 当該環境での対応可否（Windows のみ対応）。 */
  supported: boolean;
  /** 吸着先の配信用ウィンドウが稼働中。 */
  active: boolean;
  /** 配信用ウィンドウのタイトル（取込ツールでの選択対象）。 */
  title: string | null;
}

export const NO_STREAM: StreamState = { supported: false, active: false, title: null };

/** バックエンド → 当該ウィンドウ：状態の変化（{@link StreamState}）。 */
export const STREAM_EVENT = 'moonlens://stream';

type Rgb = [number, number, number];

/** 訳文 1 行。`rect` はクライアント領域左上からの物理ピクセル `[x, y, w, h]`。 */
export interface StreamLine {
  text: string;
  rect: [number, number, number, number];
  /** 翻訳ウィンドウ上での文字列幅（物理ピクセル）。 */
  text_width: number;
  /** 枠外へ延伸する行：文字の背後を枠の色で塗装。 */
  backed: boolean;
}

/** 訳文 1 段落：原文を隠蔽する枠と、枠上の各行。 */
export interface StreamItem {
  rect: [number, number, number, number];
  /** 枠の塗装範囲（行単位）。空：`rect` 全体。隣接する画像を隠蔽しない枠で使用。 */
  fills: [number, number, number, number][];
  background: Rgb;
  foreground: Rgb;
  bold: boolean;
  /** CSS の font-weight（原文準拠・利用者の指定）。 */
  weight: number;
  italic: boolean;
  /** 書体名（空値：合成側の標準書体）。 */
  font: string;
  /** 枠・訳文の不透明度（0〜1）。 */
  opacity: number;
  /** 文字サイズ（物理ピクセル）。 */
  font_px: number;
  align: 'left' | 'center' | 'right';
  lines: StreamLine[];
}

/** 色の指定がない段落の配色（翻訳ウィンドウの既定と同一）。 */
const PAPER: Rgb = [255, 255, 255];
const INK: Rgb = [17, 17, 17];

/**
 * 表示中の枠を合成用の描画内容へ変換。
 * `layouts`：枠のキー別の行配置（未配置・翻訳待機中の枠は塗装のみ）。
 * `top`：枠の基準（本体領域）のクライアント領域上端からの距離（CSS px）。
 * `style`：訳文表示の設定（書体・ウェイト・不透明度）。
 */
export function streamItems(
  boxes: LiveBox[],
  layouts: ReadonlyMap<string, FlowResult>,
  dpr: number,
  top: number,
  style: WindowText = DEFAULT_WINDOW_TEXT
): StreamItem[] {
  const px = (v: number) => Math.round(v * dpr * 100) / 100;
  return boxes.map((b) => {
    const layout = b.pending ? undefined : layouts.get(b.rect.key);
    const x = b.rect.left;
    const y = b.rect.top + top;
    // 字幅（長体）は行の文字列幅（text_width）へ反映済み：合成側が同一の幅へ縮小。
    const look = textLook(b.block, dpr, style.weight === 'source' ? null : fontWeight(style.weight, false));
    return {
      rect: [px(x), px(y), px(b.rect.width), px(b.rect.height)],
      fills: maskBands(b.block, dpr).map((m) => [px(x), px(y + m.top), px(m.right), px(m.bottom - m.top)]),
      background: b.block.colors?.background ?? PAPER,
      foreground: b.block.colors?.foreground ?? INK,
      bold: look.weight >= 700,
      weight: look.weight,
      italic: look.italic,
      font: style.native,
      opacity: style.opacity,
      font_px: px(layout?.fontSize ?? 0),
      // 縦書きの原文：縦書きの訳文は列単位、横書きの訳文は枠内の中央揃え（FlowText と同一）。
      align: layout?.vertical || b.block.vertical ? 'center' : (b.block.align ?? 'left'),
      lines: (layout?.vertical ? uprightCells(layout, b.block.align ?? 'left') : (layout?.lines ?? [])).map((l) => ({
        text: l.text,
        rect: [px(x + l.left), px(y + l.top), px(l.width), px(l.height)],
        text_width: px(l.textWidth),
        backed: l.textWidth > l.width
      }))
    };
  });
}

/** 縦書き用の字形（句読点・括弧・長音）。 */
// i18n-ignore（縦書き字形の対応表）
const UPRIGHT: Record<string, string> = {
  // i18n-ignore
  '、': '︑', '。': '︒', '，': '︐', '「': '﹁', '」': '﹂', '『': '﹃', '』': '﹄',
  // i18n-ignore
  '（': '︵', '）': '︶', '(': '︵', ')': '︶', '…': '︙', '‥': '︰', 'ー': '丨', '－': '丨', '〜': '≀'
};

/**
 * 縦書きの列を 1 文字単位の行へ分割（合成側は横書きのみ描画）。
 * 各文字は列幅の中央、文字サイズ間隔で配置（`align`：列方向の揃え、left＝上端）。
 */
function uprightCells(layout: FlowResult, align: 'left' | 'center' | 'right'): FlowLine[] {
  const fs = layout.fontSize;
  return layout.lines.flatMap((col) => {
    const chars = Array.from(col.text);
    const step = chars.length > 0 ? Math.min(fs, col.textWidth / chars.length || fs) : fs;
    const room = col.height - step * chars.length;
    const start = col.top + (align === 'center' ? room / 2 : align === 'right' ? room : 0);
    return chars.map((c, i) => ({
      text: UPRIGHT[c] ?? c,
      left: col.left,
      top: start + i * step,
      width: col.width,
      height: step,
      textWidth: 0
    }));
  });
}
