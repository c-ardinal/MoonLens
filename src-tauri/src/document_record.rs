//! ファイル翻訳の文書（PDF）のファイル単位の履歴。
//!
//! 文書 1 件・訳文言語 1 件につき履歴 1 行（種別 `document`）。段落を字幕の記録と
//! 同一の行（[`crate::storage::SubtitleLine`]）として保持し、`start_ms`・`end_ms` は
//! ページ番号。ページは翻訳の完了順（表示中のページを優先）に到着し、再翻訳
//! （回転の変更等）は該当ページの段落を置換。

use std::collections::HashMap;
use std::path::Path;

use parking_lot::Mutex;

use crate::document_page::DocumentRef;
use crate::pipeline::CaptureFlowResult;
use crate::storage::{RecordStart, Storage, SubtitleRecord};
use crate::subtitle_record::{text_lines, ExportContent};

/// 文書（パス・訳文言語）ごとの履歴の行。アプリの起動中のみ保持（再起動後は新しい行）。
#[derive(Default)]
pub struct DocumentRecords {
    rows: Mutex<HashMap<(String, String), i64>>,
}

/// 翻訳結果の段落（原文・訳文）。翻訳対象外の段落は訳文なし（表示・出力は原文）。
pub fn paragraphs(result: &CaptureFlowResult) -> Vec<(String, String)> {
    result
        .blocks
        .iter()
        .filter(|b| !b.source.trim().is_empty())
        .map(|b| {
            let translated = if b.same_language {
                String::new()
            } else {
                b.translation.clone().unwrap_or_default()
            };
            (b.source.clone(), translated)
        })
        .collect()
}

impl DocumentRecords {
    /// ページの翻訳結果を文書の履歴へ記録。履歴の無効時・段落なしのページは省略。
    /// 新しい履歴の作成時は保持期間・件数の上限を適用。
    /// 失敗は記録のみ（翻訳結果の表示は継続）。
    pub fn record(
        &self,
        storage: &Storage,
        settings: &crate::settings::schema::StorageSettings,
        doc: &DocumentRef,
        target: &str,
        result: &CaptureFlowResult,
        read: Option<&str>,
    ) {
        if !settings.keep_history {
            return;
        }
        let lines = paragraphs(result);
        let mut rows = self.rows.lock();
        let key = (doc.path.clone(), target.to_string());
        // 記録の無いページ（文字なし）は既存の行のみ更新（空の履歴を作成しない）
        let existing = rows
            .get(&key)
            .copied()
            .filter(|&id| matches!(storage.subtitle_record(id), Ok(Some(_))));
        let id = match existing {
            Some(id) => id,
            None if lines.is_empty() => return,
            None => {
                let name = Path::new(&doc.path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| doc.path.clone());
                let started = storage.begin_record(&RecordStart {
                    kind: crate::pipeline::history_kind::DOCUMENT,
                    model: result.result.used_model.as_deref(),
                    source: &name,
                    source_language: result.source_language.as_deref().unwrap_or(""),
                    target_language: target,
                    conversation: false,
                });
                match started {
                    Ok(id) => {
                        rows.insert(key, id);
                        if let Err(e) = storage.set_history_path(id, &doc.path) {
                            tracing::warn!("document record path failed: {e}");
                        }
                        // 新しい履歴の作成時：保持期間・件数の上限を適用（他の履歴の記録と同一）
                        if let Err(e) =
                            storage.apply_retention(settings.retention_days, settings.max_entries)
                        {
                            tracing::warn!("history retention failed: {e}");
                        }
                        id
                    }
                    Err(e) => {
                        tracing::warn!("document record failed: {e}");
                        return;
                    }
                }
            }
        };
        if let Err(e) = storage.replace_record_page(id, i64::from(doc.page), &lines) {
            tracing::warn!("document page record failed: {e}");
        }
        crate::history_file::keep_page(
            storage,
            id,
            Path::new(&doc.path),
            i64::from(doc.page),
            doc.turn,
            result,
            read,
        );
    }
}

