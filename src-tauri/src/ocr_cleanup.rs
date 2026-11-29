//! Corrections to OCR lines read off game screens, applied before the
//! lines are grouped into paragraphs (see `layout::group_lines`).
//!
//! - [`drop_uncertain_on_picture`]: a short reading with low confidence
//!   on a textured background (grass, bricks, coins) is the picture
//!   taken for text. Kept, it becomes a box over the picture, or joins
//!   a real label nearby ("Shop" + a coin read as "5").
//! - [`restore_word_gaps`]: text set with wide letter spacing (title
//!   cards, monospaced and pixel fonts) loses the spaces between its
//!   words ("SAVEPOINT REACHED"). The gaps are measured on the picture
//!   and put back.
//!
//! Pure; unit tested on synthetic pictures.

use image::RgbaImage;

use crate::providers::OcrLine;

/// Readings of at most this many characters (spaces excluded) are short
/// enough to be the picture taken for text.
const SHORT_CHARS: usize = 3;

/// Confidence below which a short reading on a picture is dropped. Text
/// a game draws reads at 0.9 and above; texture taken for text mostly
/// reads lower.
const MIN_SHORT_CONFIDENCE: f32 = 0.8;

/// Spread (5th to 95th percentile, any channel) of the pixels around a
/// reading above which its background counts as a picture (the same
/// measure as the text-only erase).
const TEXTURED_SPREAD: i32 = 16;

/// Drop short, uncertain readings on a textured background. Readings on
/// a plain background are kept whatever their confidence: a plain
/// background holds no picture to misread.
pub fn drop_uncertain_on_picture(img: &RgbaImage, lines: &mut Vec<OcrLine>) {
    lines.retain(|l| {
        let chars = l.text.chars().filter(|c| !c.is_whitespace()).count();
        chars > SHORT_CHARS
            || l.confidence >= MIN_SHORT_CONFIDENCE
            || l.bbox[2] <= 0.0
            || !textured_around(img, l.bbox)
    });
}

/// Pixels in a ring around `bbox` (a third of its text size wide: the
/// height of a row, the width of a vertical column).
fn ring(img: &RgbaImage, bbox: [f32; 4]) -> Vec<[i32; 3]> {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    if iw == 0 || ih == 0 {
        return vec![];
    }
    let pad = ((bbox[2].min(bbox[3]) / 3.0).round() as i64).max(2);
    let x0 = bbox[0].floor() as i64;
    let y0 = bbox[1].floor() as i64;
    let x1 = (bbox[0] + bbox[2]).ceil() as i64;
    let y1 = (bbox[1] + bbox[3]).ceil() as i64;
    let mut out = Vec::new();
    for y in (y0 - pad)..(y1 + pad) {
        for x in (x0 - pad)..(x1 + pad) {
            let inside = x >= x0 && x < x1 && y >= y0 && y < y1;
            if inside || x < 0 || y < 0 || x >= iw || y >= ih {
                continue;
            }
            let p = img.get_pixel(x as u32, y as u32).0;
            out.push([p[0] as i32, p[1] as i32, p[2] as i32]);
        }
    }
    out
}

fn textured_around(img: &RgbaImage, bbox: [f32; 4]) -> bool {
    let ring = ring(img, bbox);
    if ring.len() < 16 {
        return false;
    }
    (0..3).any(|c| {
        let mut v: Vec<i32> = ring.iter().map(|p| p[c]).collect();
        v.sort_unstable();
        let at = |q: f32| v[((v.len() - 1) as f32 * q) as usize];
        at(0.95) - at(0.05) >= TEXTURED_SPREAD
    })
}

fn luma(p: [i32; 3]) -> i32 {
    (299 * p[0] + 587 * p[1] + 114 * p[2]) / 1000
}

/// Put back the spaces a letter-spaced line lost. Works only where every
/// character stands apart on the picture (one run of ink columns per
/// character, the way letter-spaced text is drawn): a gap clearly wider
/// than the gaps between letters is a word break. Lines whose glyphs
/// cannot be matched to their characters one to one, on a picture, or
/// in a script written without spaces stay as they are.
pub fn restore_word_gaps(img: &RgbaImage, line: &mut OcrLine) {
    let chars: Vec<char> = line.text.chars().collect();
    let glyphs = chars.iter().filter(|c| !c.is_whitespace()).count();
    if glyphs < 4 || chars.iter().any(|c| crate::layout::is_cjk(*c)) {
        return;
    }
    let Some(runs) = ink_runs(img, line.bbox) else {
        return;
    };
    if runs.len() != glyphs {
        return;
    }
    let gaps: Vec<f32> = runs.windows(2).map(|w| (w[1].0 - w[0].1) as f32).collect();
    let mut sorted = gaps.clone();
    sorted.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let letter_gap = sorted[sorted.len() / 2].max(1.0);
    let wide = |g: f32| g >= letter_gap * 1.8 && g >= line.bbox[3] * 0.25;
    let mut out = String::with_capacity(line.text.len() + 4);
    let mut glyph = 0usize;
    let mut changed = false;
    for (i, &c) in chars.iter().enumerate() {
        out.push(c);
        if c.is_whitespace() {
            continue;
        }
        let next_is_space = chars.get(i + 1).is_some_and(|n| n.is_whitespace());
        if glyph + 1 < glyphs && !next_is_space && wide(gaps[glyph]) {
            out.push(' ');
            changed = true;
        }
        glyph += 1;
    }
    if changed {
        tracing::debug!("word gaps restored: {:?} -> {out:?}", line.text);
        line.text = out;
    }
}

