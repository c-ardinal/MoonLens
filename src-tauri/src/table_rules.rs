//! 表の罫線の検出（描画画像の輝度から、純粋関数）。
//!
//! 罫線：周囲より明確に濃淡の異なる細線（太さ [`MAX_THICK`] 画素以下）の連続。
//! 用途：OCR の行の罫線位置での分割（セル間の連結の防止）、段落の罫線越しの連結の禁止、
//! セル（四辺を罫線で囲まれた矩形）への訳文の収容。

/// 罫線の太さの上限（画素）。
pub const MAX_THICK: usize = 3;
/// 罫線の画素の判定：両側の背景との輝度差の下限。
const CONTRAST: i16 = 40;
/// 横罫線の長さの下限（画素）。
const MIN_H_LEN: usize = 40;
/// 縦罫線の長さの下限（画素）。
const MIN_V_LEN: usize = 12;
/// 線の途切れの許容（画素、破線・アンチエイリアスの欠落）。
const MAX_BREAK: usize = 2;

/// 1 本の罫線。`pos`：線の中心（横罫線は y、縦罫線は x）、`start`〜`end`：線の範囲。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    pub pos: f32,
    pub start: f32,
    pub end: f32,
    pub thick: f32,
}

/// 画像内の罫線。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rules {
    pub horizontal: Vec<Rule>,
    pub vertical: Vec<Rule>,
}

/// 輝度画像（`w`×`h`、行優先）。
pub struct Luma<'a> {
    pub w: usize,
    pub h: usize,
    pub px: &'a [u8],
}

/// RGB(A) 画素列からの輝度の算出。`channels`：3 または 4。
pub fn luma_of(raw: &[u8], channels: usize) -> Vec<u8> {
    raw.chunks_exact(channels)
        .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
        .collect()
}

impl Rules {
    pub fn is_empty(&self) -> bool {
        self.horizontal.is_empty() && self.vertical.is_empty()
    }

    /// RGB(A) 画素列（`w`×`h`、`channels`：3 または 4）の罫線の検出。
    pub fn of_pixels(w: u32, h: u32, raw: &[u8], channels: usize) -> Self {
        let px = luma_of(raw, channels);
        Self::detect(&Luma {
            w: w as usize,
            h: h as usize,
            px: &px,
        })
    }

    /// 画像の罫線の検出。
    pub fn detect(img: &Luma) -> Self {
        if img.w < 8 || img.h < 8 || img.px.len() < img.w * img.h {
            return Self::default();
        }
        let (w, h, px) = (img.w, img.h, img.px);
        // 線の画素：両側（`k` 画素離れた位置）が同程度の輝度で、中央と明確に相違。
        let thin = |c: u8, a: u8, b: u8| {
            let (c, a, b) = (c as i16, a as i16, b as i16);
            (c - a).abs() > CONTRAST && (c - b).abs() > CONTRAST && (a - b).abs() <= CONTRAST
        };
        let reach = MAX_THICK + 1;
        let mut across = vec![false; w * h]; // 横罫線の画素
        let mut down = vec![false; w * h]; // 縦罫線の画素
        for y in 0..h {
            let row = &px[y * w..(y + 1) * w];
            for k in 2..=reach {
                if y >= k && y + k < h {
                    let (up, below) = (
                        &px[(y - k) * w..(y - k + 1) * w],
                        &px[(y + k) * w..(y + k + 1) * w],
                    );
                    let out = &mut across[y * w..(y + 1) * w];
                    for x in 0..w {
                        out[x] |= thin(row[x], up[x], below[x]);
                    }
                }
                if w > 2 * k {
                    let out = &mut down[y * w..(y + 1) * w];
                    for x in k..w - k {
                        out[x] |= thin(row[x], row[x - k], row[x + k]);
                    }
                }
            }
        }
        let horizontal = merge(runs(h, w, MIN_H_LEN, |i, j| across[i * w + j]));
        let vertical = merge(columns(w, h, MIN_V_LEN, &down));
        Self {
            horizontal,
            vertical,
        }
    }

