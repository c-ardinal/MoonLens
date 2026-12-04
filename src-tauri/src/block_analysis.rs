//! 段落ごとの解析（取込み画像の画素の計測）：色・太字・書式・原文の消去。
//!
//! 段落化（[`crate::layout`]）の後、段落ごとに [`analyze`] で [`LensBlock`] を作成。
//! 行単位の計測（色・書式）は [`RowProbe`] で記憶し、段落化の前の文字サイズの計測と
//! 段落の見本の行の計測で共用（同一の行の再計測の回避）。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use image::RgbaImage;

use crate::{
    erase,
    layout::{self, BBox, BlockColors, TextBlock},
    pipeline::{LensBlock, OcrBox},
    text_style::{self, Metrics},
};

/// 行の枠の比較キー（座標のビット列）。
type RowKey = [u32; 4];

fn key_of(r: BBox) -> RowKey {
    r.map(f32::to_bits)
}

/// 行単位の計測（色・書式の生の値）の記憶。同一の画像・同一の行の計測は 1 回のみ。
pub struct RowProbe<'a> {
    img: &'a RgbaImage,
    colors: HashMap<(RowKey, Option<RowKey>), BlockColors>,
    metrics: HashMap<(RowKey, BlockColors), Option<Metrics>>,
}

impl<'a> RowProbe<'a> {
    pub fn new(img: &'a RgbaImage) -> Self {
        Self {
            img,
            colors: HashMap::new(),
            metrics: HashMap::new(),
        }
    }

    pub fn img(&self) -> &'a RgbaImage {
        self.img
    }

    /// 行の色（[`layout::estimate_colors_in`]）。`limit`：表のセル。
    pub fn colors(&mut self, row: BBox, limit: Option<BBox>) -> BlockColors {
        let img = self.img;
        *self
            .colors
            .entry((key_of(row), limit.map(key_of)))
            .or_insert_with(|| layout::estimate_colors_in(img, row, limit))
    }

    /// 行の書式の生の値（[`text_style::measure`]）。
    pub fn metrics(&mut self, row: BBox, colors: BlockColors) -> Option<Metrics> {
        let img = self.img;
        *self
            .metrics
            .entry((key_of(row), colors))
            .or_insert_with(|| text_style::measure(img, row, colors))
    }

    /// 段落化の前の各行の文字サイズ（墨の高さ基準）：中央揃えの題名と著者名等、枠の高さは
    /// 同程度でも文字の大きさが異なる行の連結を防止。4 文字未満・縦長の行は対象外。
    pub fn line_sizes(&mut self, lines: &[crate::providers::OcrLine]) -> Vec<(BBox, f32)> {
        lines
            .iter()
            .filter(|l| l.text.trim().chars().count() >= 4 && l.bbox[2] > l.bbox[3])
            .filter_map(|l| {
                let c = self.colors(l.bbox, None);
                let m = self.metrics(l.bbox, c)?;
                Some((l.bbox, text_style::estimate(&m, &l.text, &[l.bbox]).font_px))
            })
            .collect()
    }
}

/// 段落の解析の入力（段落化・表の罫線・装飾の判定の結果）。
pub struct BlockInput<'b> {
    pub block: &'b TextBlock,
    /// 段落を含む表のセルと、セル内の唯一の段落か否か。
    pub cell: Option<(BBox, bool)>,
    pub decorative: bool,
    /// 開発者向けの OCR の読取り結果（非表示の場合は空）。
    pub ocr: Vec<OcrBox>,
}

/// 段落の解析結果と原文の消去の所要時間。
pub struct Analyzed {
    pub block: LensBlock,
    pub erase_time: Duration,
}

