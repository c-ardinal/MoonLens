//! 原文の書式（文字サイズ・ウェイト・字幅・斜体）の推定。
//!
//! 1 段落の見本の行（[`crate::layout::sample_row`]）の画素から計測し、
//! 訳文の描画へ反映する。OCR の行の高さは枠の余白を含み、値の揺れが
//! 大きいため、文字サイズは墨（文字の画素）の高さから算出する。
//!
//! - 文字サイズ：墨の上端〜下端の高さ ÷ 字種別の比率（漢字・かな：0.92em、
//!   英字：大文字・アセンダとディセンダの有無で 0.53〜0.95em）。
//! - ウェイト：縦画の太さ ÷ 文字サイズを CSS の 100〜900 へ換算。
//! - 字幅：行の幅 ÷（文字数 × 字種別の標準字幅）。長体（コンデンス）の書体で 1 未満。
//! - 斜体：行の墨を水平方向へ傾斜変換し、縦画が最も揃う傾きで判定。

use image::RgbaImage;
use serde::{Deserialize, Serialize};

use crate::layout::{is_cjk, BBox, BlockColors};

/// 原文の書式の推定値。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    /// 文字サイズ（画像の px、1em）。
    pub font_px: f32,
    /// CSS の font-weight（100〜900）。
    pub weight: u16,
    /// 字幅の倍率（1：標準、1 未満：長体）。
    pub stretch: f32,
    /// 斜体。
    pub italic: bool,
}

/// 計測の生の値（較正用）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    /// 墨の上端〜下端の高さ（px）。
    pub ink_height: f32,
    /// 見本の行の枠の高さ（px、枠外へ続く墨を含む）。
    pub row_height: f32,
    /// 縦画の太さの中央値（px）。
    pub stem: f32,
    /// 縦画が最も揃う傾き（水平移動 ÷ 高さ）。
    pub slant: f32,
    /// 傾き 0 に対する、最良の傾きの揃い具合の比。
    pub slant_gain: f32,
    /// 行の枠の上・下の外側へ続く墨の高さ（px、ディセンダ・アクセント）。
    pub outside: [f32; 2],
    /// 墨が行の枠で切れ、枠の外側の墨と接続（文字の全体を計測不可）。
    pub clipped: bool,
}

/// 段落の文字の字種の構成。
#[derive(Debug, Clone, Copy, Default)]
struct Script {
    /// 漢字・かな・全角の比率（0〜1）。
    cjk: f32,
    /// 大文字・数字・アセンダ（b d f h k l t）の有無。
    ascender: bool,
    /// ディセンダ（g j p q y）の有無。
    descender: bool,
    /// 標準書体の字幅の合計（em）。
    advance: f32,
    /// 字数（空白を除く）。
    chars: usize,
}

fn script_of(text: &str) -> Script {
    let mut s = Script::default();
    let (mut cjk, mut all) = (0usize, 0usize);
    for c in text.chars() {
        s.advance += advance_of(c);
        if c.is_whitespace() {
            continue;
        }
        s.chars += 1;
        if !c.is_alphanumeric() {
            continue;
        }
        all += 1;
        if is_cjk(c) {
            cjk += 1;
        } else if c.is_uppercase() || c.is_ascii_digit() || "bdfhklt".contains(c) {
            s.ascender = true;
        }
        if "gjpqy".contains(c) {
            s.descender = true;
        }
    }
    s.cjk = if all == 0 {
        0.0
    } else {
        cjk as f32 / all as f32
    };
    s
}

/// 標準の書体（Inter・Noto Sans JP 相当）の 1 文字の送り幅（em）。
fn advance_of(c: char) -> f32 {
    if is_cjk(c) {
        return 1.0;
    }
    match c {
        ' ' => 0.27,
        'i' | 'j' | 'l' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.26,
        'f' | 't' | 'r' | 'I' | '(' | ')' | '[' | ']' | '-' | '/' => 0.36,
        'm' | 'w' => 0.84,
        'M' | 'W' => 0.9,
        c if c.is_ascii_uppercase() => 0.68,
        c if c.is_ascii_digit() => 0.6,
        c if c.is_ascii_lowercase() => 0.55,
        _ => 0.6,
    }
}

/// 墨の高さの 1em に対する比率。
fn ink_ratio(s: &Script) -> f32 {
    let latin = match (s.ascender, s.descender) {
        (true, true) => 0.95,
        (true, false) => 0.73,
        (false, true) => 0.74,
        (false, false) => 0.53,
    };
    s.cjk * 0.92 + (1.0 - s.cjk) * latin
}