/// 文書の記録のテキスト：ページ単位の見出し（`■ 名称（N ページ）`）と段落（空行区切り）。
/// 画面側の一括翻訳の書出し（`document-text.ts`）と同一の書式。段落の無いページは省略。
pub fn render(record: &SubtitleRecord, content: ExportContent) -> String {
    let mut parts = Vec::new();
    let mut lines = record.lines.iter().peekable();
    while let Some(first) = lines.peek() {
        let page = first.start_ms;
        let mut paras = Vec::new();
        while let Some(l) = lines.next_if(|l| l.start_ms == page) {
            if let Some(rows) = text_lines(l, content) {
                paras.push(rows.join("\n"));
            }
        }
        if paras.is_empty() {
            continue;
        }
        let title = crate::tr!("file:pdf_page_name", name = record.source, page = page);
        parts.push(format!("■ {title}\n\n{}\n", paras.join("\n\n")));
    }
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(original: &str, translated: &str) -> (String, String) {
        (original.to_string(), translated.to_string())
    }

    #[test]
    fn pages_keep_their_order_and_a_page_is_replaced() {
        let s = Storage::open_in_memory().unwrap();
        let id = s
            .begin_record(&RecordStart {
                kind: crate::pipeline::history_kind::DOCUMENT,
                model: None,
                source: "a.pdf",
                source_language: "en",
                target_language: "ja",
                conversation: false,
            })
            .unwrap();
        s.replace_record_page(id, 3, &[line("c", "ハ")]).unwrap();
        s.replace_record_page(id, 1, &[line("a", "イ"), line("a2", "イ2")])
            .unwrap();
        s.replace_record_page(id, 2, &[line("b", "ロ")]).unwrap();
        s.replace_record_page(id, 1, &[line("A", "い")]).unwrap();
        let r = s.subtitle_record(id).unwrap().unwrap();
        let got: Vec<(i64, i64, &str)> = r
            .lines
            .iter()
            .map(|l| (l.seq, l.start_ms, l.original.as_str()))
            .collect();
        assert_eq!(got, vec![(0, 1, "A"), (1, 2, "b"), (2, 3, "c")]);
        let row = s.entry(id).unwrap().unwrap();
        assert_eq!(row.kind, "document");
        assert_eq!(row.result_text.as_deref(), Some("い\nロ\nハ"));
    }

    #[test]
    fn renders_pages_under_headings() {
        let s = Storage::open_in_memory().unwrap();
        let id = s
            .begin_record(&RecordStart {
                kind: crate::pipeline::history_kind::DOCUMENT,
                model: None,
                source: "a.pdf",
                source_language: "en",
                target_language: "ja",
                conversation: false,
            })
            .unwrap();
        s.replace_record_page(id, 1, &[line("Hello", "こんにちは"), line("MoonLens", "")])
            .unwrap();
        s.replace_record_page(id, 2, &[line("Bye", "さようなら")])
            .unwrap();
        let r = s.subtitle_record(id).unwrap().unwrap();
        let text = render(&r, ExportContent::Translated);
        let heads: Vec<&str> = text.lines().filter(|l| l.starts_with("■ ")).collect();
        assert_eq!(heads.len(), 2);
        assert!(text.contains("こんにちは\n\nMoonLens\n"));
        assert!(render(&r, ExportContent::Both).contains("Hello\nこんにちは"));
    }

    #[test]
    fn previews_cut_long_texts_and_restore_refuses_them() {
        let s = Storage::open_in_memory().unwrap();
        let long = "あ".repeat(1000);
        s.append("text", Some(&long), Some("short"), None, false, None)
            .unwrap();
        let rows = s.recent_previews(10, 400).unwrap();
        assert_eq!(
            rows[0].source_text.as_deref().map(|t| t.chars().count()),
            Some(400)
        );
        assert_eq!(rows[0].result_text.as_deref(), Some("short"));
        assert!(rows[0].truncated);
        let found = s.search_previews("short", 10, 400).unwrap();
        assert!(found[0].truncated);
        let full = s.entry(rows[0].id).unwrap().unwrap();
        assert!(!full.truncated);
        assert_eq!(full.source_text.as_deref(), Some(long.as_str()));
        assert!(s.restore(&rows[0]).is_err());
    }
}
