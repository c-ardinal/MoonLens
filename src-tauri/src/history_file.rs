//! ファイル翻訳の履歴の再表示：翻訳時のファイル・ページの結果の保存と読出し。
//!
//! 画像（種別 `image`）・文書（`document`）の行は翻訳元のファイルのパス
//! （`image_path`）とページ単位の翻訳結果（[`HistoryPage`]）を保持。音声・動画
//! （`file_subtitle`）の行はパスのみ（字幕は記録の時刻付き行）。再表示は再翻訳なし。
//! ファイルの移動・削除・変更後、パスの無い旧行は対象外（履歴の文字のみ）。

use std::collections::HashMap;
use std::path::Path;
use std::time::UNIX_EPOCH;

use parking_lot::Mutex;

use crate::pipeline::{history_kind, CaptureFlowResult};
use crate::storage::{HistoryPage, Storage, SubtitleRecord};
use crate::tr;

/// ファイルの同一性の目安：大きさ・更新日時（ミリ秒）。読取り不可は `None`。
pub fn stamp(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis());
    Some(format!("{}:{modified}", meta.len()))
}

/// ファイル翻訳で読み込んだファイルの読込時の同一性の目安（パス単位、最新の読込）。
/// 翻訳の対象は読込時の内容のため、保存時は読込時の目安を使用。
#[derive(Default)]
pub struct ReadStamps {
    stamps: Mutex<HashMap<String, String>>,
}

impl ReadStamps {
    /// 読込の直前の目安を記録（読込中の変更は次回の読込まで検出不可）。
    pub fn remember(&self, path: &str) {
        if let Some(s) = stamp(Path::new(path)) {
            self.stamps.lock().insert(path.to_string(), s);
        }
    }

    /// パスの読込時の目安。
    pub fn of(&self, path: &str) -> Option<String> {
        self.stamps.lock().get(path).cloned()
    }
}

/// ページの翻訳結果を行 `id` へ保存（同一ページは置換）。`read`：読込時の目安
/// （読込後にファイルが変更済みの場合は保存なし：変更後の内容と結果の不一致を回避）。
/// 失敗は記録のみ。
pub fn keep_page(
    storage: &Storage,
    id: i64,
    path: &Path,
    page: i64,
    turn: i64,
    result: &CaptureFlowResult,
    read: Option<&str>,
) {
    let Some(stamp) = stamp(path) else {
        return;
    };
    if read.is_some_and(|r| r != stamp) {
        return;
    }
    let result = match serde_json::to_string(result) {
        Ok(json) => json,
        Err(e) => {
            tracing::warn!("history page encode failed: {e}");
            return;
        }
    };
    let page = HistoryPage {
        page,
        turn,
        stamp,
        result,
    };
    if let Err(e) = storage.put_history_page(id, &page) {
        tracing::warn!("history page record failed: {e}");
    }
}

/// 音声・動画の行：翻訳元のファイルの同一性の目安を保存（ページ 0、結果なし）。
/// 再表示時の変更の検出用（字幕の時刻は元のファイルの時刻）。失敗は記録のみ。
pub fn keep_identity(storage: &Storage, id: i64, path: &Path) {
    let Some(stamp) = stamp(path) else {
        return;
    };
    let page = HistoryPage {
        page: 0,
        turn: 0,
        stamp,
        result: String::new(),
    };
    if let Err(e) = storage.put_history_page(id, &page) {
        tracing::warn!("history file identity failed: {e}");
    }
}

/// 画像の行の原文・訳文（ブロック単位、空行区切り）。原文なしは `None`。
pub fn image_texts(result: &CaptureFlowResult) -> Option<(String, String)> {
    let blocks: Vec<_> = result
        .blocks
        .iter()
        .filter(|b| !b.source.trim().is_empty())
        .collect();
    if blocks.is_empty() {
        return None;
    }
    let source = blocks
        .iter()
        .map(|b| b.source.as_str())
        .collect::<Vec<_>>()
        .join(crate::layout::BLOCK_SEPARATOR);
    let translated = blocks
        .iter()
        .map(|b| match (&b.translation, b.same_language) {
            (Some(t), false) if !t.is_empty() => t.as_str(),
            _ => b.source.as_str(),
        })
        .collect::<Vec<_>>()
        .join(crate::layout::BLOCK_SEPARATOR);
    Some((source, translated))
}