/// 画素の墨の被覆率（0：背景、1：文字の色）。
struct Coverage<'a> {
    img: &'a RgbaImage,
    bg: f32,
    span: f32,
}

impl Coverage<'_> {
    fn at(&self, x: i64, y: i64) -> f32 {
        let p = self.img.get_pixel(x as u32, y as u32).0;
        let l = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
        ((l - self.bg) / self.span).clamp(0.0, 1.0)
    }
}

fn luma(p: [u8; 3]) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

/// 見本の行 `row` の計測。墨が少なく判定できない場合は `None`。
pub fn measure(img: &RgbaImage, row: BBox, colors: BlockColors) -> Option<Metrics> {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let x0 = (row[0].floor() as i64).clamp(0, iw);
    let y0 = (row[1].floor() as i64).clamp(0, ih);
    let x1 = ((row[0] + row[2]).ceil() as i64).clamp(0, iw);
    let y1 = ((row[1] + row[3]).ceil() as i64).clamp(0, ih);
    let (bg, fg) = (luma(colors.background), luma(colors.foreground));
    if (bg - fg).abs() < 40.0 || x1 - x0 < 4 || y1 - y0 < 6 {
        return None;
    }
    let cov = Coverage {
        img,
        bg,
        span: fg - bg,
    };
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    // 大きな行は間引き（計測の精度は文字サイズ比のため影響僅少）。
    let step = ((w * h) as f64 / 120_000.0).sqrt().ceil().max(1.0) as usize;
    let (sw, sh) = (w.div_ceil(step), h.div_ceil(step));
    let mut grid = vec![0f32; sw * sh];
    for gy in 0..sh {
        for gx in 0..sw {
            grid[gy * sw + gx] = cov.at(x0 + (gx * step) as i64, y0 + (gy * step) as i64);
        }
    }
    let total: f32 = grid.iter().sum();
    if total < 20.0 {
        return None;
    }

    // 縦画の太さ：横方向の墨の連続の被覆率の合計（中央値）。
    let mut stems: Vec<f32> = Vec::new();
    let ys = (0..sh).step_by((sh / 60).max(1));
    for gy in ys {
        let (mut sum, mut peak) = (0.0f32, 0.0f32);
        for gx in 0..=sw {
            let c = if gx < sw { grid[gy * sw + gx] } else { 0.0 };
            if c > 0.2 {
                sum += c;
                peak = peak.max(c);
            } else if sum > 0.0 {
                if peak > 0.6 {
                    stems.push(sum * step as f32);
                }
                (sum, peak) = (0.0, 0.0);
            }
        }
    }
    if stems.len() < 12 {
        return None;
    }
    stems.sort_unstable_by(f32::total_cmp);
    let stem = stems[stems.len() / 2];

    // 墨の高さ：縦画 1 本分以上かつ最大の行の 1.2 % 以上の墨を持つ行の範囲
    // （ディセンダ（g・p・y）の数本の画を含め、ゴミ・罫線の影響を抑制）。
    let rows: Vec<f32> = (0..sh)
        .map(|y| grid[y * sw..(y + 1) * sw].iter().sum())
        .collect();
    let peak = rows.iter().copied().fold(0.0, f32::max);
    let floor = (peak * 0.012).max(stem / step as f32 * 0.6);
    let inked = |r: &f32| *r >= floor;
    let top = rows.iter().position(inked)?;
    let bottom = rows.iter().rposition(inked)?;
    // OCR の行の枠はディセンダ・アクセントを切る場合有り：墨が枠の端まで続く場合、
    // 枠の外へ連続する墨の行を文字の高さの 0.4 倍まで加算（空白の行で停止、隣接の行は対象外）。
    let reach = ((h as f32 * 0.4) / step as f32) as i64;
    let st = step as i64;
    // 枠外の行：墨の濃い画素が縦画 半本分以上（画像の雑音の淡い画素は除外）かつ墨の量が
    // 最大の行の 25 % 未満（ディセンダ・アクセント）。
    let dense = (stem / step as f32 * 0.5).max(1.0);
    // 行の墨の量と濃い画素の数。
    let ink_of = |y: i64| {
        let (mut sum, mut solid) = (0.0f32, 0.0f32);
        for gx in 0..sw {
            let c = cov.at(x0 + (gx * step) as i64, y);
            sum += c;
            if c > 0.5 {
                solid += 1.0;
            }
        }
        (sum, solid)
    };
    // 枠の外側へ `dir` の向きに続く墨の行数。採用は空白の行（画像の端）で終わる場合のみ：
    // 文字の本体の太さの行・上限への到達で終わる墨は隣接の行へ接続（行間の狭い本文）。
    let follow = |from: i64, dir: i64| -> i64 {
        let mut n = 0i64;
        loop {
            let y = from + dir * (n + 1) * st;
            if !(0..ih).contains(&y) {
                return n;
            }
            let (sum, solid) = ink_of(y);
            if solid < dense {
                return n;
            }
            if sum >= peak * 0.25 || n >= reach {
                return 0;
            }
            n += 1;
        }
    };
    let above = if top == 0 { follow(y0, -1) } else { 0 };
    let below = if bottom == sh - 1 {
        follow(y0 + (bottom * step) as i64, 1)
    } else {
        0
    };
    let ink_height = ((bottom - top + 1) as i64 + above + below) as f32 * step as f32;
    // 墨が枠の外側へ続く（延長の対象外の墨：隣接の行・装飾書体の弧と接触）。
    let inked_at = |y: i64| (0..ih).contains(&y) && ink_of(y).1 >= dense;
    let clipped = (top == 0 && inked_at(y0 - (above + 1) * st))
        || (bottom == sh - 1 && inked_at(y0 + (bottom as i64 + below + 1) * st));

    // 斜体：行の墨を傾斜変換し、列の墨の二乗和（縦画の揃い）が最大の傾き。
    let mid = (top + bottom) as f32 / 2.0;
    let sharpness = |s: f32| -> f32 {
        let pad = (s.abs() * sh as f32).ceil() as usize + 1;
        let mut cols = vec![0f32; sw + pad * 2];
        for gy in top..=bottom {
            let shift = s * (gy as f32 - mid);
            for gx in 0..sw {
                let c = grid[gy * sw + gx];
                if c > 0.0 {
                    let x = gx as f32 + shift + pad as f32;
                    let i = x.floor() as usize;
                    let f = x - i as f32;
                    cols[i] += c * (1.0 - f);
                    cols[i + 1] += c * f;
                }
            }
        }
        cols.iter().map(|c| c * c).sum()
    };
    let base = sharpness(0.0);
    let (mut slant, mut best) = (0.0f32, base);
    for k in 1..=8 {
        let s = k as f32 * 0.05;
        let v = sharpness(s);
        if v > best {
            (slant, best) = (s, v);
        }
    }
    Some(Metrics {
        ink_height,
        row_height: row[3].max(ink_height),
        stem,
        slant,
        slant_gain: if base > 0.0 { best / base } else { 1.0 },
        outside: [(above * st) as f32, (below * st) as f32],
        clipped,
    })
}