    /// `[x, y, w, h]` の行を高さ方向へ貫通する縦罫線（行の上端・下端の外側まで延長）の位置。
    /// 左から右の順。行の両端付近の罫線は対象外。
    pub fn crossing(&self, b: [f32; 4]) -> Vec<&Rule> {
        let [x, y, w, h] = b;
        let reach = (h * 0.1).max(1.0);
        let edge = (h * 0.2).max(2.0);
        let mut out: Vec<&Rule> = self
            .vertical
            .iter()
            .filter(|r| {
                r.start <= y - reach
                    && r.end >= y + h + reach
                    && r.pos > x + edge
                    && r.pos < x + w - edge
            })
            .collect();
        out.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        out
    }

    /// 上下に並ぶ 2 行（`upper` の下に `lower`）の間を仕切る横罫線の有無。
    /// 罫線は 2 行の横方向の重なりの全体を覆うこと（語の下線は対象外）。
    pub fn separates(&self, upper: [f32; 4], lower: [f32; 4]) -> bool {
        let top = upper[1] + upper[3] * 0.5;
        let bottom = lower[1] + lower[3] * 0.5;
        let left = upper[0].max(lower[0]);
        let right = (upper[0] + upper[2]).min(lower[0] + lower[2]);
        if right <= left {
            return false;
        }
        let slack = upper[3].min(lower[3]) * 0.5;
        self.horizontal.iter().any(|r| {
            r.pos > top && r.pos < bottom && r.start <= left + slack && r.end >= right - slack
        })
    }

    /// `b` を囲むセル（四辺の罫線の内側）。四辺のいずれかの欠落：`None`。
    pub fn cell_of(&self, b: [f32; 4]) -> Option<[f32; 4]> {
        let [x, y, w, h] = b;
        let slack = 2.0;
        // 上下の罫線：ブロックの幅の全体を覆う線。
        let covers_x = |r: &&Rule| r.start <= x + slack && r.end >= x + w - slack;
        let top = self
            .horizontal
            .iter()
            .filter(covers_x)
            .filter(|r| r.pos <= y + slack)
            .max_by(|a, b| a.pos.total_cmp(&b.pos))?;
        let bottom = self
            .horizontal
            .iter()
            .filter(covers_x)
            .filter(|r| r.pos >= y + h - slack)
            .min_by(|a, b| a.pos.total_cmp(&b.pos))?;
        // 左右の罫線：上下の罫線の間の全体に及ぶ線（文字・透かしの縦画は対象外）。
        let spans = |r: &&Rule| r.start <= top.pos + 3.0 && r.end >= bottom.pos - 3.0;
        let left = self
            .vertical
            .iter()
            .filter(spans)
            .filter(|r| r.pos <= x + slack)
            .max_by(|a, b| a.pos.total_cmp(&b.pos))?;
        let right = self
            .vertical
            .iter()
            .filter(spans)
            .filter(|r| r.pos >= x + w - slack)
            .min_by(|a, b| a.pos.total_cmp(&b.pos))?;
        let x0 = left.pos + left.thick / 2.0 + 1.0;
        let x1 = right.pos - right.thick / 2.0 - 1.0;
        let y0 = top.pos + top.thick / 2.0 + 1.0;
        let y1 = bottom.pos - bottom.thick / 2.0 - 1.0;
        (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
    }

    /// 行 `b` の罫線位置での分割：罫線の間の横方向の範囲（左から右）。
    /// 貫通する罫線が無い場合は行の全体の 1 区間。
    pub fn split_spans(&self, b: [f32; 4]) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        let mut from = b[0];
        for r in self.crossing(b) {
            out.push((from, r.pos - r.thick / 2.0 - 1.0));
            from = r.pos + r.thick / 2.0 + 1.0;
        }
        out.push((from, b[0] + b[2]));
        out.retain(|(a, z)| z > a);
        out
    }
}

/// `x0..x1`・`y0..y1` の範囲で文字（背景と輝度の異なる画素）を含む列の範囲。
/// 背景：範囲内の輝度の中央値。文字の無い範囲：`None`。
pub fn ink_span(img: &Luma, x0: usize, x1: usize, y0: usize, y1: usize) -> Option<(usize, usize)> {
    let (x1, y1) = (x1.min(img.w), y1.min(img.h));
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let mut all: Vec<u8> = (y0..y1)
        .flat_map(|y| img.px[y * img.w + x0..y * img.w + x1].iter().copied())
        .collect();
    let mid = all.len() / 2;
    let bg = *all.select_nth_unstable(mid).1 as i16;
    let inked = |x: usize| (y0..y1).any(|y| (img.px[y * img.w + x] as i16 - bg).abs() > 48);
    let first = (x0..x1).find(|&x| inked(x))?;
    let last = (x0..x1).rev().find(|&x| inked(x))?;
    Some((first, last + 1))
}

