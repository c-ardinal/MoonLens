//! Columns of vertical text (縦書き) for line recognition.
//!
//! The recognition model reads rows. A column turned on its side reads
//! the full-size characters well, but small kana (`っ`, `ゃ`) and the
//! punctuation that sits in a corner of its cell (`、`, `。`) come out
//! lost: they stand where no horizontal text puts them. Cutting the
//! column into its character cells and setting them side by side
//! gives the model upright characters in a row instead.

use image::{GenericImage, Rgb, RgbImage};

fn luma(p: &Rgb<u8>) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

/// Background colour of a crop: the median of its border pixels.
fn background(img: &RgbImage) -> Rgb<u8> {
    let (w, h) = img.dimensions();
    let mut ring: Vec<Rgb<u8>> = Vec::new();
    for x in 0..w {
        ring.push(*img.get_pixel(x, 0));
        ring.push(*img.get_pixel(x, h - 1));
    }
    for y in 0..h {
        ring.push(*img.get_pixel(0, y));
        ring.push(*img.get_pixel(w - 1, y));
    }
    ring.sort_by(|a, b| {
        luma(a)
            .partial_cmp(&luma(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    ring[ring.len() / 2]
}

/// Vertical spans `[top, bottom)` of the character cells of a column,
/// and their pitch. `ink[y]`: how many pixels of row `y` hold text;
/// `width`: the width of the column crop. Characters of vertical text
/// stand on a fixed pitch, so the cells are cut on the pitch and phase
/// whose cuts cross the least ink: gaps inside a character (`二`, the
/// dash of `う`) are no cut, two characters that touch are. Of the
/// pitches that cut as cleanly, the smallest ones: twice the pitch cuts
/// cleanly too.
pub fn cells(ink: &[u32], width: f32) -> (Vec<(usize, usize)>, f32) {
    let (Some(first), Some(last)) = (
        ink.iter().position(|&n| n > 0),
        ink.iter().rposition(|&n| n > 0),
    ) else {
        return (vec![], width);
    };
    let at = |y: f32| -> u32 {
        let y = y.round() as i64;
        // Ink near the cut counts too: a cut belongs in the middle of
        // a wide gap, not in a narrow one inside a character.
        (y - 1..=y + 1)
            .filter_map(|i| usize::try_from(i).ok().and_then(|i| ink.get(i)))
            .sum()
    };
    // Per pitch: the cleanest phase and its ink per cut.
    let mut tried: Vec<(f32, f32, f32)> = Vec::new();
    let mut pitch = (width * 0.5).max(4.0);
    while pitch <= width * 1.5 {
        let mut best: Option<(f32, f32)> = None;
        let mut phase = 0.0;
        while phase < pitch {
            let mut cost = 0u32;
            let mut cuts = 0u32;
            let mut y = first as f32 - phase + pitch;
            while y < last as f32 {
                cost += at(y);
                cuts += 1;
                y += pitch;
            }
            let cost = cost as f32 / cuts.max(1) as f32;
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, phase));
            }
            phase += 0.5;
        }
        if let Some((cost, phase)) = best {
            tried.push((pitch, cost, phase));
        }
        pitch += 0.25;
    }
    let inked: Vec<u32> = ink.iter().copied().filter(|&n| n > 0).collect();
    let mean = inked.iter().sum::<u32>() as f32 / inked.len().max(1) as f32;
    let least = tried.iter().map(|t| t.1).fold(f32::INFINITY, f32::min);
    // The clean pitches around the true one form a run (the cuts drift
    // through the gaps): its middle sits best.
    let clean = |t: &(f32, f32, f32)| t.1 <= least * 1.25 + mean * 0.25;
    let Some(from) = tried.iter().position(clean) else {
        return (vec![], width);
    };
    let run = tried[from..].iter().take_while(|t| clean(t)).count();
    let (pitch, _, phase) = tried[from + run / 2];
    let start = first as f32 - phase;
    let mut out = Vec::new();
    let mut k = 0;
    loop {
        let top = (start + k as f32 * pitch).round().max(0.0) as usize;
        if top > last {
            break;
        }
        let bottom = ((start + (k + 1) as f32 * pitch).round() as usize).min(ink.len());
        if ink[top.min(ink.len())..bottom].iter().any(|&n| n > 0) {
            out.push((top, bottom));
        }
        k += 1;
    }
    (out, pitch)
}

/// The characters of a column crop side by side in one row, upright,
/// each centred in a square cell. `None` when the crop holds no ink.
pub fn as_row(col: &RgbImage) -> Option<RgbImage> {
    let (w, h) = col.dimensions();
    if w < 4 || h < 4 {
        return None;
    }
    let bg = background(col);
    let bl = luma(&bg);
    let is_ink = |p: &Rgb<u8>| (luma(p) - bl).abs() > 60.0;
    let ink: Vec<u32> = (0..h)
        .map(|y| (0..w).filter(|&x| is_ink(col.get_pixel(x, y))).count() as u32)
        .collect();
    let (spans, em) = cells(&ink, w as f32);
    if spans.is_empty() {
        return None;
    }
    let tallest = spans
        .iter()
        .map(|&(t, b)| (b - t) as u32)
        .max()
        .unwrap_or(0);
    let side = (em.ceil() as u32).max(w).max(tallest);
    let gap = (em * 0.1).ceil() as u32;
    let mut row = RgbImage::from_pixel(gap + spans.len() as u32 * (side + gap), side + 2 * gap, bg);
    for (i, &(top, bottom)) in spans.iter().enumerate() {
        let ch = (bottom - top) as u32;
        let mut cell = image::imageops::crop_imm(col, 0, top as u32, w, ch).to_image();
        // The long-vowel mark and the ellipsis stand as one upright
        // stroke in vertical text: turned, they read as in a row.
        let rows: Vec<bool> = ink[top..bottom].iter().map(|&n| n > 0).collect();
        let (a, b) = (rows.iter().position(|&r| r), rows.iter().rposition(|&r| r));
        if let (Some(a), Some(b)) = (a, b) {
            let solid = rows[a..=b].iter().all(|&r| r);
            let xs = (0..cell.width())
                .filter(|&x| (0..cell.height()).any(|y| is_ink(cell.get_pixel(x, y))));
            let (x0, x1) = xs.fold((u32::MAX, 0), |(lo, hi), x| (lo.min(x), hi.max(x + 1)));
            let thick = x1.saturating_sub(x0) as f32;
            if solid && (b - a + 1) as f32 >= em * 0.5 && (b - a + 1) as f32 >= thick * 3.0 {
                cell = image::imageops::rotate270(&cell);
            }
        }
        let (cw, ch) = cell.dimensions();
        let left = gap + i as u32 * (side + gap) + side.saturating_sub(cw) / 2;
        let y = gap + side.saturating_sub(ch) / 2;
        row.copy_from(&cell, left, y).ok()?;
    }
    Some(row)
}

/// Marks the turned column tends to lose: punctuation that sits in a
/// corner of its cell, small kana, the long-vowel mark, brackets.
// i18n-ignore（判定用の文字集合）
const MARKS: &str = "、。，．！？!?・ゃゅょっぁぃぅぇぉゎャュョッァィゥェォヮヵヶー…‥「」『』（）";

/// Which reading of a column to keep: `upright` (cut into cells) when
/// it is clearly surer, or when it reads the same as `turned` plus
/// marks the turned column lost, at about the same confidence. The
/// cells are cut by guess, so anything else keeps the turned reading.
pub fn prefer_upright(turned: (&str, f32), upright: (&str, f32)) -> bool {
    let ((t, tc), (u, uc)) = (turned, upright);
    if u.is_empty() {
        return false;
    }
    if uc >= tc + 0.15 {
        return true;
    }
    if uc + 0.05 < tc {
        return false;
    }
    // `t` is `u` with only marks taken out.
    let mut rest = t.chars().peekable();
    let mut added = 0;
    for c in u.chars() {
        if rest.peek() == Some(&c) {
            rest.next();
        } else if MARKS.contains(c) {
            added += 1;
        } else {
            return false;
        }
    }
    rest.next().is_none() && added > 0
}

/// The turned column reads a comma in the corner of its cell as an
/// apostrophe: between two CJK characters it is the comma (`，` in
/// Chinese, `、` in Japanese).
pub fn turned_commas(text: &str) -> String {
    let kana = text.chars().any(|c| matches!(c as u32, 0x3040..=0x30FF));
    let chars: Vec<char> = text.chars().collect();
    let cjk = |i: Option<&char>| i.is_some_and(|&c| crate::layout::is_cjk(c));
    chars
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            // i18n-ignore（判定用の文字）
            if "’‘'".contains(c) && i > 0 && cjk(chars.get(i - 1)) && cjk(chars.get(i + 1)) {
                // i18n-ignore
                if kana {
                    '、'
                } else {
                    '，'
                }
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apostrophes_between_cjk_characters_are_commas() {
        // i18n-ignore（OCR 結果の試験データ）
        assert_eq!(
            turned_commas("越明年’政通人和’百废具兴"),
            "越明年，政通人和，百废具兴"
        );
        // i18n-ignore
        assert_eq!(turned_commas("今日は’晴れ"), "今日は、晴れ");
        assert_eq!(turned_commas("it’s"), "it’s");
    }

    #[test]
    fn the_upright_reading_wins_only_when_it_adds_marks_or_is_surer() {
        // i18n-ignore（OCR 結果の試験データ）
        assert!(prefer_upright(
            ("吾輩は猫である名前", 1.0),
            ("吾輩は猫である。名前", 1.0)
        ));
        // i18n-ignore
        assert!(prefer_upright(("なかた", 1.0), ("なかった", 0.97)));
        // i18n-ignore
        assert!(prefer_upright(("！？", 0.65), ("!?", 0.89)));
        // A stray stroke of a balloon's outline, a misread character.
        // i18n-ignore
        assert!(!prefer_upright(("この旅人。", 0.92), ("-この旅人。", 0.99)));
        // i18n-ignore
        assert!(!prefer_upright(("一冊とし", 1.0), ("一冊どし", 0.99)));
        // i18n-ignore
        assert!(!prefer_upright(("待て", 1.0), ("", 0.0)));
        // i18n-ignore
        assert!(!prefer_upright(("れた", 1.0), ("れた。", 0.9)));
    }

    #[test]
    fn cells_are_cut_on_the_pitch() {
        // Pitch 22 from y = 3: 二 (two strokes), い then the dash of う
        // close below it, the body of う, a small 。 at the top of its
        // cell, then a character filling its cell.
        let mut ink = vec![0u32; 160];
        let mut put = |r: std::ops::Range<usize>, n: u32| r.for_each(|y| ink[y] = n);
        put(5..8, 18);
        put(18..21, 18);
        put(27..41, 4);
        put(49..51, 6);
        put(53..66, 12);
        put(71..76, 6);
        put(93..111, 10);
        let (cells, pitch) = cells(&ink, 28.0);
        assert!((pitch - 22.0).abs() <= 1.0, "{pitch}");
        let cell_of = |y: usize| cells.iter().position(|c| c.0 <= y && y < c.1);
        // Characters: rows that must share a cell, one list each.
        let chars: [&[usize]; 5] = [&[5, 20], &[27, 40], &[49, 65], &[71, 75], &[93, 110]];
        let at: Vec<Option<usize>> = chars
            .iter()
            .map(|rows| {
                let first = cell_of(rows[0]);
                assert!(
                    rows.iter().all(|&y| cell_of(y) == first),
                    "{rows:?} split: {cells:?}"
                );
                first
            })
            .collect();
        assert!(at.iter().all(Option::is_some), "{cells:?}");
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{cells:?}");
    }

    #[test]
    fn a_column_becomes_a_row_of_upright_cells() {
        let mut col = RgbImage::from_pixel(20, 64, Rgb([255, 255, 255]));
        for y in (4..20).chain(26..42).chain(48..60) {
            for x in 2..18 {
                col.put_pixel(x, y, Rgb([0, 0, 0]));
            }
        }
        let row = as_row(&col).unwrap();
        assert!(row.width() > row.height() * 2, "{:?}", row.dimensions());
    }
}
