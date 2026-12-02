//! ファイル翻訳の文書（PDF）の 1 ページ：画面側の描画画像とテキスト層の行の受領。
//!
//! PDF の解析・描画は画面側（文書の読込器）で実施。本体側は描画画像と
//! テキスト層の行（画像の画素座標）を受領し、OCR の代替として配置・翻訳へ使用。
//! テキスト層の無いページ（スキャン画像等）は画像翻訳と同一の経路（OCR）。

use crate::providers::OcrLine;
use serde::Deserialize;

/// PDF ファイルの読込の上限。
pub const MAX_PDF_FILE_BYTES: usize = 200 * 1024 * 1024;

/// 1 ページの行数の上限（異常な文書での処理の長期化を回避）。
const MAX_LINES: usize = 4000;
/// 前ページの文脈（原文・訳文の組）の上限。
const MAX_EARLIER: usize = 16;

/// テキスト層の 1 行（描画画像の画素座標、`bbox` = `[x, y, w, h]`）。
#[derive(Debug, Clone, Deserialize)]
pub struct PageLine {
    pub text: String,
    pub bbox: [f32; 4],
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

/// テキスト層の行を OCR の行へ変換。空文字・寸法なし・画像外の行は除外。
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
}
