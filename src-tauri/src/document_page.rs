//! ファイル翻訳の文書（PDF）の 1 ページ：画面側の描画画像とテキスト層の行の受領。
//!
//! PDF の解析・描画は画面側（文書の読込器）で実施。本体側は描画画像と
//! テキスト層の行（画像の画素座標）を受領し、OCR の代替として配置・翻訳へ使用。
//! テキスト層の無いページ（スキャン画像等）は画像翻訳と同一の経路（OCR）。

use crate::pipeline::LensBlock;
use crate::providers::OcrLine;
use crate::table_rules::Rules;
use crate::text_style::TextStyle;
use serde::Deserialize;

/// PDF ファイルの読込の上限。
pub const MAX_PDF_FILE_BYTES: usize = 200 * 1024 * 1024;

/// 1 ページの行数の上限（異常な文書での処理の長期化を回避）。
const MAX_LINES: usize = 4000;
/// 前ページの文脈（原文・訳文の組）の上限。
const MAX_EARLIER: usize = 16;

/// テキスト層の 1 行（描画画像の画素座標、`bbox` = `[x, y, w, h]`）。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PageLine {
    pub text: String,
    pub bbox: [f32; 4],
    /// 行を構成する文字列片（2 片以上の行のみ）。表の罫線の位置での分割に使用。
    #[serde(default)]
    pub parts: Vec<LinePart>,
    /// 文字サイズ（描画画像の画素、1em）。
    #[serde(default)]
    pub size: Option<f32>,
    /// フォント名から判定した太さ（CSS の font-weight）。無し：判定不可。
    #[serde(default)]
    pub weight: Option<u16>,
    /// フォント名から判定した斜体。無し：判定不可。
    #[serde(default)]
    pub italic: Option<bool>,
}

/// 行の文字列片：連結時の空白を含む文字列と横方向の範囲（`x`〜`x + w`）、片の書式。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LinePart {
    pub text: String,
    pub x: f32,
    pub w: f32,
    /// 片の文字サイズ（描画画像の画素）。
    #[serde(default)]
    pub size: Option<f32>,
    /// フォント名から判定した片の太さ・斜体。無し：判定不可。
    #[serde(default)]
    pub weight: Option<u16>,
    #[serde(default)]
    pub italic: Option<bool>,
}

/// テキスト層の行を表の罫線（`rules`）の位置でセルごとの行へ分割。
/// 分割後の行の書式はセル内の片から再判定（行全体の書式の他セルへの波及を回避）。
pub fn split_cells(lines: &[PageLine], rules: &Rules) -> Vec<PageLine> {
    lines
        .iter()
        .flat_map(|l| split_by_rules(l, rules))
        .collect()
}

/// 罫線を挟む文字列片の行の分割（セルごとの行へ）。片の無い行・罫線の無い行はそのまま。
fn split_by_rules(line: &PageLine, rules: &Rules) -> Vec<PageLine> {
    let spans = rules.split_spans(line.bbox);
    if spans.len() < 2 || line.parts.len() < 2 {
        return vec![line.clone()];
    }
    let [_, y, _, h] = line.bbox;
    spans
        .iter()
        .filter_map(|&(a, z)| {
            let parts: Vec<&LinePart> = line
                .parts
                .iter()
                .filter(|p| {
                    let c = p.x + p.w / 2.0;
                    c >= a && c <= z
                })
                .collect();
            let text = parts
                .iter()
                .map(|p| p.text.as_str())
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let x0 = parts.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
            let x1 = parts
                .iter()
                .map(|p| p.x + p.w)
                .fold(f32::NEG_INFINITY, f32::max);
            (!text.is_empty() && x1 > x0).then(|| {
                let (size, weight, italic) = font_of(&parts, line);
                PageLine {
                    text,
                    bbox: [x0, y, x1 - x0, h],
                    parts: Vec::new(),
                    size,
                    weight,
                    italic,
                }
            })
        })
        .collect()
}

/// フォント名から判定した太さ・斜体の組。
type FontFace = (Option<u16>, Option<bool>);

