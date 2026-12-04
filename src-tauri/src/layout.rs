//! Text layout analysis for in-place ("Lens-style") translation.
//!
//! OCR engines hand back individual *lines*. Translating line by line
//! loses sentence context (a sentence wrapped over three lines becomes
//! three fragments), and translating everything as one blob loses the
//! position information needed to paint the translation back over the
//! original text. This module sits in between:
//!
//! 1. [`group_lines`] clusters lines into paragraph-like blocks using
//!    vertical proximity, horizontal overlap and line-height similarity.
//! 2. [`unwrap_lines`] joins the lines of a block into one string,
//!    de-hyphenating and using no separator between CJK characters.
//! 3. [`split_translation`] maps a translation of `"block\n\nblock"`
//!    back onto the blocks.
//! 4. [`estimate_colors`] samples the captured image so the renderer can
//!    erase the original text with the surrounding background colour
//!    and paint the translation in a matching foreground colour.
//!
//! Everything here is pure and unit tested; no display server needed.

use image::RgbaImage;
use serde::{Deserialize, Serialize};

use crate::providers::OcrLine;
use crate::table_rules::Rules;

/// Axis-aligned rect in image pixels: `[x, y, w, h]`.
pub type BBox = [f32; 4];

/// A paragraph-like group of OCR lines.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TextBlock {
    /// Unwrapped text of the whole block (lines joined).
    pub text: String,
    /// Union of the line rects.
    pub bbox: BBox,
    /// Median line height in pixels. The renderer uses it as the
    /// starting font size when fitting the translation into `bbox`.
    pub line_height: f32,
    /// Number of source lines in the block.
    pub line_count: usize,
    /// Horizontal alignment of the source lines, so the translation is
    /// laid out the same way (centred headings stay centred).
    #[serde(default)]
    pub align: Align,
    /// Rects of the source text rows, top to bottom. The renderer flows
    /// the translation over these rows so it keeps the original line
    /// positions, indents and spacing. OCR fragments on the same row are
    /// merged into one rect.
    #[serde(default)]
    pub lines: Vec<BBox>,
    /// Single-row labels set in one font (a menu column, a row of tabs)
    /// share an id here, unique within one reading: their translations
    /// are drawn in one size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_group: Option<u32>,
    /// Set in vertical writing (縦書き): `lines` are the text columns,
    /// right to left, and `line_height` is the column width (the
    /// character size). `align` is along the columns (left = top).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vertical: bool,
}