/// 線の画素の連続（位置 `i`、範囲 `j0..j1`）の抽出：`lines` 本の線（長さ `len`）を走査。
fn runs(
    lines: usize,
    len: usize,
    min_len: usize,
    on: impl Fn(usize, usize) -> bool,
) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for i in 0..lines {
        let mut start: Option<usize> = None;
        let mut last = 0usize;
        for j in 0..len {
            if on(i, j) {
                start.get_or_insert(j);
                last = j;
            } else if let Some(s) = start {
                if j - last > MAX_BREAK {
                    if last + 1 - s >= min_len {
                        out.push((i, s, last + 1));
                    }
                    start = None;
                }
            }
        }
        if let Some(s) = start {
            if last + 1 - s >= min_len {
                out.push((i, s, last + 1));
            }
        }
    }
    out
}

/// 縦方向の連続の抽出（画素の配列は行優先：行単位の走査で列ごとの状態を保持）。
fn columns(w: usize, h: usize, min_len: usize, mask: &[bool]) -> Vec<(usize, usize, usize)> {
    let mut start: Vec<Option<usize>> = vec![None; w];
    let mut last = vec![0usize; w];
    let mut out = Vec::new();
    let mut close = |x: usize, s: usize, l: usize, out: &mut Vec<(usize, usize, usize)>| {
        if l + 1 - s >= min_len {
            out.push((x, s, l + 1));
        }
    };
    for y in 0..h {
        let row = &mask[y * w..(y + 1) * w];
        for x in 0..w {
            if row[x] {
                start[x].get_or_insert(y);
                last[x] = y;
            } else if let Some(s) = start[x] {
                if y - last[x] > MAX_BREAK {
                    close(x, s, last[x], &mut out);
                    start[x] = None;
                }
            }
        }
    }
    for x in 0..w {
        if let Some(s) = start[x] {
            close(x, s, last[x], &mut out);
        }
    }
    out.sort_unstable();
    out
}