/// 要求のヘッダーの値（UTF-8 のパーセント符号化）の復元。不正な値は `None`。
pub fn decode_header(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// 再表示の対象：画像・文書（ページの結果）、音声・動画（字幕の記録）。
#[derive(Debug)]
pub enum Reopen {
    Sheet {
        path: String,
        pages: Vec<HistoryPage>,
    },
    Media {
        path: String,
        record: SubtitleRecord,
    },
}

/// 行 `id` の再表示の対象。対象外（パス・結果なし、ファイルの移動・削除・変更）は
/// 理由の文言。
pub fn reopen(storage: &Storage, id: i64) -> Result<Reopen, String> {
    let unavailable = || tr!("history:reopen_unavailable");
    let entry = storage
        .entry(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(unavailable)?;
    let path = entry
        .image_path
        .filter(|p| !p.is_empty())
        .ok_or_else(unavailable)?;
    let Some(now) = stamp(Path::new(&path)) else {
        return Err(tr!("history:reopen_file_missing", path = path));
    };
    match entry.kind.as_str() {
        history_kind::FILE_SUBTITLE => {
            let record = storage
                .subtitle_record(id)
                .map_err(|e| e.to_string())?
                .filter(|r| !r.lines.is_empty())
                .ok_or_else(unavailable)?;
            // 同一性の目安の無い行は対象外（変更後のファイルへの誤った字幕の適用を回避）
            let kept = storage.history_pages(id).map_err(|e| e.to_string())?;
            let Some(identity) = kept.first() else {
                return Err(unavailable());
            };
            if identity.stamp != now {
                return Err(tr!("history:reopen_file_changed", path = path));
            }
            Ok(Reopen::Media { path, record })
        }
        history_kind::IMAGE | history_kind::DOCUMENT => {
            let pages = storage.history_pages(id).map_err(|e| e.to_string())?;
            if pages.is_empty() {
                return Err(unavailable());
            }
            if pages.iter().any(|p| p.stamp != now) {
                return Err(tr!("history:reopen_file_changed", path = path));
            }
            Ok(Reopen::Sheet { path, pages })
        }
        _ => Err(unavailable()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_values_decode_from_percent_encoding() {
        assert_eq!(
            decode_header("C%3A%5Cdocs%5C%E7%8C%AB.png").as_deref(),
            Some("C:\\docs\\猫.png")
        );
        assert_eq!(decode_header("plain").as_deref(), Some("plain"));
        assert_eq!(decode_header("%E7%8C"), None);
        assert_eq!(decode_header("%zz"), None);
        assert_eq!(decode_header("%4"), None);
    }

    fn image_row(s: &Storage, path: &Path) -> i64 {
        let id = s
            .append(
                history_kind::IMAGE,
                Some("a"),
                Some("イ"),
                None,
                false,
                None,
            )
            .unwrap();
        s.set_history_path(id, &path.to_string_lossy()).unwrap();
        id
    }

    fn result() -> CaptureFlowResult {
        CaptureFlowResult {
            intent: crate::providers::Intent::Text,
            source_text: None,
            result: crate::pipeline::TaskResult {
                task: "translate".into(),
                output: crate::providers::TaskOutput::Text(String::new()),
                used_provider: "test".into(),
                used_model: None,
                via_cloud: false,
                latency_ms: 1,
                fallback_reasons: vec![],
            },
            source_rect: None,
            blocks: vec![],
            image_size: Some([10, 10]),
            source_language: Some("en".into()),
            target_language: Some("ja".into()),
            app: None,
            earlier: vec![],
            on_screen: vec![],
            timing: Default::default(),
        }
    }

    #[test]
    fn a_kept_image_opens_again_until_its_file_changes_or_goes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("猫.png");
        std::fs::write(&path, b"one").unwrap();
        let s = Storage::open_in_memory().unwrap();
        let id = image_row(&s, &path);
        // No page kept yet: nothing to show without translating.
        assert!(reopen(&s, id).is_err());
        // Changed after it was read: the result is of the old content.
        keep_page(&s, id, &path, 0, 1, &result(), Some("0:0"));
        assert!(reopen(&s, id).is_err());
        let read = stamp(&path).unwrap();
        keep_page(&s, id, &path, 0, 1, &result(), Some(&read));
        match reopen(&s, id).unwrap() {
            Reopen::Sheet { path: p, pages } => {
                assert_eq!(p, path.to_string_lossy());
                assert_eq!(pages.len(), 1);
                assert_eq!(pages[0].turn, 1);
                let back: serde_json::Value = serde_json::from_str(&pages[0].result).unwrap();
                assert_eq!(back["target_language"], "ja");
            }
            other => panic!("expected a sheet, got {other:?}"),
        }
        std::fs::write(&path, b"changed").unwrap();
        assert!(reopen(&s, id).is_err());
        std::fs::remove_file(&path).unwrap();
        assert!(reopen(&s, id).is_err());
    }

    fn media_row(s: &Storage, path: &Path) -> i64 {
        let id = s
            .begin_record(&crate::storage::RecordStart {
                kind: history_kind::FILE_SUBTITLE,
                model: None,
                source: "talk.mp4",
                source_language: "en",
                target_language: "ja",
                conversation: false,
            })
            .unwrap();
        s.append_subtitle_line(id, 0, 1500, "hi", "やあ").unwrap();
        s.set_history_path(id, &path.to_string_lossy()).unwrap();
        id
    }

    #[test]
    fn media_opens_again_only_while_its_file_is_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("talk.mp4");
        std::fs::write(&path, b"one").unwrap();
        let s = Storage::open_in_memory().unwrap();
        let id = media_row(&s, &path);
        // Without the identity kept, the file cannot be told unchanged.
        assert!(reopen(&s, id).is_err());
        keep_identity(&s, id, &path);
        assert!(matches!(reopen(&s, id), Ok(Reopen::Media { .. })));
        std::fs::write(&path, b"replaced").unwrap();
        assert!(reopen(&s, id).is_err());
    }

    #[test]
    fn rows_without_a_file_do_not_open() {
        let s = Storage::open_in_memory().unwrap();
        let id = s
            .append(
                history_kind::IMAGE,
                Some("a"),
                Some("イ"),
                None,
                false,
                None,
            )
            .unwrap();
        assert!(reopen(&s, id).is_err());
        assert!(reopen(&s, 404).is_err());
    }
}