/// Horizontal text alignment of a block.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// Infer alignment from line rects. Needs at least two lines of clearly
/// different widths; otherwise (single lines, justified paragraphs)
/// every edge lines up and left is the safe answer.
pub fn detect_align(lines: &[BBox]) -> Align {
    if lines.len() < 2 {
        return Align::Left;
    }
    let spread = |f: &dyn Fn(&BBox) -> f32| {
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for b in lines {
            let v = f(b);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        hi - lo
    };
    let mut heights: Vec<f32> = lines.iter().map(|b| b[3]).collect();
    let h = median(&mut heights).max(1.0);
    let left = spread(&|b| b[0]);
    let right = spread(&|b| right(b));
    let center = spread(&|b| b[0] + b[2] / 2.0);
    let widths = spread(&|b| b[2]);
    // All lines about the same width: alignment is not observable.
    if widths < h {
        return Align::Left;
    }
    let tol = 0.6 * h;
    if left <= tol {
        Align::Left
    } else if center <= tol && center < right {
        Align::Center
    } else if right <= tol {
        Align::Right
    } else {
        Align::Left
    }
}

fn bottom(b: &BBox) -> f32 {
    b[1] + b[3]
}
fn right(b: &BBox) -> f32 {
    b[0] + b[2]
}

fn union(a: &BBox, b: &BBox) -> BBox {
    let x0 = a[0].min(b[0]);
    let y0 = a[1].min(b[1]);
    let x1 = right(a).max(right(b));
    let y1 = bottom(a).max(bottom(b));
    [x0, y0, x1 - x0, y1 - y0]
}

fn median(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    values[values.len() / 2]
}

/// Largest height ratio between consecutive lines of one paragraph. OCR
/// line boxes of the same font vary by about 20 % (a row with `y`, `g`,
/// `p` descenders is taller than one without), while headings are
/// usually 1.4× the body text or more.
const MAX_LINE_HEIGHT_RATIO: f32 = 1.3;

struct Building {
    bbox: BBox,
    last: BBox,
    /// Gap between the first two lines, once known.
    spacing: Option<f32>,
    lines: Vec<OcrLine>,
}

/// Group OCR lines into paragraph blocks.
///
/// A line joins the most recent compatible block when
/// - its top is close enough below the block's last line (≤ 0.9 line
///   heights, or ≤ 1.6 for a sentence that visibly runs on, so widely
///   spaced text stays one paragraph; tightened once the block's own
///   line spacing is known, and when the previous line was not wrapped),
/// - it does not start a list item,
/// - it starts at the block's left edge (or shares the centre),
/// - its height is within 1.3× of the block's last line (headings vs body
///   text become separate blocks), and
/// - it horizontally overlaps the block (keeps columns apart).
///
/// Columns of vertical text (縦書き) take the same rules, read right to
/// left, and become blocks with [`TextBlock::vertical`] set.
///
/// Lines with an empty/zero bbox (OCR engines that do not report
/// geometry) are put in a single block so callers still get text.
pub fn group_lines(lines: &[OcrLine]) -> Vec<TextBlock> {
    group_lines_with(lines, &Rules::default())
}

/// [`group_lines`] on a page with table rules: lines a rule stands
/// between (rows of a table, a caption above the table) never join.
pub fn group_lines_with(lines: &[OcrLine], rules: &Rules) -> Vec<TextBlock> {
    group_lines_sized(lines, rules, &[])
}

/// [`group_lines_with`] plus the font size of each line (`(line bbox, px)`,
/// see [`crate::text_style`]): centred lines of clearly different sizes (a
/// title over its authors) stay apart even when their OCR boxes are of a
/// similar height.
pub fn group_lines_sized(
    lines: &[OcrLine],
    rules: &Rules,
    sizes: &[(BBox, f32)],
) -> Vec<TextBlock> {
    let usable: Vec<OcrLine> = lines
        .iter()
        .filter(|l| !l.text.trim().is_empty())
        .cloned()
        .collect();
    if usable.is_empty() {
        return vec![];
    }
    let no_geometry = usable.iter().all(|l| l.bbox[2] <= 0.0 || l.bbox[3] <= 0.0);
    if no_geometry {
        let text = unwrap_lines(usable.iter().map(|l| l.text.as_str()));
        return vec![TextBlock {
            text,
            bbox: [0.0, 0.0, 0.0, 0.0],
            line_height: 0.0,
            line_count: usable.len(),
            align: Align::Left,
            lines: vec![],
            size_group: None,
            vertical: false,
        }];
    }

    let (columns, rows) = split_columns(usable);
    let mut out = group_rows(rows, false, rules, sizes);
    harmonize_line_heights(&mut out);
    // Vertical text: the columns turned into rows (right to left becomes
    // top to bottom, the top of a column its left edge) take the same
    // paragraph rules, then turn back.
    let turned = columns
        .into_iter()
        .map(|l| OcrLine {
            bbox: to_rows(l.bbox),
            ..l
        })
        .collect();
    out.extend(
        group_rows(turned, true, &Rules::default(), &[])
            .into_iter()
            .map(|b| TextBlock {
                bbox: from_rows(b.bbox),
                lines: b.lines.iter().map(|&r| from_rows(r)).collect(),
                vertical: true,
                ..b
            }),
    );
    sort_reading_order(&mut out);
    out
}

/// Reading order: horizontal blocks top to bottom, then left to right;
/// vertical blocks whose heights overlap (a band of columns, a row of
/// balloons) right to left, the band placed by its top.
fn sort_reading_order(blocks: &mut [TextBlock]) {
    let mut band_top: Vec<f32> = blocks.iter().map(|b| b.bbox[1]).collect();
    let mut band_bottom: Vec<f32> = blocks.iter().map(bottom_of).collect();
    // Grow each vertical block's band over the vertical blocks it
    // overlaps until nothing changes (bands are few and small).
    let vertical: Vec<usize> = (0..blocks.len()).filter(|&i| blocks[i].vertical).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for &i in &vertical {
            for &j in &vertical {
                let overlap = band_top[i] < band_bottom[j] && band_top[j] < band_bottom[i];
                if overlap && (band_top[j] < band_top[i] || band_bottom[j] > band_bottom[i]) {
                    band_top[i] = band_top[i].min(band_top[j]);
                    band_bottom[i] = band_bottom[i].max(band_bottom[j]);
                    changed = true;
                }
            }
        }
    }
    let key = |i: usize| -> (f32, f32) {
        let b = &blocks[i];
        if b.vertical {
            (band_top[i], -right(&b.bbox))
        } else {
            (b.bbox[1], b.bbox[0])
        }
    };
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    order.sort_by(|&a, &b| {
        key(a)
            .partial_cmp(&key(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let sorted: Vec<TextBlock> = order.iter().map(|&i| blocks[i].clone()).collect();
    blocks.clone_from_slice(&sorted);
}

fn bottom_of(b: &TextBlock) -> f32 {
    bottom(&b.bbox)
}

/// A line box at least this many times as tall as wide is a column of
/// vertical text (the reading turns such crops, see `ocr_ppocr`).
const COLUMN_RATIO: f32 = 1.5;

/// A column of vertical text: a tall box holding at least two
/// characters, CJK or marks (`！？`). A lone narrow glyph (`1`, `l`) or a
/// Latin word is not.
fn is_column(l: &OcrLine) -> bool {
    let b = l.bbox;
    let chars: Vec<char> = l.text.chars().filter(|c| !c.is_whitespace()).collect();
    b[3] >= b[2] * COLUMN_RATIO
        && chars.len() >= 2
        && (chars.iter().any(|&c| is_cjk(c)) || chars.iter().all(|c| !c.is_alphanumeric()))
}

/// A column turned into a row, and back: `[x, y, w, h]` →
/// `[y, -(x + w), h, w]`.
fn to_rows(b: BBox) -> BBox {
    [b[1], -(b[0] + b[2]), b[3], b[2]]
}
fn from_rows(t: BBox) -> BBox {
    [-(t[1] + t[3]), t[0], t[3], t[2]]
}

/// Split lines into vertical text columns and horizontal rows. A short
/// column of one or two characters is about square: it counts as a
/// column when it stands right beside a column of the same width (the
/// last column of a paragraph, `か。`).
fn split_columns(lines: Vec<OcrLine>) -> (Vec<OcrLine>, Vec<OcrLine>) {
    let tall: Vec<BBox> = lines
        .iter()
        .filter(|l| is_column(l))
        .map(|l| l.bbox)
        .collect();
    if tall.is_empty() {
        return (vec![], lines);
    }
    let beside_column = |l: &OcrLine| {
        let b = l.bbox;
        let short = l.text.trim().chars().count() <= 2 && l.text.chars().any(is_cjk);
        short
            && b[3] >= b[2] * 0.7
            && tall.iter().any(|c| {
                let ratio = (b[2] / c[2]).max(c[2] / b[2]);
                let gap = (b[0] - right(c)).max(c[0] - right(&b));
                ratio <= 1.4 && gap <= c[2] && b[1] >= c[1] - c[2] && b[1] < bottom(c)
            })
    };
    lines
        .into_iter()
        .partition(|l| is_column(l) || beside_column(l))
}

/// Group rows into paragraph blocks (see [`group_lines`]). `columns`:
/// the rows are turned columns of vertical text, where a paragraph
/// starts with an indent rather than after a short line (columns of
/// speech balloons end wherever the letterer broke them).
fn group_rows(
    mut usable: Vec<OcrLine>,
    columns: bool,
    rules: &Rules,
    sizes: &[(BBox, f32)],
) -> Vec<TextBlock> {
    let size_of = |r: &BBox| sizes.iter().find(|(b, _)| b == r).map(|(_, px)| *px);
    if usable.is_empty() {
        return vec![];
    }
    // Reading order: top to bottom, then left to right.
    usable.sort_by(|a, b| {
        a.bbox[1]
            .partial_cmp(&b.bbox[1])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                a.bbox[0]
                    .partial_cmp(&b.bbox[0])
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });

    let mut blocks: Vec<Building> = Vec::new();
    for line in usable {
        let lb = line.bbox;
        let lh = lb[3].max(1.0);
        let mut target: Option<usize> = None;
        // Prefer the most recently started block that fits; scanning in
        // reverse keeps multi-column layouts from merging.
        for (i, b) in blocks.iter().enumerate().rev() {
            let prev_h = b.last[3].max(1.0);
            let gap = lb[1] - bottom(&b.last);
            let size_ratio = (lh / prev_h).max(prev_h / lh);
            // A column of one or two marks (`！？`) is narrower than the
            // characters beside it.
            let marks_column =
                columns && size_ratio <= 1.6 && line.text.trim().chars().count() <= 2;
            // Overlap with the previous *line*, not the block: a wide
            // paragraph above two columns must not swallow the right one.
            let overlap = right(&lb).min(right(&b.last)) - lb[0].max(b.last[0]);
            let h = prev_h.max(lh);
            let center = |r: &BBox| r[0] + r[2] / 2.0;
            let prev_text = b.lines.last().map(|l| l.text.as_str()).unwrap_or("");
            // The previous line was not wrapped: it left room for the
            // first word of this line. While the sentence runs on, the
            // room is measured against the lines above only (text
            // beside a picture is narrower than the text below it).
            let runs_on = runs_on(prev_text, &line.text, &b.last, h);
            let reach = if runs_on {
                right(&b.bbox)
            } else {
                right(&b.bbox).max(right(&lb))
            };
            // 表のセル内の行：折返しの位置はセルの右端（罫線）。
            let cell = rules.cell_of(b.last).filter(|_| !columns);
            let reach = cell.map_or(reach, |c| reach.max(c[0] + c[2]));
            let centred = (center(&lb) - center(&b.last)).abs() <= h * 0.75
                && (lb[0] - b.last[0]).abs() > h * 0.75;
            let indented = lb[0] - b.bbox[0] >= h * 0.5;
            let ended = !centred
                && (!columns || indented)
                && reach - right(&b.last) > first_word_width(&line.text, &lb) * 1.3 + h * 0.3;
            // CJK text is often set with 1.6–1.8 line height, so allow up
            // to ~0.9 line heights between wrapped lines, and more when
            // the sentence visibly runs on (double-spaced text)...
            // Columns of vertical text are set wider apart still (line
            // height up to 2): their boxes are as narrow as the glyphs.
            let mut max_gap = if columns { h * 1.2 } else { h * 0.9 };
            if !ended && runs_on {
                max_gap = h * 1.6;
            }
            // ...but once a block has a line spacing, a clearly larger gap
            // is a paragraph break,
            if let Some(spacing) = b.spacing {
                max_gap = max_gap.min(spacing + h * 0.3);
            }
            // and a previous line that was not wrapped ended its
            // paragraph (or is a heading / speaker name above the text).
            if ended {
                max_gap = max_gap.min(h * 0.25);
            }
            // Wrapped lines share the left edge (or the centre, for
            // centred text); a line starting elsewhere is another column.
            // Columns of a balloon may start lower where a mark at their
            // top (`……`) was not detected.
            let reach_edge = if columns { h * 2.5 } else { h * 1.5 };
            let aligned = (lb[0] - b.bbox[0]).abs() <= reach_edge
                || (center(&lb) - center(&b.last)).abs() <= h * 1.5;
            // Lines on the same row (gap negative) belong together only
            // when they also overlap horizontally; otherwise they are
            // separate columns / UI labels.
            // Short capitalised rows stacked under each other are list
            // items / menu entries, not a wrapped sentence.
            // セルの右端で折返した行の次の行は続き（見出し・一覧の判定の対象外）。
            let wrapped_in_cell = cell.is_some() && !ended;
            let list_item = gap > 0.0
                && (starts_list_item(&line.text)
                    || (!wrapped_in_cell
                        && is_list_row(prev_text, &b.last, h)
                        && is_list_row(&line.text, &lb, h)));
            // 中央揃えの行：文字サイズが 1.25 倍超異なる行（題名と著者名）は別の段落。
            let other_size = centred
                && size_of(&b.last)
                    .zip(size_of(&lb))
                    .is_some_and(|(a, c)| a.max(c) > a.min(c) * 1.25);
            if gap <= max_gap
                && !list_item
                && !other_size
                && gap >= -prev_h * 0.5
                && (size_ratio <= MAX_LINE_HEIGHT_RATIO || marks_column)
                && overlap > 0.0
                && aligned
                && !rules.separates(b.last, lb)
            {
                target = Some(i);
                break;
            }
        }
        match target {
            Some(i) => {
                let b = &mut blocks[i];
                if b.spacing.is_none() {
                    b.spacing = Some((lb[1] - bottom(&b.last)).max(0.0));
                }
                b.bbox = union(&b.bbox, &lb);
                b.last = lb;
                b.lines.push(line);
            }
            None => blocks.push(Building {
                bbox: lb,
                last: lb,
                spacing: None,
                lines: vec![line],
            }),
        }
    }

    blocks
        .into_iter()
        .map(|b| {
            let mut heights: Vec<f32> = b.lines.iter().map(|l| l.bbox[3]).collect();
            TextBlock {
                text: unwrap_lines(b.lines.iter().map(|l| l.text.as_str())),
                bbox: b.bbox,
                line_height: median(&mut heights),
                line_count: b.lines.len(),
                align: detect_align(&b.lines.iter().map(|l| l.bbox).collect::<Vec<_>>()),
                lines: merge_rows(b.lines.iter().map(|l| l.bbox)),
                size_group: None,
                vertical: false,
            }
        })
        .collect()
}

/// Even out the font-size hint of blocks set in the same font:
/// single-row labels lined up in a column (menus, lists, table cells)
/// or side by side on one row (tabs, buttons, a table row), and
/// paragraphs of one body text. OCR boxes of the same font vary with
/// ascenders and descenders, which made neighbouring translations
/// visibly different in size. Labels linked through rows and columns
/// form one group (a status screen's two columns share their rows) and
/// take the group's median height; the group is also reported as
/// [`TextBlock::size_group`] so the renderer can give its translations
/// one size.
fn harmonize_line_heights(blocks: &mut [TextBlock]) {
    let single: Vec<(usize, BBox)> = blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| b.line_count == 1 && b.line_height > 0.0)
        .map(|(i, b)| (i, [b.bbox[0], b.bbox[1], b.bbox[2], b.line_height]))
        .collect();
    let mut label_group: Vec<usize> = (0..single.len()).collect();
    // Per group root: linked side by side at least once.
    let mut side_by_side = vec![false; single.len()];
    fn root(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    for a in 0..single.len() {
        for b in 0..a {
            let ((_, pa), (_, pb)) = (single[a], single[b]);
            let (ha, hb) = (pa[3], pb[3]);
            if (ha / hb).max(hb / ha) > 1.25 {
                continue;
            }
            let h = ha.min(hb);
            // Stacked: one left edge, next to each other (a row of tabs
            // above a menu is another set of labels).
            let v_gap = pa[1].max(pb[1]) - (pa[1] + pa[3]).min(pb[1] + pb[3]);
            let same_column = (pa[0] - pb[0]).abs() <= h && v_gap <= ha.max(hb) * 1.5;
            let centre = |p: &BBox| p[1] + p[3] / 2.0;
            // Side by side: one row, at most a few line heights apart.
            let gap = pa[0].max(pb[0]) - (pa[0] + pa[2]).min(pb[0] + pb[2]);
            let same_row = (centre(&pa) - centre(&pb)).abs() <= h * 0.3 && gap <= ha.max(hb) * 8.0;
            if same_column || same_row {
                let (ra, rb) = (root(&mut label_group, a), root(&mut label_group, b));
                label_group[ra] = rb;
                side_by_side[rb] |= side_by_side[ra] || same_row;
            }
        }
    }
    let mut updates = Vec::new();
    for (g, &linked) in side_by_side.iter().enumerate() {
        let members: Vec<usize> = (0..single.len())
            .filter(|&m| root(&mut label_group, m) == g)
            .collect();
        // Two stacked rows are often a name above its line (a speaker
        // above dialogue) in different fonts: a column needs three.
        if members.len() < if linked { 2 } else { 3 } {
            continue;
        }
        let mut heights: Vec<f32> = members.iter().map(|&m| single[m].1[3]).collect();
        let h = median(&mut heights);
        // A chain of links may drift: members far from the group's
        // size keep their own.
        for &m in &members {
            let own = single[m].1[3];
            if (own / h).max(h / own) <= 1.25 {
                let i = single[m].0;
                blocks[i].size_group = Some(g as u32);
                updates.push((i, h));
            }
        }
    }
    // Paragraphs of the same body text: same row pitch (and left edge), a steadier measure of the font than the box heights (which
    // differ by a fifth between paragraphs of one font). Linked blocks
    // form a group, so every paragraph of it gets the same size.
    let pitch = |b: &TextBlock| {
        let mut steps: Vec<f32> = b
            .lines
            .windows(2)
            .map(|w| (w[1][1] + w[1][3] / 2.0) - (w[0][1] + w[0][3] / 2.0))
            .collect();
        (!steps.is_empty()).then(|| median(&mut steps))
    };
    let multi: Vec<(usize, f32, f32, f32)> = blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| b.line_height > 0.0)
        .filter_map(|(i, b)| Some((i, b.bbox[0], b.line_height, pitch(b)?)))
        .collect();
    let mut group: Vec<usize> = (0..multi.len()).collect();
    for a in 0..multi.len() {
        for b in 0..a {
            let ((_, ax, ah, ap), (_, bx, bh, bp)) = (multi[a], multi[b]);
            // Another column counts only with a near-identical pitch.
            let step = (ap / bp).max(bp / ap);
            let same_edge = (ax - bx).abs() <= ah.min(bh);
            if (ah / bh).max(bh / ah) <= 1.3 && step <= if same_edge { 1.1 } else { 1.04 } {
                let (from, to) = (group[a], group[b]);
                group
                    .iter_mut()
                    .filter(|g| **g == from)
                    .for_each(|g| *g = to);
            }
        }
    }
    for g in 0..multi.len() {
        let members: Vec<usize> = (0..multi.len()).filter(|&m| group[m] == g).collect();
        if members.len() >= 2 {
            let mut heights: Vec<f32> = members.iter().map(|&m| multi[m].2).collect();
            let h = median(&mut heights);
            updates.extend(members.iter().map(|&m| (multi[m].0, h)));
        }
    }
    for (i, h) in updates {
        blocks[i].line_height = h;
    }
}

/// A row that reads like a list item or menu entry: short (under 12
/// line heights wide) and starting with a capital letter. Wrapped
/// paragraph rows are long, so they never match.
fn is_list_row(text: &str, b: &BBox, h: f32) -> bool {
    b[2] < h * 12.0
        && text
            .trim_start()
            .chars()
            .next()
            .is_some_and(|c| c.is_uppercase())
}

/// A line that opens a list item: a bullet, or a number such as `1.` /
/// `2)`. It never continues the line above.
fn starts_list_item(text: &str) -> bool {
    let t = text.trim_start();
    let Some(first) = t.chars().next() else {
        return false;
    };
    if "•●○◦▪■□◆◇‣⁃・※★☆►▶*".contains(first) {
        return true;
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    let mut rest = t.chars().skip(digits);
    (1..=2).contains(&digits)
        && matches!(rest.next(), Some('.' | ')'))
        && rest.next().is_some_and(char::is_whitespace)
}

/// Width (px) the first word of a line takes, with the space after it,
/// estimated from the line's average character width. Text without
/// spaces (CJK) breaks at any character, so the word ends there.
fn first_word_width(text: &str, b: &BBox) -> f32 {
    let t = text.trim();
    let total = t.chars().count().max(1);
    let word = t
        .chars()
        .take_while(|c| !c.is_whitespace() && !is_cjk(*c))
        .count()
        + 1;
    b[2] * word.min(total) as f32 / total as f32
}

/// The sentence of `prev` visibly continues on `next`: `prev` does not
/// end a sentence and `next` starts in lower case (text with spaces),
/// or `prev` is a long line without a sentence end (CJK).
fn runs_on(prev: &str, next: &str, prev_box: &BBox, h: f32) -> bool {
    let Some(last) = prev.trim_end().chars().next_back() else {
        return false;
    };
    if ".!?:;。！？：…」』）)".contains(last) {
        return false;
    }
    match next.trim_start().chars().next() {
        Some(c) if is_cjk(c) => is_cjk(last) && prev_box[2] >= h * 8.0,
        Some(c) => c.is_lowercase(),
        None => false,
    }
}

/// Merge line rects (in reading order) into text rows: a rect that
/// overlaps the previous row vertically by at least half of the smaller
/// height is part of that row.
pub fn merge_rows<I: IntoIterator<Item = BBox>>(lines: I) -> Vec<BBox> {
    let mut rows: Vec<BBox> = Vec::new();
    for b in lines {
        if let Some(last) = rows.last_mut() {
            let overlap = bottom(last).min(bottom(&b)) - last[1].max(b[1]);
            if overlap >= 0.5 * last[3].min(b[3]) {
                *last = union(last, &b);
                continue;
            }
        }
        rows.push(b);
    }
    rows
}

/// True for scripts written without spaces between words.
pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x303F   // CJK punctuation
        | 0x3040..=0x30FF // Hiragana + Katakana
        | 0x3400..=0x4DBF // CJK Ext A
        | 0x4E00..=0x9FFF // CJK Unified
        | 0xF900..=0xFAFF // CJK compatibility
        | 0xFF00..=0xFFEF // Full-width forms
        | 0x0E00..=0x0E7F // Thai
    )
}

/// Join wrapped lines into running text.
///
/// - `"inter-" + "national"` → `"international"` (soft hyphen at a wrap)
/// - CJK on either side of the break → no separator
/// - otherwise a single space
pub fn unwrap_lines<'a, I: IntoIterator<Item = &'a str>>(lines: I) -> String {
    let mut out = String::new();
    for raw in lines {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(line);
            continue;
        }
        let prev = out.chars().last().unwrap_or(' ');
        let next = line.chars().next().unwrap_or(' ');
        let before_prev = out.chars().rev().nth(1).unwrap_or(' ');
        if prev == '-' && before_prev.is_alphabetic() && next.is_lowercase() {
            out.pop();
        } else if !(is_cjk(prev) || is_cjk(next)) {
            out.push(' ');
        }
        out.push_str(line);
    }
    out
}

/// Separator used when several blocks are translated in one request.
/// A blank line is preserved by the built-in translator and does not
/// need a special prompt.
pub const BLOCK_SEPARATOR: &str = "\n\n";

/// Join block texts for a single translation request.
pub fn join_blocks(blocks: &[TextBlock]) -> String {
    blocks
        .iter()
        .map(|b| b.text.as_str())
        .collect::<Vec<_>>()
        .join(BLOCK_SEPARATOR)
}

/// Split a translation of [`join_blocks`] output back into per-block
/// strings. Returns `None` when the paragraph count does not match, so
/// the caller can fall back to translating blocks one by one.
pub fn split_translation(translated: &str, expected: usize) -> Option<Vec<String>> {
    if expected == 0 {
        return Some(vec![]);
    }
    if expected == 1 {
        let t = translated.trim();
        return Some(vec![t.to_string()]);
    }
    let parts: Vec<String> = split_paragraphs(translated);
    if parts.len() == expected {
        return Some(parts);
    }
    // Some LLMs single-space the paragraphs. If the line count matches
    // exactly, accept that too.
    let lines: Vec<String> = translated
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() == expected {
        return Some(lines);
    }
    None
}

fn split_paragraphs(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    for line in s.lines() {
        if line.trim().is_empty() {
            if !cur.is_empty() {
                parts.push(cur.join("\n").trim().to_string());
                cur.clear();
            }
        } else {
            cur.push(line);
        }
    }
    if !cur.is_empty() {
        parts.push(cur.join("\n").trim().to_string());
    }
    parts
}

/// Typical stroke thickness of the text in `bbox` relative to the line
/// height, used to tell bold from regular text. Each pixel gets an ink
/// coverage between the two estimated luminances (0 = background,
/// 1 = text colour), and every horizontal crossing of a stroke counts
/// its summed coverage as its width: most crossings cut vertical stems,
/// whose width is the stroke weight. Summing the coverage keeps the
/// sub-pixel width that anti-aliasing spreads over the edge pixels;
/// counting whole pixels made a 1.4 px stroke and a 2 px one look the
/// same on small text. `None` when there is too little ink to judge.
pub fn stroke_ratio(
    img: &RgbaImage,
    bbox: BBox,
    colors: BlockColors,
    line_height: f32,
) -> Option<f32> {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let x0 = (bbox[0].floor() as i64).clamp(0, iw);
    let y0 = (bbox[1].floor() as i64).clamp(0, ih);
    let x1 = ((bbox[0] + bbox[2]).ceil() as i64).clamp(0, iw);
    let y1 = ((bbox[1] + bbox[3]).ceil() as i64).clamp(0, ih);
    let bg = luma(colors.background);
    let fg = luma(colors.foreground);
    if line_height < 6.0 || (bg - fg).abs() < 40.0 || x1 <= x0 || y1 <= y0 {
        return None;
    }
    // Sample at most ~200 rows.
    let step = (((y1 - y0) / 200).max(1)) as usize;
    let mut widths: Vec<f32> = Vec::new();
    for y in (y0..y1).step_by(step) {
        // Coverage summed over the current crossing, and its peak: a
        // crossing that never reaches 60 % is a faint fringe (glow,
        // shadow, anti-aliasing of a stroke ending above or below).
        let (mut sum, mut peak) = (0.0f32, 0.0f32);
        for x in x0..=x1 {
            let cover = if x < x1 {
                let p = img.get_pixel(x as u32, y as u32).0;
                ((luma([p[0], p[1], p[2]]) - bg) / (fg - bg)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if cover > 0.2 {
                sum += cover;
                peak = peak.max(cover);
            } else if sum > 0.0 {
                if peak > 0.6 {
                    widths.push(sum);
                }
                (sum, peak) = (0.0, 0.0);
            }
        }
    }
    if widths.len() < 20 {
        return None;
    }
    widths.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(widths[widths.len() / 2] / line_height)
}

/// Whether the text in a block looks bold, from [`stroke_ratio`].
/// CJK glyphs have thinner strokes relative to their height than Latin
/// ones, so each script gets its own threshold (calibrated on rendered
/// regular / bold samples at 11–32 px, 1x and 2x scale, light and dark
/// backgrounds, proportional and monospaced fonts, measured against the
/// OCR row height).
pub fn looks_bold(text: &str, stroke_ratio: Option<f32>) -> bool {
    let Some(r) = stroke_ratio else {
        return false;
    };
    let (mut cjk, mut other) = (0usize, 0usize);
    for c in text.chars().filter(|c| c.is_alphanumeric()) {
        if is_cjk(c) {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    let threshold = if cjk >= other { 0.121 } else { 0.14 };
    r >= threshold
}

/// Background / foreground colour estimate for one block.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct BlockColors {
    pub background: [u8; 3],
    pub foreground: [u8; 3],
}

fn luma(p: [u8; 3]) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

/// Estimate the background (border ring median) and text colour
/// (pixels inside the box that contrast most with the background).
///
/// Falls back to white-on-black / black-on-white based on background
/// luminance when the box has no contrasting pixels.
pub fn estimate_colors(img: &RgbaImage, bbox: BBox) -> BlockColors {
    estimate_colors_in(img, bbox, None)
}

/// [`estimate_colors`] inside `limit` (a table cell): the ring around the
/// text stays off the cell's rules.
pub fn estimate_colors_in(img: &RgbaImage, bbox: BBox, limit: Option<BBox>) -> BlockColors {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    if iw == 0 || ih == 0 {
        return BlockColors {
            background: [255, 255, 255],
            foreground: [0, 0, 0],
        };
    }
    let pad = 3i64;
    let x0 = (bbox[0].floor() as i64 - pad).clamp(0, iw - 1);
    let y0 = (bbox[1].floor() as i64 - pad).clamp(0, ih - 1);
    let x1 = ((bbox[0] + bbox[2]).ceil() as i64 + pad).clamp(0, iw - 1);
    let y1 = ((bbox[1] + bbox[3]).ceil() as i64 + pad).clamp(0, ih - 1);
    let (x0, y0, x1, y1) = match limit {
        Some([lx, ly, lw, lh]) if lw >= 1.0 && lh >= 1.0 => (
            x0.max(lx.ceil() as i64),
            y0.max(ly.ceil() as i64),
            x1.min((lx + lw).floor() as i64 - 1)
                .max(x0.max(lx.ceil() as i64)),
            y1.min((ly + lh).floor() as i64 - 1)
                .max(y0.max(ly.ceil() as i64)),
        ),
        _ => (x0, y0, x1, y1),
    };

    let px = |x: i64, y: i64| {
        let p = img.get_pixel(x as u32, y as u32).0;
        [p[0], p[1], p[2]]
    };

    // Ring: the outer 2 px of the padded box.
    let mut ring: Vec<[u8; 3]> = Vec::new();
    for x in x0..=x1 {
        for d in 0..2 {
            ring.push(px(x, (y0 + d).min(y1)));
            ring.push(px(x, (y1 - d).max(y0)));
        }
    }
    for y in y0..=y1 {
        for d in 0..2 {
            ring.push(px((x0 + d).min(x1), y));
            ring.push(px((x1 - d).max(x0), y));
        }
    }
    let background = median_color(&mut ring);
    let bg_l = luma(background);

    // Inside: collect pixels far from the background luminance.
    let mut far: Vec<([u8; 3], f32)> = Vec::new();
    let step = (((x1 - x0) * (y1 - y0)) as f64 / 40_000.0).sqrt().max(1.0) as usize;
    for y in (y0..=y1).step_by(step) {
        for x in (x0..=x1).step_by(step) {
            let p = px(x, y);
            let d = (luma(p) - bg_l).abs();
            if d > 48.0 {
                far.push((p, d));
            }
        }
    }
    let foreground = if far.len() < 4 {
        if bg_l > 128.0 {
            [0, 0, 0]
        } else {
            [255, 255, 255]
        }
    } else {
        // Average of the most contrasting quarter: anti-aliased edge
        // pixels would otherwise wash the colour out.
        far.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let take = (far.len() / 4).max(1);
        let mut acc = [0u32; 3];
        for (p, _) in &far[..take] {
            for c in 0..3 {
                acc[c] += p[c] as u32;
            }
        }
        [
            (acc[0] / take as u32) as u8,
            (acc[1] / take as u32) as u8,
            (acc[2] / take as u32) as u8,
        ]
    };
    BlockColors {
        background,
        foreground,
    }
}

/// Rect to read a block's colours and stroke weight from: its widest
/// row, or longest column (the whole box when the block has no rows).
pub fn sample_row(block: &TextBlock) -> BBox {
    sample_of(&block.lines, block.vertical, block.bbox)
}

/// [`sample_row`] of `rows` (`fallback` when there are none).
pub fn sample_of(rows: &[BBox], vertical: bool, fallback: BBox) -> BBox {
    let along = if vertical { 3 } else { 2 };
    rows.iter()
        .copied()
        .max_by(|a, b| {
            a[along]
                .partial_cmp(&b[along])
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(fallback)
}

/// Right edge each row of `block` may be written to. A row shorter than
/// the block usually just wrapped early, but it may also stand beside a
/// picture: the strip between the row's end and the block's right edge
/// is scanned for columns that are not background. Empty when every row
/// is free up to the block's right edge.
pub fn row_limits(img: &RgbaImage, block: &TextBlock, background: [u8; 3]) -> Vec<f32> {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let block_right = right(&block.bbox);
    // Columns of vertical text end at the block's bottom, not its right.
    if block.lines.len() < 2 || block.vertical || iw == 0 || ih == 0 {
        return vec![];
    }
    let differs = |x: i64, y: i64| {
        let p = img.get_pixel(x as u32, y as u32).0;
        (0..3).any(|c| (p[c] as i32 - background[c] as i32).abs() > 40)
    };
    let limits: Vec<f32> = block
        .lines
        .iter()
        .map(|row| {
            let h = row[3].max(1.0);
            let y0 = (row[1].floor() as i64).clamp(0, ih - 1);
            let y1 = (bottom(row).ceil() as i64).clamp(y0 + 1, ih);
            let x0 = ((right(row) + h * 0.5).ceil() as i64).clamp(0, iw);
            let x1 = (block_right.ceil() as i64).clamp(x0, iw);
            // A picture fills the columns it covers; three such columns
            // in a row rule out a stray mark.
            let mut run = 0;
            for x in x0..x1 {
                let busy = (y0..y1).filter(|&y| differs(x, y)).count() as f32;
                run = if busy >= (y1 - y0) as f32 * 0.6 {
                    run + 1
                } else {
                    0
                };
                if run == 3 {
                    return ((x - 2) as f32 - h * 0.5).max(right(row));
                }
            }
            block_right
        })
        .collect();
    if limits.iter().all(|&l| l >= block_right) {
        vec![]
    } else {
        limits
    }
}

fn median_color(v: &mut [[u8; 3]]) -> [u8; 3] {
    if v.is_empty() {
        return [255, 255, 255];
    }
    let mut out = [0u8; 3];
    for (c, slot) in out.iter_mut().enumerate() {
        let mut ch: Vec<u8> = v.iter().map(|p| p[c]).collect();
        ch.sort_unstable();
        *slot = ch[ch.len() / 2];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn line(text: &str, x: f32, y: f32, w: f32, h: f32) -> OcrLine {
        OcrLine {
            text: text.into(),
            bbox: [x, y, w, h],
            confidence: 1.0,
        }
    }

    #[test]
    fn block_keeps_its_row_rects() {
        let lines = vec![
            line("The quick brown fox", 30.0, 10.0, 180.0, 16.0),
            line("jumps over the lazy", 10.0, 30.0, 200.0, 16.0),
            line("dog.", 10.0, 50.0, 40.0, 16.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 1);
        assert_eq!(
            blocks[0].lines,
            vec![
                [30.0, 10.0, 180.0, 16.0],
                [10.0, 30.0, 200.0, 16.0],
                [10.0, 50.0, 40.0, 16.0]
            ]
        );
    }

    /// 1 列 × 2 行の表：セル（x 0〜200、y 0〜60・60〜100）。
    fn two_row_table() -> Rules {
        use crate::table_rules::Rule;
        let h = |pos: f32| Rule {
            pos,
            start: 0.0,
            end: 200.0,
            thick: 1.0,
        };
        let v = |pos: f32| Rule {
            pos,
            start: 0.0,
            end: 100.0,
            thick: 1.0,
        };
        Rules {
            horizontal: vec![h(0.0), h(60.0), h(100.0)],
            vertical: vec![v(0.0), v(200.0)],
        }
    }

    #[test]
    fn colours_in_a_cell_ignore_its_rules() {
        // 白地のセル（罫線 y = 8・29、x = 8・91）に黒い文字。
        let img = RgbaImage::from_fn(100, 40, |x, y| {
            let rule = x == 8 || x == 91 || y == 8 || y == 29;
            let text = (12..80).contains(&x) && (12..26).contains(&y) && x % 4 == 0;
            Rgba(if rule || text {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            })
        });
        let text = [11.0, 10.0, 70.0, 18.0];
        let c = estimate_colors_in(&img, text, Some([9.5, 9.5, 81.0, 19.0]));
        assert_eq!(c.background, [255, 255, 255]);
        assert_eq!(c.foreground, [0, 0, 0]);
    }

    #[test]
    fn table_rows_stay_apart_and_cell_lines_join() {
        // 上のセル：セルの右端で折返した 2 行（行末に次の語の入る余地は無い）。
        // 下のセル：罫線を挟む行。
        let lines = vec![
            line("Temperature Coefficient of", 6.0, 10.0, 150.0, 16.0),
            line("Offset (TCO)", 6.0, 30.0, 70.0, 16.0),
            line("Board Level", 6.0, 70.0, 70.0, 16.0),
        ];
        let texts = |b: Vec<TextBlock>| b.into_iter().map(|b| b.text).collect::<Vec<_>>();
        assert_eq!(
            texts(group_lines_with(&lines, &two_row_table())),
            ["Temperature Coefficient of Offset (TCO)", "Board Level"]
        );
    }

    #[test]
    fn fragments_on_one_row_merge_into_one_rect() {
        let rows = merge_rows([
            [10.0, 10.0, 50.0, 16.0],
            [70.0, 11.0, 60.0, 15.0],
            [10.0, 30.0, 40.0, 16.0],
        ]);
        assert_eq!(
            rows,
            vec![[10.0, 10.0, 120.0, 16.0], [10.0, 30.0, 40.0, 16.0]]
        );
    }

    #[test]
    fn wrapped_paragraph_becomes_one_block() {
        let lines = vec![
            line("The quick brown fox", 10.0, 10.0, 200.0, 16.0),
            line("jumps over the lazy", 10.0, 30.0, 190.0, 16.0),
            line("dog.", 10.0, 50.0, 40.0, 16.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 1);
        assert_eq!(
            blocks[0].text,
            "The quick brown fox jumps over the lazy dog."
        );
        assert_eq!(blocks[0].line_count, 3);
        assert_eq!(blocks[0].bbox, [10.0, 10.0, 200.0, 56.0]);
        assert_eq!(blocks[0].line_height, 16.0);
    }

    #[test]
    fn large_gap_splits_paragraphs() {
        let lines = vec![
            line("First paragraph.", 10.0, 10.0, 200.0, 16.0),
            line("Second paragraph.", 10.0, 60.0, 200.0, 16.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].text, "First paragraph.");
        assert_eq!(blocks[1].text, "Second paragraph.");
    }

    #[test]
    fn paragraph_break_is_detected_from_line_spacing() {
        // Tall boxes (PP-OCR style) make the absolute gap rule too loose;
        // the jump from ~0 px line spacing to 11 px must still split.
        let lines = vec![
            line("first line of para one", 20.0, 63.0, 730.0, 21.0),
            line("second line of para one", 20.0, 83.0, 460.0, 24.0),
            line("para two", 22.0, 118.0, 738.0, 21.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[1].text, "para two");
    }

    #[test]
    fn wide_paragraph_does_not_swallow_a_right_column() {
        let lines = vec![
            line("wide paragraph spanning the page", 20.0, 100.0, 740.0, 20.0),
            line("left column", 30.0, 125.0, 340.0, 18.0),
            line("right column", 420.0, 120.0, 340.0, 18.0),
        ];
        let blocks = group_lines(&lines);
        let right = blocks.iter().find(|b| b.text.contains("right")).unwrap();
        assert_eq!(right.text, "right column");
    }

    #[test]
    fn heading_is_separate_from_body() {
        let lines = vec![
            line("Big Heading", 10.0, 10.0, 300.0, 40.0),
            line("body text right below", 10.0, 55.0, 280.0, 14.0),
        ];
        assert_eq!(group_lines(&lines).len(), 2);
    }

    #[test]
    fn ocr_height_jitter_keeps_a_paragraph_together() {
        // PP-OCR boxes of one paragraph (english0001 fixture): the middle
        // row is 1.22× taller than the first.
        let lines = vec![
            line("Please call Stella. Ask her", 19.7, 97.4, 837.7, 16.7),
            line("cheese, and maybe a snack", 12.9, 125.1, 859.1, 20.5),
            line("these things into three red bags", 13.8, 154.6, 584.7, 16.7),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].lines.len(), 3);
    }

    #[test]
    fn menu_entries_stay_separate() {
        // Sidebar of the screen_fhd fixture.
        let lines = vec![
            line("Main page", 12.0, 52.0, 71.0, 21.0),
            line("Contents", 13.0, 80.0, 62.0, 19.0),
            line("Current events", 14.0, 108.0, 98.0, 20.0),
        ];
        assert_eq!(group_lines(&lines).len(), 3);
    }

    #[test]
    fn menu_entries_share_one_font_size() {
        let lines = vec![
            line("Main page", 12.0, 52.0, 71.0, 21.0),
            line("Contents", 13.0, 80.0, 62.0, 19.0),
            line("Random article", 14.0, 108.0, 98.0, 17.0),
            line("Heading elsewhere", 300.0, 108.0, 200.0, 30.0),
        ];
        let blocks = group_lines(&lines);
        let h: Vec<f32> = blocks.iter().map(|b| b.line_height).collect();
        assert_eq!(h, vec![19.0, 19.0, 19.0, 30.0]);
    }

    #[test]
    fn labels_in_one_row_or_linked_columns_share_one_size() {
        // PP-OCR boxes of a game menu, every label set at 20 px (tabs
        // at 17 px): a row of tabs, a command column and a status
        // column whose rows line up with the commands.
        let lines = vec![
            line("Party", 35.0, 6.0, 52.0, 26.0),
            line("Equip", 116.0, 6.0, 55.0, 24.0),
            line("Quests", 201.0, 7.0, 64.0, 22.0),
            line("Map", 293.0, 6.0, 45.0, 24.0),
            line("Options", 367.0, 7.0, 72.0, 22.0),
            line("Items", 45.0, 80.0, 61.0, 23.0),
            line("Strength", 282.0, 79.0, 89.0, 24.0),
            line("Skills", 44.0, 117.0, 57.0, 24.0),
            line("Agility", 281.0, 114.0, 66.0, 28.0),
            line("Magic", 280.0, 149.0, 65.0, 28.0),
            line("Equipment", 46.0, 157.0, 112.0, 23.0),
            line("Luck", 282.0, 185.0, 54.0, 26.0),
            line("Status", 44.0, 194.0, 69.0, 23.0),
            line("Defense", 283.0, 223.0, 86.0, 24.0),
            line("Formation", 45.0, 233.0, 104.0, 21.0),
            line("Spirit", 280.0, 257.0, 61.0, 27.0),
            line("Weight", 281.0, 293.0, 76.0, 27.0),
        ];
        let blocks = group_lines(&lines);
        let of = |t: &str| blocks.iter().find(|b| b.text == t).unwrap();
        let tabs: Vec<&TextBlock> = ["Party", "Equip", "Quests", "Map", "Options"]
            .iter()
            .map(|t| of(t))
            .collect();
        assert!(tabs.iter().all(|b| b.line_height == tabs[0].line_height));
        assert!(tabs
            .iter()
            .all(|b| b.size_group.is_some() && b.size_group == tabs[0].size_group));
        // The tabs above the menu are another set of labels.
        assert_ne!(of("Party").size_group, of("Items").size_group);
        // The two columns are linked through their rows.
        let items = of("Items");
        for t in [
            "Strength",
            "Skills",
            "Agility",
            "Equipment",
            "Defense",
            "Formation",
            "Weight",
        ] {
            assert_eq!(of(t).line_height, items.line_height, "{t}");
            assert_eq!(of(t).size_group, items.size_group, "{t}");
        }
    }

    #[test]
    fn a_speaker_name_above_one_line_of_dialogue_keeps_its_size() {
        let lines = vec![
            line("Mira", 40.0, 120.0, 38.0, 15.0),
            line("We should rest here tonight.", 40.0, 140.0, 300.0, 18.0),
        ];
        let blocks = group_lines(&lines);
        assert!(blocks.iter().all(|b| b.size_group.is_none()));
        assert_eq!(blocks[0].line_height, 15.0);
    }

    #[test]
    fn a_heading_beside_a_label_is_not_grouped_with_it() {
        let lines = vec![
            line("Inventory", 10.0, 10.0, 160.0, 34.0),
            line("Sort", 200.0, 18.0, 40.0, 20.0),
        ];
        let blocks = group_lines(&lines);
        assert!(blocks.iter().all(|b| b.size_group.is_none()));
        assert_eq!(blocks[0].line_height, 34.0);
    }

    #[test]
    fn short_wrapped_rows_still_join() {
        let lines = vec![
            line("The quick brown", 10.0, 10.0, 120.0, 16.0),
            line("fox jumps", 10.0, 30.0, 80.0, 16.0),
        ];
        assert_eq!(group_lines(&lines).len(), 1);
    }

    // Lines below are PP-OCR output for rendered pages (text, x, y, w, h).

    #[test]
    fn ragged_line_before_a_short_last_line_stays_in_its_paragraph() {
        // Text beside a picture; the fourth row ends 34 px short of the
        // widest one, which used to cut "fall." off.
        let lines = vec![
            line("If the universe were infinite, unchanging and filled", 36.0, 111.0, 440.0, 19.0),
            line("evenly with stars, every line of sight would eventually", 36.0, 141.0, 464.0, 17.0),
            line("end on the surface of a star. The whole sky should then", 36.0, 168.0, 475.0, 15.0),
            line("glow as brightly as the Sun, and night would never", 37.0, 194.0, 440.0, 17.0),
            line("fall.", 34.0, 219.0, 36.0, 19.0),
            line("This puzzle is known as Olbers' paradox, after the", 38.0, 266.0, 430.0, 15.0),
            line("German astronomer who described it in 1823. For", 37.0, 292.0, 432.0, 15.0),
            line("more than a century nobody could say with confidence why the sky between the stars is", 36.0, 318.0, 760.0, 19.0),
            line("black.", 34.0, 344.0, 54.0, 19.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].lines.len(), 5);
        assert!(blocks[0].text.ends_with("never fall."));
        assert_eq!(blocks[1].lines.len(), 4);
        // Same body text: one font size for both paragraphs.
        assert_eq!(blocks[0].line_height, blocks[1].line_height);
    }

    #[test]
    fn double_spaced_paragraphs_keep_their_lines_together() {
        // line-height 2.0 at 150 %: the gap between rows is about one
        // line height, which used to make every row its own block.
        let lines = vec![
            line(
                "Before you install the application, make sure that your computer",
                46.0,
                108.0,
                777.0,
                28.0,
            ),
            line(
                "meets the minimum requirements listed below.",
                46.0,
                157.0,
                565.0,
                26.0,
            ),
            line(
                "Download the installer from the release page and run it. The",
                47.0,
                238.0,
                725.0,
                24.0,
            ),
            line("setup takes about two minutes.", 47.0, 288.0, 376.0, 22.0),
            line(
                "When the installation has finished, open the settings window",
                47.0,
                367.0,
                728.0,
                24.0,
            ),
            line(
                "and choose the language you want to read in. You can change",
                47.0,
                416.0,
                744.0,
                26.0,
            ),
            line(
                "this choice at any time without restarting.",
                46.0,
                464.0,
                502.0,
                26.0,
            ),
        ];
        let rows: Vec<usize> = group_lines(&lines).iter().map(|b| b.lines.len()).collect();
        assert_eq!(rows, vec![2, 2, 3]);
    }

    #[test]
    fn double_spaced_single_sentences_stay_apart() {
        let lines = vec![
            line(
                "Download the installer from the release page.",
                47.0,
                238.0,
                525.0,
                24.0,
            ),
            line(
                "Run the setup and wait for it to finish.",
                47.0,
                288.0,
                476.0,
                22.0,
            ),
        ];
        assert_eq!(group_lines(&lines).len(), 2);
    }

    #[test]
    fn heading_or_speaker_name_above_wider_text_is_its_own_block() {
        let lines = vec![
            line("What astronomers measure today", 37.0, 491.0, 401.0, 20.0),
            line("Modern instruments record a faint glow coming from every direction. It is the cooled", 37.0, 527.0, 734.0, 17.0),
            line("remnant of the hot early universe, and it peaks at microwave wavelengths rather than", 37.0, 555.0, 743.0, 17.0),
            line("in visible light.", 36.0, 583.0, 126.0, 16.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].text, "What astronomers measure today");
        assert_eq!(blocks[1].lines.len(), 3);

        let lines = vec![
            line("Old Fisherman", 43.0, 36.0, 125.0, 16.0),
            line(
                "You came all the way from the capital? Then you must have seen the",
                44.0,
                66.0,
                623.0,
                18.0,
            ),
            line(
                "lighthouse on the cliff. Nobody has lit it since the storm took my",
                45.0,
                97.0,
                578.0,
                20.0,
            ),
            line(
                "brother, and the boats no longer dare to enter the bay after dark.",
                43.0,
                130.0,
                591.0,
                18.0,
            ),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].text, "Old Fisherman");
        assert_eq!(blocks[1].lines.len(), 3);
    }

    #[test]
    fn bullet_items_are_separate_blocks() {
        let lines = vec![
            line(
                "• The glow has a temperature of about 2.7 kelvin.",
                58.0,
                625.0,
                432.0,
                19.0,
            ),
            line(
                "• It is the same in every direction to one part in 100,000.",
                59.0,
                659.0,
                495.0,
                19.0,
            ),
            line(
                "• Tiny variations in it later grew into galaxies.",
                58.0,
                692.0,
                400.0,
                19.0,
            ),
        ];
        assert_eq!(group_lines(&lines).len(), 3);
        // A wrapped item keeps its second row.
        let lines = vec![
            line(
                "1. Open the settings window and choose the",
                20.0,
                10.0,
                380.0,
                18.0,
            ),
            line("language you want to read in.", 38.0, 34.0, 260.0, 18.0),
            line("2. Restart the application.", 20.0, 58.0, 240.0, 18.0),
        ];
        let rows: Vec<usize> = group_lines(&lines).iter().map(|b| b.lines.len()).collect();
        assert_eq!(rows, vec![2, 1]);
    }

    #[test]
    fn short_lines_above_a_wide_paragraph_stay_apart() {
        // english0001 fixture: two caption rows, then the body text.
        let lines = vec![
            line("The Speech Accent Archive (SAA) により使われている文。", 10.0, 41.0, 384.0, 18.0),
            line("出典：SAA本文ページ（ページ最下部に本文あり）", 11.0, 70.0, 339.0, 17.0),
            line("Please call Stella. Ask her to bring these things with her from the store: Six spoons of fresh snow peas, five thick", 20.0, 97.0, 838.0, 17.0),
            line("cheese, and maybe a snack for her brother Bob. We also need a small plastic snake and a big toy frog for the kids. She", 13.0, 125.0, 859.0, 20.0),
        ];
        let blocks = group_lines(&lines);
        assert!(blocks
            .last()
            .unwrap()
            .text
            .starts_with("Please call Stella."));
        assert_eq!(blocks.last().unwrap().lines.len(), 2);
    }

    #[test]
    fn rows_beside_a_picture_end_at_the_picture() {
        // White page, picture at x = 300..400 beside the first two rows.
        let mut img = RgbaImage::from_pixel(400, 100, Rgba([255, 255, 255, 255]));
        for y in 0..50 {
            for x in 300..400 {
                img.put_pixel(x, y, Rgba([200, 80, 60, 255]));
            }
        }
        let lines = vec![
            line("first row beside the picture and", 10.0, 10.0, 270.0, 16.0),
            line("the second row beside it, then", 10.0, 30.0, 250.0, 16.0),
            line(
                "a row that runs below the picture to the edge",
                10.0,
                54.0,
                380.0,
                16.0,
            ),
            line("and a short one.", 10.0, 76.0, 120.0, 16.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 1);
        let limits = row_limits(&img, &blocks[0], [255, 255, 255]);
        assert_eq!(limits.len(), 4);
        assert!((285.0..300.0).contains(&limits[0]), "{limits:?}");
        assert_eq!(limits[0], limits[1]);
        assert_eq!(&limits[2..], &[390.0, 390.0]);
        // Colours come from a text row, not from the box with the picture.
        assert_eq!(sample_row(&blocks[0]), [10.0, 54.0, 380.0, 16.0]);
    }

    #[test]
    fn ragged_rows_without_a_picture_have_no_limits() {
        let img = RgbaImage::from_pixel(400, 100, Rgba([255, 255, 255, 255]));
        let lines = vec![
            line("first row of the paragraph", 10.0, 10.0, 270.0, 16.0),
            line(
                "a row that runs to the right edge of it",
                10.0,
                30.0,
                380.0,
                16.0,
            ),
            line("and a short one.", 10.0, 50.0, 120.0, 16.0),
        ];
        let blocks = group_lines(&lines);
        assert!(row_limits(&img, &blocks[0], [255, 255, 255]).is_empty());
    }

    #[test]
    fn note_in_another_script_below_a_short_last_line_stays_apart() {
        // english0004 fixture: an English paragraph, then a Japanese
        // note that starts with an ASCII bracket.
        let lines = vec![
            line(
                "reading, which cause them to turn immediately to whichever sections",
                29.0,
                189.0,
                560.0,
                15.0,
            ),
            line(
                "interest them, and to ignore the rest. Thus, most of the paper remains",
                28.0,
                208.0,
                571.0,
                17.0,
            ),
            line(
                "unread, yet you still have to buy all of it.",
                29.0,
                227.0,
                326.0,
                15.0,
            ),
            line("(某大学入試過去問題から抜粋)", 39.0, 248.0, 218.0, 13.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[1].text, "(某大学入試過去問題から抜粋)");
    }

    #[test]
    fn columns_stay_apart() {
        let lines = vec![
            line("left col one", 10.0, 10.0, 150.0, 16.0),
            line("right col one", 400.0, 10.0, 150.0, 16.0),
            line("left col two", 10.0, 30.0, 150.0, 16.0),
            line("right col two", 400.0, 30.0, 150.0, 16.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 2);
        let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
        assert!(texts.contains(&"left col one left col two"));
        assert!(texts.contains(&"right col one right col two"));
    }

    #[test]
    fn a_centred_title_and_its_authors_stay_apart_by_font_size() {
        // OCR の枠の高さは同程度（24・22）、文字サイズは 1.4 倍差。
        let lines = vec![
            line(
                "Mixed Reality: A model of Mixed Interaction",
                200.0,
                140.0,
                680.0,
                24.0,
            ),
            line(
                "Céline Coutrix and Laurence Nigay",
                370.0,
                186.0,
                330.0,
                22.0,
            ),
        ];
        let unsized_count = group_lines_sized(&lines, &Rules::default(), &[]).len();
        let sizes = [(lines[0].bbox, 31.0), (lines[1].bbox, 22.0)];
        let apart = group_lines_sized(&lines, &Rules::default(), &sizes);
        assert_eq!(apart.len(), 2);
        // 同じ大きさの中央揃えの行は 1 段落のまま。
        let same = [(lines[0].bbox, 23.0), (lines[1].bbox, 22.0)];
        assert_eq!(
            group_lines_sized(&lines, &Rules::default(), &same).len(),
            unsized_count
        );
    }

    #[test]
    fn lines_without_geometry_fall_back_to_single_block() {
        let lines = vec![line("a", 0.0, 0.0, 0.0, 0.0), line("b", 0.0, 0.0, 0.0, 0.0)];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].text, "a b");
    }

    #[test]
    fn empty_lines_are_ignored() {
        assert!(group_lines(&[line("   ", 0.0, 0.0, 10.0, 10.0)]).is_empty());
    }

    #[test]
    fn unwrap_dehyphenates_and_respects_cjk() {
        assert_eq!(unwrap_lines(["inter-", "national"]), "international");
        assert_eq!(unwrap_lines(["well-", "Known"]), "well- Known");
        assert_eq!(unwrap_lines(["日本語の", "文章です"]), "日本語の文章です");
        assert_eq!(unwrap_lines(["hello", "world"]), "hello world");
        assert_eq!(unwrap_lines(["  a ", "", " b"]), "a b");
    }

    #[test]
    fn split_translation_paragraphs() {
        assert_eq!(
            split_translation("一つ目\n\n二つ目\n\n三つ目", 3).unwrap(),
            vec!["一つ目", "二つ目", "三つ目"]
        );
        // Single newline separators are accepted when the count matches.
        assert_eq!(
            split_translation("一つ目\n二つ目", 2).unwrap(),
            vec!["一つ目", "二つ目"]
        );
        // Extra whitespace around paragraphs is trimmed.
        assert_eq!(
            split_translation("\n  a \n\n\n b\n", 2).unwrap(),
            vec!["a", "b"]
        );
        assert!(split_translation("merged into one", 2).is_none());
        assert_eq!(
            split_translation("whole\n\nthing", 1).unwrap(),
            vec!["whole\n\nthing"]
        );
    }

    #[test]
    fn alignment_from_line_edges() {
        let h = 20.0;
        // Centred heading: different widths, shared centre.
        let centred = [[100.0, 0.0, 400.0, h], [175.0, 24.0, 250.0, h]];
        assert_eq!(detect_align(&centred), Align::Center);
        // Ragged-right paragraph.
        let left = [
            [10.0, 0.0, 400.0, h],
            [10.0, 24.0, 380.0, h],
            [10.0, 48.0, 120.0, h],
        ];
        assert_eq!(detect_align(&left), Align::Left);
        // Right-aligned (numbers column, RTL-ish captions).
        let right = [[100.0, 0.0, 300.0, h], [250.0, 24.0, 150.0, h]];
        assert_eq!(detect_align(&right), Align::Right);
        // Justified / single line: not observable.
        let justified = [[10.0, 0.0, 400.0, h], [10.0, 24.0, 395.0, h]];
        assert_eq!(detect_align(&justified), Align::Left);
        assert_eq!(detect_align(&[[0.0, 0.0, 10.0, h]]), Align::Left);
    }

    #[test]
    fn group_lines_reports_centred_blocks() {
        let l = |x: f32, y: f32, w: f32| OcrLine {
            text: "x".into(),
            bbox: [x, y, w, 20.0],
            confidence: 1.0,
        };
        let blocks = group_lines(&[l(100.0, 0.0, 400.0), l(175.0, 24.0, 250.0)]);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].align, Align::Center);
    }

    #[test]
    fn stroke_ratio_separates_thin_and_thick_strokes() {
        // White background, black vertical stems 2 px (regular) or 4 px
        // (bold) wide on a 20 px line.
        let stems = |w: u32| {
            let mut img = RgbaImage::from_pixel(200, 20, Rgba([255, 255, 255, 255]));
            for x0 in (10..190).step_by(12) {
                for x in x0..x0 + w {
                    for y in 2..18 {
                        img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
                    }
                }
            }
            img
        };
        let colors = BlockColors {
            background: [255, 255, 255],
            foreground: [0, 0, 0],
        };
        let bbox = [0.0, 0.0, 200.0, 20.0];
        let thin = stroke_ratio(&stems(2), bbox, colors, 20.0).unwrap();
        let thick = stroke_ratio(&stems(4), bbox, colors, 20.0).unwrap();
        assert!((thin - 0.1).abs() < 1e-6);
        assert!((thick - 0.2).abs() < 1e-6);
        assert!(!looks_bold("Hello world", Some(0.12)));
        assert!(looks_bold("Hello world", Some(0.15)));
        assert!(!looks_bold("日本語の文章", Some(0.11)));
        assert!(looks_bold("日本語の文章", Some(0.13)));
        assert!(!looks_bold("anything", None));
        // No contrast: undecidable.
        let flat = BlockColors {
            background: [128, 128, 128],
            foreground: [120, 120, 120],
        };
        assert!(stroke_ratio(&stems(2), bbox, flat, 20.0).is_none());
    }

    #[test]
    fn stroke_ratio_keeps_the_width_anti_aliasing_spreads_over_edges() {
        // Small text: 1 px stems with a 40 % grey pixel on each side are
        // 1.8 px wide, 2 px stems with the same fringe 2.8 px. Counting
        // whole ink pixels saw 1 px and 2 px only, so a slightly heavier
        // regular font crossed the bold threshold.
        let stems = |core: u32| {
            let mut img = RgbaImage::from_pixel(200, 16, Rgba([255, 255, 255, 255]));
            for x0 in (10..190).step_by(8) {
                for y in 2..14 {
                    img.put_pixel(x0, y, Rgba([153, 153, 153, 255]));
                    for x in x0 + 1..x0 + 1 + core {
                        img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
                    }
                    img.put_pixel(x0 + 1 + core, y, Rgba([153, 153, 153, 255]));
                }
            }
            img
        };
        let colors = BlockColors {
            background: [255, 255, 255],
            foreground: [0, 0, 0],
        };
        let bbox = [0.0, 0.0, 200.0, 16.0];
        let regular = stroke_ratio(&stems(1), bbox, colors, 16.0).unwrap();
        let bold = stroke_ratio(&stems(2), bbox, colors, 16.0).unwrap();
        assert!((regular * 16.0 - 1.8).abs() < 0.01, "{regular}");
        assert!((bold * 16.0 - 2.8).abs() < 0.01, "{bold}");
        assert!(!looks_bold("Health Potion", Some(regular)));
        assert!(looks_bold("Health Potion", Some(bold)));
    }

    // 縦書き: a page of a novel. Columns 22 px wide at a 38.5 px pitch,
    // read right to left; a paragraph starts one character down.
    #[test]
    fn vertical_paragraphs_follow_indents() {
        let lines = vec![
            line("第一章", 515.0, 32.0, 35.0, 105.0),
            line(
                "吾輩は猫である。名前はまだ無い。どこで生れた",
                455.0,
                54.0,
                22.0,
                440.0,
            ),
            line(
                "かとんと見当がつかぬ。何でも薄暗いじめじめし",
                416.5,
                32.0,
                22.0,
                462.0,
            ),
            line("いる。", 378.0, 32.0, 22.0, 62.0),
            line(
                "吾輩はここで始めて人間というものを見た。しか",
                339.5,
                54.0,
                22.0,
                440.0,
            ),
            line("もあとで聞くとそれは書生という", 301.0, 32.0, 22.0, 300.0),
        ];
        let blocks = group_lines(&lines);
        let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
        // Right to left: the heading, then the paragraphs in order.
        assert_eq!(
            texts,
            [
                "第一章",
                "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。何でも薄暗いじめじめしいる。",
                "吾輩はここで始めて人間というものを見た。しかもあとで聞くとそれは書生という",
            ]
        );
        assert!(blocks.iter().all(|b| b.vertical));
        let body = blocks
            .iter()
            .find(|b| b.text.starts_with("吾輩は猫"))
            .unwrap();
        assert_eq!(body.line_count, 3);
        assert_eq!(body.line_height, 22.0);
        // Columns right to left, in image coordinates.
        assert_eq!(body.lines[0], [455.0, 54.0, 22.0, 440.0]);
        assert_eq!(body.lines[2], [378.0, 32.0, 22.0, 62.0]);
        assert_eq!(body.bbox, [378.0, 32.0, 99.0, 462.0]);
    }

    // Speech balloons: columns broken by hand at phrase ends, no
    // indents. Each balloon is one block; the two stay apart.
    #[test]
    fn vertical_balloons_keep_hand_broken_columns() {
        let lines = vec![
            line("待て、", 680.0, 80.0, 21.0, 63.0),
            line("そこの旅人。", 650.0, 80.0, 21.0, 126.0),
            line("この先は", 620.0, 80.0, 21.0, 84.0),
            line("……本当に、", 430.0, 100.0, 21.0, 126.0),
            line("これで", 400.0, 100.0, 21.0, 63.0),
            line("よかったのだろう", 370.0, 100.0, 21.0, 168.0),
            line("か", 340.0, 100.0, 21.0, 21.0),
        ];
        let blocks = group_lines(&lines);
        let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "待て、そこの旅人。この先は",
                "……本当に、これでよかったのだろうか"
            ]
        );
        assert!(blocks.iter().all(|b| b.vertical));
        // The one-character column joined as a column.
        assert_eq!(blocks[1].lines.len(), 4);
    }

    // A balloon read at 2x: the `……` above the first column was not
    // detected, so that column starts lower; the last mark column of a
    // Chinese page is wider than the rest.
    #[test]
    fn vertical_columns_with_marks_stay_together() {
        let lines = vec![
            line("本当に、", 847.7, 214.1, 36.7, 125.8),
            line("これで", 782.5, 124.6, 44.6, 126.8),
            line("よかったのだろうか。", 721.0, 124.0, 49.0, 400.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 1, "{blocks:?}");
        let lines = vec![
            line("乃重修岳阳楼，增其旧制，刻唐贤", 303.0, 61.0, 42.0, 716.0),
            line("今人诗赋于其上，属予作文以记", 218.0, 62.0, 41.0, 667.0),
            line("之。", 123.0, 55.0, 54.0, 109.0),
        ];
        assert_eq!(group_lines(&lines).len(), 1);
    }

    // A horizontal heading over vertical columns: two blocks, each in
    // its own direction.
    #[test]
    fn horizontal_and_vertical_text_stay_apart() {
        let lines = vec![
            line("文化欄　今週の一冊", 30.0, 20.0, 240.0, 28.0),
            line("秋の夜長に読みたい一冊として、", 580.0, 90.0, 20.0, 300.0),
            line("古典の名作を紹介する。", 544.0, 90.0, 20.0, 220.0),
        ];
        let blocks = group_lines(&lines);
        assert_eq!(blocks.len(), 2);
        assert!(!blocks[0].vertical);
        assert_eq!(blocks[0].text, "文化欄　今週の一冊");
        assert!(blocks[1].vertical);
        assert_eq!(
            blocks[1].text,
            "秋の夜長に読みたい一冊として、古典の名作を紹介する。"
        );
        assert_eq!(blocks[1].line_height, 20.0);
    }

    // A square label of one character stays horizontal when no column
    // stands beside it.
    #[test]
    fn a_lone_square_label_is_not_a_column() {
        let blocks = group_lines(&[line("決", 10.0, 10.0, 20.0, 20.0)]);
        assert!(!blocks[0].vertical);
        // A narrow digit or a Latin word set tall is no column either.
        let blocks = group_lines(&[
            line("1", 10.0, 10.0, 8.0, 20.0),
            line("ill", 100.0, 10.0, 12.0, 20.0),
        ]);
        assert!(blocks.iter().all(|b| !b.vertical && b.line_height == 20.0));
    }

    // Two balloons side by side and one below: right to left in the
    // upper band, then the lower one.
    #[test]
    fn vertical_blocks_read_right_to_left_by_band() {
        let lines = vec![
            line("左の吹出し", 100.0, 40.0, 20.0, 100.0),
            line("右の吹出し", 300.0, 60.0, 20.0, 100.0),
            line("下の吹出し", 200.0, 300.0, 20.0, 100.0),
        ];
        let texts: Vec<String> = group_lines(&lines).into_iter().map(|b| b.text).collect();
        assert_eq!(texts, ["右の吹出し", "左の吹出し", "下の吹出し"]);
    }

    #[test]
    fn join_blocks_uses_blank_line() {
        let b = |t: &str| TextBlock {
            text: t.into(),
            bbox: [0.0; 4],
            line_height: 0.0,
            line_count: 1,
            align: Align::Left,
            lines: vec![],
            size_group: None,
            vertical: false,
        };
        assert_eq!(join_blocks(&[b("a"), b("b")]), "a\n\nb");
    }

    #[test]
    fn colors_dark_text_on_light_background() {
        let mut img = RgbaImage::from_pixel(100, 40, Rgba([250, 248, 240, 255]));
        for x in 20..80 {
            for y in 15..25 {
                img.put_pixel(x, y, Rgba([20, 30, 40, 255]));
            }
        }
        let c = estimate_colors(&img, [15.0, 10.0, 70.0, 20.0]);
        assert_eq!(c.background, [250, 248, 240]);
        assert_eq!(c.foreground, [20, 30, 40]);
    }

    #[test]
    fn colors_light_text_on_dark_background() {
        let mut img = RgbaImage::from_pixel(100, 40, Rgba([10, 10, 10, 255]));
        for x in 20..80 {
            for y in 15..25 {
                img.put_pixel(x, y, Rgba([230, 230, 230, 255]));
            }
        }
        let c = estimate_colors(&img, [15.0, 10.0, 70.0, 20.0]);
        assert_eq!(c.background, [10, 10, 10]);
        assert_eq!(c.foreground, [230, 230, 230]);
    }

    #[test]
    fn colors_without_contrast_pick_readable_default() {
        let img = RgbaImage::from_pixel(50, 50, Rgba([30, 30, 30, 255]));
        let c = estimate_colors(&img, [10.0, 10.0, 20.0, 20.0]);
        assert_eq!(c.foreground, [255, 255, 255]);
    }

    #[test]
    fn colors_bbox_outside_image_does_not_panic() {
        let img = RgbaImage::from_pixel(10, 10, Rgba([200, 200, 200, 255]));
        let _ = estimate_colors(&img, [50.0, 50.0, 20.0, 20.0]);
        let _ = estimate_colors(&img, [-5.0, -5.0, 3.0, 3.0]);
    }
}