/// 片の集合の書式：最大の文字サイズ、主体（文字数の最多）の太さ・斜体。
/// 上付き・下付き等の小さな片は主体の対象外。太さ・斜体の判定不可：無し（画像からの推定値を使用、
/// 他セルの書式の非波及）。文字サイズの判定不可：行全体の値。
fn font_of(parts: &[&LinePart], line: &PageLine) -> (Option<f32>, Option<u16>, Option<bool>) {
    let size = parts
        .iter()
        .filter_map(|p| p.size)
        .filter(|s| s.is_finite() && *s > 0.0)
        .reduce(f32::max)
        .or(line.size);
    let mut fonts: Vec<(FontFace, usize)> = Vec::new();
    for p in parts {
        if p.weight.is_none() && p.italic.is_none() {
            continue;
        }
        if let (Some(s), Some(max)) = (p.size, size) {
            if s < max * 0.85 {
                continue;
            }
        }
        let key = (p.weight, p.italic);
        let chars = p.text.chars().filter(|c| !c.is_whitespace()).count();
        match fonts.iter_mut().find(|(k, _)| *k == key) {
            Some((_, n)) => *n += chars,
            None => fonts.push((key, chars)),
        }
    }
    let main = fonts.iter().max_by_key(|(_, n)| *n).map(|(k, _)| *k);
    match main {
        Some((weight, italic)) => (size, weight, italic),
        None => (size, None, None),
    }
}

/// 要求の付帯情報。
#[derive(Debug, Default, Deserialize)]
pub struct PageMeta {
    /// テキスト層の行。空：OCR で読取り。
    #[serde(default)]
    pub lines: Vec<PageLine>,
    /// 前ページの末尾の原文・訳文（古い順）。翻訳の文脈。
    #[serde(default)]
    pub earlier: Vec<(String, String)>,
    /// 記録先の文書：ファイル単位の履歴（[`crate::document_record`]）へ段落を記録。
    /// 無し：ページ単位の画像の履歴。
    #[serde(default)]
    pub document: Option<DocumentRef>,
}

/// ページの所属する文書。
#[derive(Debug, Clone, Deserialize)]
pub struct DocumentRef {
    /// 文書のファイルのパス（ファイル単位の履歴の識別・名称）。
    pub path: String,
    /// ページ番号（1 始まり）。
    pub page: u32,
    /// 描画時の回転（90 度単位）。履歴からの再表示用。
    #[serde(default)]
    pub turn: i64,
}

/// 受領したページ：描画画像（PNG 等）と付帯情報。
#[derive(Debug)]
pub struct PageRequest<'a> {
    pub meta: PageMeta,
    pub image: &'a [u8],
}

/// 要求の本文の分解。書式：付帯情報（JSON）の長さ（u32、リトルエンディアン）・
/// 付帯情報・画像。
pub fn parse_request(body: &[u8]) -> Result<PageRequest<'_>, String> {
    let head: [u8; 4] = body
        .get(..4)
        .and_then(|b| b.try_into().ok())
        .ok_or("short body")?;
    let len = u32::from_le_bytes(head) as usize;
    let json = body.get(4..4 + len).ok_or("short meta")?;
    let image = &body[4 + len..];
    if image.is_empty() {
        return Err("no image".into());
    }
    let mut meta: PageMeta = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    meta.lines.truncate(MAX_LINES);
    let skip = meta.earlier.len().saturating_sub(MAX_EARLIER);
    meta.earlier.drain(..skip);
    Ok(PageRequest { meta, image })
}

/// テキスト層の行（[`split_cells`] の分割後）を OCR の行へ変換。空文字・寸法なし・画像外の行は除外。
pub fn ocr_lines(lines: &[PageLine], width: u32, height: u32) -> Vec<OcrLine> {
    let (w, h) = (width as f32, height as f32);
    lines
        .iter()
        .filter_map(|l| {
            let text = l.text.trim();
            let [x, y, bw, bh] = l.bbox;
            if text.is_empty() || !(bw > 0.0 && bh > 0.0) || !x.is_finite() || !y.is_finite() {
                return None;
            }
            // 画像内へ切詰め
            let x0 = x.clamp(0.0, w);
            let y0 = y.clamp(0.0, h);
            let x1 = (x + bw).clamp(0.0, w);
            let y1 = (y + bh).clamp(0.0, h);
            if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
                return None;
            }
            Some(OcrLine {
                text: text.to_string(),
                bbox: [x0, y0, x1 - x0, y1 - y0],
                confidence: 1.0,
            })
        })
        .collect()
}