/// Runs of ink columns `(start, end)` (end exclusive) across `bbox`,
/// ink being pixels far from the background around the box. `None` on
/// a textured background, where ink cannot be told from the picture.
fn ink_runs(img: &RgbaImage, bbox: [f32; 4]) -> Option<Vec<(i64, i64)>> {
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let x0 = (bbox[0].floor() as i64).clamp(0, iw);
    let y0 = (bbox[1].floor() as i64).clamp(0, ih);
    let x1 = ((bbox[0] + bbox[2]).ceil() as i64).clamp(0, iw);
    let y1 = ((bbox[1] + bbox[3]).ceil() as i64).clamp(0, ih);
    if x1 - x0 < 4 || y1 - y0 < 4 || textured_around(img, bbox) {
        return None;
    }
    let mut ring = ring(img, bbox);
    if ring.is_empty() {
        return None;
    }
    let mut lumas: Vec<i32> = ring.drain(..).map(luma).collect();
    lumas.sort_unstable();
    let bg = lumas[lumas.len() / 2];
    let mut runs = Vec::new();
    let mut start: Option<i64> = None;
    for x in x0..=x1 {
        let ink = x < x1
            && (y0..y1).any(|y| {
                let p = img.get_pixel(x as u32, y as u32).0;
                (luma([p[0] as i32, p[1] as i32, p[2] as i32]) - bg).abs() > 48
            });
        match (ink, start) {
            (true, None) => start = Some(x),
            (false, Some(s)) => {
                runs.push((s, x));
                start = None;
            }
            _ => {}
        }
    }
    Some(runs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn line(text: &str, bbox: [f32; 4], confidence: f32) -> OcrLine {
        OcrLine {
            text: text.into(),
            bbox,
            confidence,
        }
    }

    /// Plain dark picture with white blocks standing in for glyphs:
    /// `layout` is a string of `#` (glyph) and `_` (gap) cells.
    fn glyphs(layout: &str, cell: u32) -> (RgbaImage, [f32; 4]) {
        let w = 20 + layout.len() as u32 * cell;
        let mut img = RgbaImage::from_pixel(w, 40, Rgba([10, 10, 20, 255]));
        for (i, c) in layout.chars().enumerate() {
            if c == '#' {
                for x in 10 + i as u32 * cell..10 + (i as u32 + 1) * cell {
                    for y in 12..28 {
                        img.put_pixel(x, y, Rgba([240, 240, 240, 255]));
                    }
                }
            }
        }
        (img, [10.0, 12.0, (layout.len() as u32 * cell) as f32, 16.0])
    }

    #[test]
    fn letter_spaced_words_get_their_space_back() {
        // S A V E   P O I N T: one cell between letters, three between words.
        let (img, bbox) = glyphs("#_#_#_#___#_#_#_#_#", 4);
        let mut l = line("SAVEPOINT", bbox, 0.98);
        restore_word_gaps(&img, &mut l);
        assert_eq!(l.text, "SAVE POINT");
    }

    #[test]
    fn existing_spaces_are_kept_and_not_doubled() {
        let (img, bbox) = glyphs("#_#_#___#_#", 4);
        let mut l = line("AB CD", bbox, 0.98);
        restore_word_gaps(&img, &mut l);
        assert_eq!(l.text, "AB CD");
    }

    #[test]
    fn evenly_spaced_letters_stay_one_word() {
        let (img, bbox) = glyphs("#_#_#_#_#", 4);
        let mut l = line("WORDS", bbox, 0.98);
        restore_word_gaps(&img, &mut l);
        assert_eq!(l.text, "WORDS");
    }

    #[test]
    fn glyphs_that_do_not_match_the_characters_are_left_alone() {
        // Two letters touch: four ink runs for five characters.
        let (img, bbox) = glyphs("##_#___#_#", 4);
        let mut l = line("ABCDE", bbox, 0.98);
        restore_word_gaps(&img, &mut l);
        assert_eq!(l.text, "ABCDE");
    }

    /// Picture of stripes in two colours (bricks, grass) with a plain
    /// patch at `plain`.
    fn picture() -> RgbaImage {
        RgbaImage::from_fn(200, 100, |x, y| {
            if x >= 120 && y >= 50 {
                Rgba([30, 30, 40, 255])
            } else if (x / 3 + y / 5) % 2 == 0 {
                Rgba([120, 60, 40, 255])
            } else {
                Rgba([70, 40, 30, 255])
            }
        })
    }

    #[test]
    fn short_uncertain_readings_on_a_picture_are_dropped() {
        let img = picture();
        let mut lines = vec![
            line("5", [20.0, 20.0, 12.0, 14.0], 0.69),
            line("II", [60.0, 20.0, 10.0, 12.0], 0.5),
            // Sure enough: kept even on the picture.
            line("$", [90.0, 20.0, 12.0, 14.0], 0.95),
            // Long enough to be real text.
            line("Beware of wolves", [10.0, 60.0, 100.0, 14.0], 0.6),
            // Uncertain but on a plain background.
            line("OK", [150.0, 70.0, 20.0, 14.0], 0.7),
        ];
        drop_uncertain_on_picture(&img, &mut lines);
        let kept: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(kept, vec!["$", "Beware of wolves", "OK"]);
    }
}