/// 段落 1 件の解析。`image_height`：取込み画像の高さ（画像外の行の除外）。
pub fn analyze(probe: &mut RowProbe, input: BlockInput, image_height: f32) -> Analyzed {
    let BlockInput {
        block: b,
        cell,
        decorative,
        ocr,
    } = input;
    let img = probe.img();
    // Of the rows in the picture: a scroll may have taken the others out of view.
    let shown: Vec<BBox> = b
        .lines
        .iter()
        .filter(|r| r[1] >= 0.0 && r[1] + r[3] <= image_height)
        .copied()
        .collect();
    // Colours and stroke weight are read from one row: the box of a paragraph
    // may also hold a picture beside it.
    let sample = layout::sample_of(&shown, b.vertical, b.bbox);
    let colors = (b.bbox[2] > 0.0).then(|| probe.colors(sample, cell.map(|(c, _)| c)));
    // Against the sampled row's own height: the font-size hint of a block may
    // come from its neighbours (see `layout::group_lines`).
    let row_height = match (shown.is_empty(), b.vertical) {
        (true, _) => b.line_height,
        (false, false) => sample[3],
        (false, true) => sample[2],
    };
    let bold = colors.is_some_and(|c| {
        layout::looks_bold(&b.text, layout::stroke_ratio(img, sample, c, row_height))
    });
    // 原文の書式（文字サイズ・ウェイト・字幅・斜体）。縦書きは対象外。
    let metrics = colors
        .filter(|_| !b.vertical && !shown.is_empty())
        .and_then(|c| probe.metrics(sample, c));
    // 字幅の推定は段落の全文と全行の幅の比：画像外の行が有る段落は対象外
    // （表示中の行の幅のみでは長体と誤判定）。
    let width_rows: &[BBox] = match shown.len() == b.lines.len() {
        true => &shown,
        false => &[],
    };
    let style = metrics.map(|m| text_style::estimate(&m, &b.text, width_rows));
    // 行の枠の外側へ続く墨（OCR の枠が切ったディセンダ等）：見本の行と段落の枠を
    // 墨の範囲まで拡張（訳文の表示範囲・原文の消去範囲が文字の一部を欠く現象の防止）。
    let grown;
    let b = match metrics.map(|m| m.outside) {
        Some([up, down]) if up > 0.0 || down > 0.0 => {
            grown = grow_row(b, sample, up, down);
            &grown
        }
        _ => b,
    };
    let row_limits = colors
        .map(|c| layout::row_limits(img, b, c.background))
        .unwrap_or_default();
    // Text on a picture or gradient: repaint the text pixels only (see `erase`).
    // `None` on a plain background.
    let rows: &[BBox] = if b.lines.is_empty() {
        std::slice::from_ref(&b.bbox)
    } else {
        &b.lines
    };
    // セルを満たす段落：罫線・透かしを残し、原文の文字の画素のみ消去。
    let plain_cell = cell.is_some_and(|(_, alone)| alone);
    let started = Instant::now();
    let erase = colors.and_then(|c| {
        erase::patch(
            img,
            &erase::Target {
                rows,
                limits: &row_limits,
                line_height: b.line_height,
                foreground: c.foreground,
                bounds: cell.filter(|(_, alone)| *alone).map(|(c, _)| c),
                plain_too: plain_cell,
            },
        )
    });
    let erase_time = started.elapsed();
    // On a picture the erase reads the text colour better.
    // 無地のセル：コントラスト基準の色（消去の色は透かし等の淡色を誤検出）。
    let colors = colors.map(|c| BlockColors {
        foreground: erase
            .as_ref()
            .filter(|_| !plain_cell)
            .map_or(c.foreground, |e| e.foreground),
        ..c
    });
    let block = LensBlock {
        // セル内の唯一の段落：セルの全体を訳文の範囲へ（罫線の内側で改行・縮小）。
        bbox: match cell {
            Some((c, true)) => c,
            _ => b.bbox,
        },
        cell: cell.map(|(c, _)| c),
        fills_cell: plain_cell,
        line_height: b.line_height,
        source: b.text.clone(),
        translation: None,
        colors,
        same_language: false,
        from_cache: false,
        align: b.align,
        bold,
        style,
        decorative,
        lines: b.lines.clone(),
        row_limits,
        erase,
        size_group: b.size_group,
        vertical: b.vertical,
        ocr,
    };
    Analyzed { block, erase_time }
}

/// 段落 `b` の行 `row` を上へ `up`・下へ `down` 拡張し、段落の枠も追従。
fn grow_row(b: &TextBlock, row: BBox, up: f32, down: f32) -> TextBlock {
    let mut b = b.clone();
    for r in b.lines.iter_mut().filter(|r| **r == row) {
        *r = [r[0], r[1] - up, r[2], r[3] + up + down];
    }
    let top = b.bbox[1].min(row[1] - up);
    let bottom = (b.bbox[1] + b.bbox[3]).max(row[1] + row[3] + down);
    b.bbox = [b.bbox[0], top, b.bbox[2], bottom - top];
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(rows: &[BBox], bbox: BBox) -> TextBlock {
        TextBlock {
            text: "x".into(),
            bbox,
            line_height: 20.0,
            line_count: rows.len(),
            align: layout::Align::Left,
            lines: rows.to_vec(),
            size_group: None,
            vertical: false,
        }
    }

    #[test]
    fn ink_below_the_row_box_grows_the_row_and_the_block() {
        let rows = [[10.0, 0.0, 200.0, 20.0], [10.0, 30.0, 180.0, 20.0]];
        let g = grow_row(&block(&rows, [10.0, 0.0, 200.0, 50.0]), rows[1], 0.0, 6.0);
        assert_eq!(g.lines, vec![rows[0], [10.0, 30.0, 180.0, 26.0]]);
        assert_eq!(g.bbox, [10.0, 0.0, 200.0, 56.0]);
    }

    /// 黒地に白の帯（文字の代用）の画像。
    fn picture() -> RgbaImage {
        RgbaImage::from_fn(120, 60, |x, y| {
            let ink = (10..110).contains(&x) && (20..32).contains(&y) && x % 4 != 0;
            image::Rgba(if ink {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            })
        })
    }

    #[test]
    fn the_probe_measures_a_row_once_and_gives_the_same_values() {
        let img = picture();
        let mut probe = RowProbe::new(&img);
        let row = [8.0, 16.0, 104.0, 20.0];
        let c = probe.colors(row, None);
        assert_eq!(c, layout::estimate_colors(&img, row));
        assert_eq!(probe.metrics(row, c), text_style::measure(&img, row, c));
        probe.colors(row, None);
        probe.metrics(row, c);
        assert_eq!((probe.colors.len(), probe.metrics.len()), (1, 1));
        // セルの範囲の異なる計測は別個に記憶。
        probe.colors(row, Some([0.0, 0.0, 120.0, 60.0]));
        assert_eq!(probe.colors.len(), 2);
    }

    #[test]
    fn rows_out_of_the_picture_are_not_sampled() {
        let img = picture();
        let mut probe = RowProbe::new(&img);
        // 2 行目は画像の下端の外（スクロールで画面外）。
        let rows = [[8.0, 16.0, 104.0, 20.0], [8.0, 50.0, 110.0, 20.0]];
        let b = block(&rows, [8.0, 16.0, 110.0, 54.0]);
        let input = BlockInput {
            block: &b,
            cell: None,
            decorative: false,
            ocr: Vec::new(),
        };
        let a = analyze(&mut probe, input, 60.0);
        assert!(probe.colors.contains_key(&(key_of(rows[0]), None)));
        assert!(!probe.colors.contains_key(&(key_of(rows[1]), None)));
        // 画像外の行の有る段落：字幅の推定は対象外（等倍）。
        assert_eq!(a.block.style.map(|s| s.stretch), Some(1.0));
    }
}