/// テキスト層のフォントの情報（文字サイズ・太さ・斜体）で段落の書式の推定値を置換。
/// 段落の枠内の行のうち文字数の最多の行（段落の主体）の値を採用。判定不可の項目は推定値のまま。
/// 縦書き・該当の行の無い段落は対象外。
pub fn apply_fonts(blocks: &mut [LensBlock], lines: &[PageLine]) {
    for b in blocks.iter_mut().filter(|b| !b.vertical) {
        let [bx, by, bw, bh] = b.bbox;
        let main = lines
            .iter()
            .filter(|l| {
                let (cx, cy) = (l.bbox[0] + l.bbox[2] / 2.0, l.bbox[1] + l.bbox[3] / 2.0);
                cx >= bx && cx <= bx + bw && cy >= by && cy <= by + bh
            })
            .filter(|l| l.size.is_some_and(|s| s.is_finite() && s > 0.0))
            .max_by_key(|l| l.text.chars().filter(|c| !c.is_whitespace()).count());
        let Some(line) = main else { continue };
        let est = b.style.unwrap_or(TextStyle {
            font_px: 0.0,
            weight: if b.bold { 700 } else { 400 },
            stretch: 1.0,
            italic: false,
        });
        b.style = Some(TextStyle {
            font_px: line.size.unwrap_or(est.font_px),
            weight: line
                .weight
                .filter(|w| (100..=900).contains(w))
                .unwrap_or(est.weight),
            italic: line.italic.unwrap_or(est.italic),
            ..est
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(meta: &str, image: &[u8]) -> Vec<u8> {
        let mut b = (meta.len() as u32).to_le_bytes().to_vec();
        b.extend_from_slice(meta.as_bytes());
        b.extend_from_slice(image);
        b
    }

    #[test]
    fn parses_meta_and_image() {
        let b = body(
            r#"{"lines":[{"text":"Hello","bbox":[1,2,30,10]}],"earlier":[["a","あ"]]}"#,
            b"PNG",
        );
        let r = parse_request(&b).unwrap();
        assert_eq!(r.image, b"PNG");
        assert_eq!(r.meta.lines.len(), 1);
        assert_eq!(r.meta.lines[0].text, "Hello");
        assert_eq!(r.meta.earlier, vec![("a".to_string(), "あ".to_string())]);
    }

    #[test]
    fn empty_meta_means_ocr() {
        let b = body("{}", b"x");
        let r = parse_request(&b).unwrap();
        assert!(r.meta.lines.is_empty());
        assert!(r.meta.earlier.is_empty());
    }

    #[test]
    fn rejects_broken_bodies() {
        assert!(parse_request(b"").is_err());
        assert!(parse_request(&[10, 0, 0, 0, b'{']).is_err());
        assert!(parse_request(&body("{}", b"")).is_err());
        assert!(parse_request(&body("{nope", b"x")).is_err());
    }

    #[test]
    fn keeps_only_the_latest_context() {
        let earlier: Vec<String> = (0..40).map(|i| format!(r#"["s{i}","t{i}"]"#)).collect();
        let meta = format!(r#"{{"earlier":[{}]}}"#, earlier.join(","));
        let b = body(&meta, b"x");
        let r = parse_request(&b).unwrap();
        assert_eq!(r.meta.earlier.len(), MAX_EARLIER);
        assert_eq!(r.meta.earlier.last().unwrap().0, "s39");
    }

    #[test]
    fn converts_and_clips_lines() {
        let line = |text: &str, bbox: [f32; 4]| PageLine {
            text: text.into(),
            bbox,
            ..Default::default()
        };
        let got = ocr_lines(
            &[
                line(" Title ", [10.0, 10.0, 100.0, 20.0]),
                line("   ", [10.0, 40.0, 100.0, 20.0]),
                line("flat", [10.0, 70.0, 100.0, 0.0]),
                line("outside", [500.0, 10.0, 50.0, 20.0]),
                line("edge", [180.0, 90.0, 50.0, 20.0]),
                line("nan", [f32::NAN, 0.0, 10.0, 10.0]),
            ],
            200,
            100,
        );
        let texts: Vec<&str> = got.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["Title", "edge"]);
        assert_eq!(got[0].bbox, [10.0, 10.0, 100.0, 20.0]);
        assert_eq!(got[1].bbox, [180.0, 90.0, 20.0, 10.0]);
        assert_eq!(got[0].confidence, 1.0);
    }

    #[test]
    fn splits_lines_at_table_rules() {
        use crate::table_rules::Rule;
        let rule = |pos: f32| Rule {
            pos,
            start: 0.0,
            end: 60.0,
            thick: 1.0,
        };
        let rules = Rules {
            horizontal: vec![],
            vertical: vec![rule(50.0), rule(100.0)],
        };
        let part = |text: &str, x: f32, w: f32, weight: Option<u16>| LinePart {
            text: text.into(),
            x,
            w,
            size: Some(12.0),
            weight,
            italic: weight.map(|_| false),
        };
        // 行全体の主体：太字の見出し。値のセルは標準の太さ。
        let line = PageLine {
            text: "Address 13 Calibration Register".into(),
            bbox: [10.0, 20.0, 180.0, 14.0],
            parts: vec![
                part("Address", 10.0, 35.0, Some(700)),
                part(" 13", 60.0, 20.0, Some(400)),
                part(" Calibration", 110.0, 50.0, None),
                part(" Register", 162.0, 28.0, None),
            ],
            size: Some(12.0),
            weight: Some(700),
            italic: Some(false),
        };
        let cells = split_cells(&[line], &rules);
        let got = ocr_lines(&cells, 200, 100);
        let texts: Vec<&str> = got.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["Address", "13", "Calibration Register"]);
        assert_eq!(got[2].bbox, [110.0, 20.0, 80.0, 14.0]);
        // セルごとの書式：セル内の片から再判定（行全体の太字の非波及）。
        // 書体名の判定不可のセル：無し（画像からの推定値を使用）。
        let weights: Vec<Option<u16>> = cells.iter().map(|c| c.weight).collect();
        assert_eq!(weights, [Some(700), Some(400), None]);
        assert_eq!(cells[2].italic, None);
        assert!(cells.iter().all(|c| c.size == Some(12.0)));
    }

    fn block(bbox: [f32; 4], style: Option<TextStyle>) -> LensBlock {
        LensBlock {
            bbox,
            cell: None,
            fills_cell: false,
            style,
            decorative: false,
            line_height: bbox[3],
            source: "x".into(),
            translation: None,
            colors: None,
            same_language: false,
            from_cache: false,
            align: crate::layout::Align::Left,
            bold: false,
            lines: vec![bbox],
            row_limits: Vec::new(),
            erase: None,
            size_group: None,
            vertical: false,
            ocr: Vec::new(),
        }
    }

    #[test]
    fn the_text_layer_font_replaces_the_image_estimate() {
        let estimate = TextStyle {
            font_px: 19.0,
            weight: 500,
            stretch: 0.7,
            italic: true,
        };
        let mut blocks = [
            block([10.0, 10.0, 200.0, 40.0], Some(estimate)),
            block([10.0, 100.0, 200.0, 20.0], None),
            block([10.0, 200.0, 200.0, 20.0], Some(estimate)),
        ];
        let line =
            |text: &str, y: f32, size: f32, weight: Option<u16>, italic: Option<bool>| PageLine {
                text: text.into(),
                bbox: [10.0, y, 180.0, 18.0],
                size: Some(size),
                weight,
                italic,
                ..Default::default()
            };
        apply_fonts(
            &mut blocks,
            &[
                // 段落 1：主体（文字数の最多）の行の値。
                line("A long paragraph line", 10.0, 21.0, Some(700), Some(false)),
                line("end", 30.0, 12.0, Some(400), Some(true)),
                // 段落 2：推定不可の段落も書式を作成、書体名の判定不可の項目は既定値。
                line("Plain", 101.0, 16.0, None, None),
            ],
        );
        assert_eq!(
            blocks[0].style,
            Some(TextStyle {
                font_px: 21.0,
                weight: 700,
                stretch: 0.7,
                italic: false
            })
        );
        assert_eq!(
            blocks[1].style,
            Some(TextStyle {
                font_px: 16.0,
                weight: 400,
                stretch: 1.0,
                italic: false
            })
        );
        // 段落 3：該当の行無し。推定値のまま。
        assert_eq!(blocks[2].style, Some(estimate));
    }
}