/// 計測値と段落の文字から書式を推定。`rows`：段落の全行（字幅の推定用、空：字幅は推定対象外）。
pub fn estimate(m: &Metrics, text: &str, rows: &[BBox]) -> TextStyle {
    let s = script_of(text);
    // 墨が枠で切れ、推定の文字サイズが行の枠の 1.3 倍超（弧状・大小混在の装飾書体で
    // 墨が枠の全体を占める）：墨の高さは文字サイズを表さないため、枠の高さ基準（従来の
    // 推定）。墨が枠内で完結する行（大文字のみの見出し等）は墨の高さ基準。
    let em = m.ink_height / ink_ratio(&s);
    let cropped = m.clipped && em > m.row_height * 1.3;
    let font_px = match cropped {
        true => m.row_height * 0.9,
        false => em,
    };
    // 縦画の太さ ÷ 1em → ウェイト（漢字・かなは英字より画が細い）。
    let r = m.stem / font_px;
    let (regular, bold) = if s.cjk >= 0.5 {
        (0.082, 0.14)
    } else {
        (0.095, 0.15)
    };
    let w = 400.0 + (r - regular) / (bold - regular) * 300.0;
    let weight = ((w / 100.0).round() * 100.0).clamp(100.0, 900.0) as u16;
    // 字幅：太字は標準より幅広のため、ウェイト分を補正。
    let width: f32 = rows.iter().map(|r| r[2]).sum();
    let expected = s.advance * font_px * (1.0 + (weight as f32 - 400.0) / 500.0 * 0.08);
    // 標準の書体（Inter・Arial 相当）で 0.95〜1.0（行の枠の余白・字間を含む）のため、
    // 0.95 で正規化。明確な長体（0.75 未満、8 字以上）のみ反映し、幅広・軽度の長体は
    // 反映しない（推定の誤差で訳文が溢れる・不要に縮む）。行が文字の高さの 2 倍未満
    // （回転した文字等）は対象外。
    let stretch = match s.chars >= 8 && expected > 0.0 && !cropped && width >= font_px * 2.0 {
        true => (width / expected / 0.95).clamp(0.5, 1.0),
        false => 1.0,
    };
    let stretch = if stretch < 0.75 { stretch } else { 1.0 };
    let italic = s.cjk < 0.5 && m.slant >= 0.1 && m.slant_gain >= 1.02;
    TextStyle {
        font_px,
        weight,
        stretch,
        italic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const INK: BlockColors = BlockColors {
        background: [255, 255, 255],
        foreground: [0, 0, 0],
    };

    /// 白地へ黒の縦画（幅 `stem`、間隔 `gap`、高さ `h`、傾き `slant`）を並べた行。
    fn stems(n: usize, stem: u32, gap: u32, h: u32, slant: f32) -> (RgbaImage, BBox) {
        let w = n as u32 * (stem + gap) + 40;
        let mut img = RgbaImage::from_pixel(w, h + 20, Rgba([255, 255, 255, 255]));
        for i in 0..n as u32 {
            for y in 0..h {
                let shift = (slant * (h - y) as f32) as u32;
                for x in 0..stem {
                    img.put_pixel(
                        10 + i * (stem + gap) + x + shift,
                        10 + y,
                        Rgba([0, 0, 0, 255]),
                    );
                }
            }
        }
        (img, [5.0, 6.0, (w - 10) as f32, (h + 8) as f32])
    }

    #[test]
    fn measures_ink_height_and_stem_width() {
        let (img, row) = stems(20, 3, 9, 30, 0.0);
        let m = measure(&img, row, INK).unwrap();
        assert_eq!(m.ink_height, 30.0);
        assert!((m.stem - 3.0).abs() < 0.5, "{}", m.stem);
        assert_eq!(m.slant, 0.0);
    }

    #[test]
    fn slanted_stems_read_as_italic() {
        let (img, row) = stems(20, 3, 9, 30, 0.2);
        let m = measure(&img, row, INK).unwrap();
        assert!(m.slant >= 0.15 && m.slant_gain > 1.02, "{m:?}");
        assert!(estimate(&m, "italic sample text", &[row]).italic);
        // 漢字・かなは斜体の対象外。
        assert!(!estimate(&m, "斜体の見本の文字", &[row]).italic);
    }

    #[test]
    fn ink_cut_off_by_the_row_box_is_followed_outside_it() {
        // 本体 24 px＋一部の字だけ下へ 6 px（ディセンダ）。枠は本体の下端で切れる。
        let (mut img, _) = stems(20, 3, 9, 24, 0.0);
        for i in [2u32, 7, 13] {
            for y in 34..40 {
                for x in 0..3 {
                    img.put_pixel(10 + i * 12 + x, y, Rgba([0, 0, 0, 255]));
                }
            }
        }
        let m = measure(&img, [5.0, 10.0, 230.0, 24.0], INK).unwrap();
        assert_eq!(m.ink_height, 30.0);
        assert_eq!(m.outside, [0.0, 6.0]);
    }

    #[test]
    fn descenders_touching_the_next_line_are_not_followed() {
        // 行間の狭い本文：ディセンダが次の行の字へ接続（空白の行無し）。枠外へ延長しない。
        let (img, _) = stems(20, 3, 9, 24, 0.0);
        let mut tall = RgbaImage::from_pixel(img.width(), 80, Rgba([255, 255, 255, 255]));
        image::imageops::overlay(&mut tall, &img, 0, 0);
        for i in 0..20u32 {
            let ys = if [2, 7, 13].contains(&i) {
                34..64
            } else {
                40..64
            };
            for y in ys {
                for x in 0..3 {
                    tall.put_pixel(10 + i * 12 + x, y, Rgba([0, 0, 0, 255]));
                }
            }
        }
        let m = measure(&tall, [5.0, 10.0, 230.0, 24.0], INK).unwrap();
        assert_eq!(m.ink_height, 24.0);
        assert_eq!(m.outside, [0.0, 0.0]);
    }

    #[test]
    fn heavy_ink_cut_off_by_the_row_box_is_not_followed() {
        // 枠の端まで全ての字が続く（隣の行の字の一部）：枠外へ延長しない。
        let (img, _) = stems(20, 3, 9, 30, 0.0);
        let m = measure(&img, [5.0, 10.0, 230.0, 24.0], INK).unwrap();
        assert_eq!(m.ink_height, 24.0);
    }

    #[test]
    fn low_contrast_or_tiny_rows_are_not_measured() {
        let (img, row) = stems(20, 3, 9, 30, 0.0);
        let grey = BlockColors {
            background: [255, 255, 255],
            foreground: [235, 235, 235],
        };
        assert!(measure(&img, row, grey).is_none());
        assert!(measure(&img, [5.0, 6.0, 3.0, 3.0], INK).is_none());
    }

    fn metrics(ink: f32, stem: f32, row: f32) -> Metrics {
        Metrics {
            ink_height: ink,
            row_height: row,
            stem,
            slant: 0.0,
            slant_gain: 1.0,
            outside: [0.0, 0.0],
            clipped: false,
        }
    }

    #[test]
    fn font_size_follows_the_letters_the_text_has() {
        // 大文字のみ：墨の高さ＝大文字の高さ（0.73em）。
        let caps = estimate(&metrics(14.6, 2.0, 18.0), "PRESS START", &[]);
        assert!((caps.font_px - 20.0).abs() < 0.1, "{caps:?}");
        // アセンダ・ディセンダの両方：0.95em。
        let mixed = estimate(&metrics(19.0, 2.0, 22.0), "Typical", &[]);
        assert!((mixed.font_px - 20.0).abs() < 0.1, "{mixed:?}");
        // 漢字・かな：0.92em。
        let ja = estimate(&metrics(18.4, 1.6, 20.0), "設定値を変更", &[]);
        assert!((ja.font_px - 20.0).abs() < 0.1, "{ja:?}");
    }

    #[test]
    fn decorative_rows_fall_back_to_the_row_height() {
        // 墨が枠で切れ、墨から推定した文字サイズが枠の 1.3 倍超：枠の高さ基準。
        let rows = [[0.0, 0.0, 300.0, 86.0]];
        let m = Metrics {
            clipped: true,
            ..metrics(86.0, 12.0, 86.0)
        };
        let s = estimate(&m, "THE LAST FIRE RED", &rows);
        assert!((s.font_px - 86.0 * 0.9).abs() < 0.1, "{s:?}");
        assert_eq!(s.stretch, 1.0);
        // 墨が枠内で完結する大文字のみの見出し：墨の高さ基準。
        let s = estimate(&metrics(16.0, 3.0, 16.6), "GENERAL TERMS", &rows);
        assert!((s.font_px - 16.0 / 0.73).abs() < 0.1, "{s:?}");
    }

    #[test]
    fn weight_steps_with_the_stem_width() {
        let w = |stem: f32, text: &str| estimate(&metrics(19.0, stem, 22.0), text, &[]).weight;
        assert_eq!(w(1.9, "Typical"), 400);
        assert_eq!(w(3.0, "Typical"), 700);
        assert_eq!(w(4.4, "Typical"), 900);
        // 漢字・かなは画が細いため、同一の太さでより太いウェイト。
        let ja = estimate(&metrics(18.4, 2.8, 20.0), "設定値を変更", &[]).weight;
        assert_eq!(ja, 700);
    }

    #[test]
    fn only_clearly_condensed_long_rows_are_narrowed() {
        // 11 字・標準の字幅（0.6em 前後）：倍率 1。
        let normal = estimate(
            &metrics(14.6, 2.0, 18.0),
            "PRESS START",
            &[[0.0, 0.0, 135.0, 18.0]],
        );
        assert_eq!(normal.stretch, 1.0);
        // 同一の文字列で 7 割弱の幅：長体。
        let narrow = estimate(
            &metrics(14.6, 2.0, 18.0),
            "PRESS START",
            &[[0.0, 0.0, 90.0, 18.0]],
        );
        assert!(narrow.stretch < 0.75, "{narrow:?}");
        // 行の幅の不明（画像外の行が有る段落）：字幅は推定対象外。
        let unknown = estimate(&metrics(14.6, 2.0, 18.0), "PRESS START", &[]);
        assert_eq!(unknown.stretch, 1.0);
        // 短い語は字幅の推定の誤差が大きいため対象外。
        let short = estimate(
            &metrics(14.6, 2.0, 18.0),
            "CAL2_L",
            &[[0.0, 0.0, 40.0, 18.0]],
        );
        assert_eq!(short.stretch, 1.0);
    }
}