/// 隣接位置の重なる連続を 1 本の罫線へ統合（太い線・アンチエイリアス）。
/// `runs`：位置の昇順。
fn merge(runs: Vec<(usize, usize, usize)>) -> Vec<Rule> {
    let mut rules: Vec<(usize, usize, usize, usize)> = Vec::new(); // (first, last, start, end)
    for (i, s, e) in runs {
        let hit = rules
            .iter_mut()
            .rev()
            // 罫線の太さは MAX_THICK 以下：開始位置の離れた罫線は対象外（位置の昇順）。
            .take_while(|r| r.0 + MAX_THICK + 1 >= i)
            .find(|r| i == r.1 + 1 && s < r.3 && e > r.2);
        match hit {
            Some(r) if i - r.0 < MAX_THICK + 1 => {
                r.1 = i;
                r.2 = r.2.min(s);
                r.3 = r.3.max(e);
            }
            _ => rules.push((i, i, s, e)),
        }
    }
    rules
        .into_iter()
        .map(|(a, b, s, e)| Rule {
            pos: (a + b) as f32 / 2.0 + 0.5,
            start: s as f32,
            end: e as f32,
            thick: (b - a + 1) as f32,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 白地の画像（`w`×`h`）。
    fn page(w: usize, h: usize) -> Vec<u8> {
        vec![255; w * h]
    }

    fn hline(px: &mut [u8], w: usize, y: usize, x0: usize, x1: usize) {
        for x in x0..x1 {
            px[y * w + x] = 0;
        }
    }

    fn vline(px: &mut [u8], w: usize, x: usize, y0: usize, y1: usize) {
        for y in y0..y1 {
            px[y * w + x] = 0;
        }
    }

    /// 3 列 × 2 行の表（罫線 1 画素）。
    fn grid() -> (usize, usize, Vec<u8>) {
        let (w, h) = (300, 120);
        let mut px = page(w, h);
        for y in [10, 50, 90] {
            hline(&mut px, w, y, 10, 291);
        }
        for x in [10, 100, 200, 290] {
            vline(&mut px, w, x, 10, 91);
        }
        (w, h, px)
    }

    #[test]
    fn finds_grid_rules() {
        let (w, h, px) = grid();
        let r = Rules::detect(&Luma { w, h, px: &px });
        assert_eq!(r.horizontal.len(), 3, "{:?}", r.horizontal);
        assert_eq!(r.vertical.len(), 4, "{:?}", r.vertical);
        assert!((r.horizontal[1].pos - 50.5).abs() < 0.6);
        assert!(r.horizontal[0].start <= 11.0 && r.horizontal[0].end >= 290.0);
    }

    #[test]
    fn text_strokes_are_not_rules() {
        // 短い横画（「一」・下線の無い文字）と縦画（「l」）は対象外。
        let (w, h) = (200, 60);
        let mut px = page(w, h);
        hline(&mut px, w, 20, 10, 30);
        vline(&mut px, w, 50, 20, 30);
        // 塗りの境界（見出しの網掛け）は線ではない。
        for y in 40..60 {
            hline(&mut px, w, y, 0, 200);
        }
        let r = Rules::detect(&Luma { w, h, px: &px });
        assert!(r.vertical.is_empty(), "{:?}", r.vertical);
        assert!(r.horizontal.is_empty(), "{:?}", r.horizontal);
    }

    #[test]
    fn thick_rule_is_one_rule() {
        let (w, h) = (200, 60);
        let mut px = page(w, h);
        for y in 20..23 {
            hline(&mut px, w, y, 10, 190);
        }
        let r = Rules::detect(&Luma { w, h, px: &px });
        assert_eq!(r.horizontal.len(), 1, "{:?}", r.horizontal);
        assert_eq!(r.horizontal[0].thick, 3.0);
    }

    #[test]
    fn crossing_rules_split_a_row() {
        let (w, h, px) = grid();
        let r = Rules::detect(&Luma { w, h, px: &px });
        // 1 行目の文字（セル内の上下余白あり）を連結した行。
        let row = [20.0, 22.0, 260.0, 16.0];
        let xs: Vec<f32> = r.crossing(row).iter().map(|v| v.pos).collect();
        assert_eq!(xs.len(), 2, "{xs:?}");
        assert!((xs[0] - 100.5).abs() < 0.6 && (xs[1] - 200.5).abs() < 0.6);
        // 罫線より背の高い行（図の文字等）は分割しない。
        assert!(r.crossing([20.0, 0.0, 260.0, 110.0]).is_empty());
    }

    #[test]
    fn spans_between_rules_and_ink() {
        let (w, h, mut px) = grid();
        let r = Rules::detect(&Luma { w, h, px: &px });
        let spans = r.split_spans([20.0, 22.0, 260.0, 16.0]);
        assert_eq!(spans.len(), 3, "{spans:?}");
        assert!(spans[0].1 < 100.0 && spans[1].0 > 101.0 && spans[1].1 < 200.0);
        // 2 列目のセルの文字（x 130〜150）の範囲。
        for x in 130..150 {
            px[30 * w + x] = 0;
        }
        let img = Luma { w, h, px: &px };
        assert_eq!(ink_span(&img, 102, 199, 22, 38), Some((130, 150)));
        assert_eq!(ink_span(&img, 202, 289, 22, 38), None);
    }

    #[test]
    fn rule_between_rows_separates() {
        let (w, h, px) = grid();
        let r = Rules::detect(&Luma { w, h, px: &px });
        let upper = [20.0, 30.0, 60.0, 14.0];
        let lower = [20.0, 56.0, 60.0, 14.0];
        assert!(r.separates(upper, lower));
        let same_cell = [20.0, 70.0, 60.0, 14.0];
        assert!(!r.separates(lower, same_cell));
    }

    #[test]
    fn cell_of_a_block() {
        let (w, h, px) = grid();
        let r = Rules::detect(&Luma { w, h, px: &px });
        let c = r.cell_of([110.0, 60.0, 40.0, 14.0]).expect("cell");
        assert!(
            (c[0] - 102.0).abs() < 1.0 && (c[0] + c[2] - 199.0).abs() < 1.0,
            "{c:?}"
        );
        assert!(
            (c[1] - 52.0).abs() < 1.0 && (c[1] + c[3] - 89.0).abs() < 1.0,
            "{c:?}"
        );
        // 表の外：セル無し。
        assert!(r.cell_of([20.0, 95.0, 40.0, 14.0]).is_none());
    }
}
