//! History records of live-subtitle runs.
//!
//! [`Recorder`] watches the [`SubtitleEvent`]s of one recognition run and
//! saves them through [`Storage`] as one history row with timed lines.
//! The render functions turn a record into SRT or plain text for export.

use std::sync::Arc;

use parking_lot::Mutex;
use serde::Deserialize;

use crate::settings::SettingsStore;
use crate::storage::{Storage, SubtitleLine, SubtitleRecord};
use crate::subtitle::SubtitleEvent;
use crate::subtitle_revise::Revision;

/// Saves the lines of one run. The record is created at the first chunk,
/// so a run that recognized nothing leaves no history row.
pub struct Recorder {
    storage: Arc<Storage>,
    settings: Arc<SettingsStore>,
    /// The run is a face-to-face conversation (see [`Recorder::languages`]).
    conversation: bool,
    /// Languages of a run that does not follow the settings.
    fixed: Option<(String, String)>,
    /// Lines come from loops that run side by side (a video call: one
    /// per person) and finish in any order: each keeps the time it was
    /// heard at, and may overlap the line before.
    concurrent: bool,
    /// History kind of the record (`pipeline::history_kind`).
    kind: &'static str,
    /// The file the run translates (a file job), kept with the record so
    /// the file page can show it again.
    path: Option<String>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    source: String,
    /// History id once the record exists.
    id: Option<i64>,
    /// Source and target language the record was created with.
    languages: (String, String),
    /// End of the previous line; the next line never starts before it.
    last_end_ms: i64,
    /// Event id of every saved line, in line order: where a later
    /// [`SubtitleEvent::Revised`] finds the lines it replaces. `None`
    /// for a line this run no longer knows (see [`State::forget`]).
    line_ids: Vec<Option<u64>>,
    /// The record names the model that translated it: the first line
    /// translated by a named model sets it.
    has_model: bool,
}

impl State {
    /// The record's lines were replaced from outside the run (a
    /// re-translation from the history page): `len` lines no event id
    /// names any more. Their corrections are dropped.
    fn forget(&mut self, len: usize) {
        self.line_ids = vec![None; len];
    }
}

impl Recorder {
    pub fn new(storage: Arc<Storage>, settings: Arc<SettingsStore>) -> Self {
        Self {
            storage,
            settings,
            conversation: false,
            fixed: None,
            concurrent: false,
            kind: crate::pipeline::history_kind::SUBTITLE,
            path: None,
            state: Mutex::new(State::default()),
        }
    }

    /// The run is a face-to-face conversation.
    pub fn conversation(mut self, conversation: bool) -> Self {
        self.conversation = conversation;
        self
    }

    /// The lines come from loops that run side by side (see
    /// [`Recorder::concurrent`]'s field).
    pub fn concurrent(mut self, concurrent: bool) -> Self {
        self.concurrent = concurrent;
        self
    }

    /// The record's history kind (a file job: `FILE_SUBTITLE`).
    pub fn kind(mut self, kind: &'static str) -> Self {
        self.kind = kind;
        self
    }

    /// The file the run translates (a file job).
    pub fn path(mut self, path: &str) -> Self {
        self.path = Some(path.to_string());
        self
    }

    /// The run keeps the languages it started with (a file job), whatever
    /// the settings become meanwhile.
    pub fn languages_fixed(mut self, source: &str, target: &str) -> Self {
        self.fixed = Some((source.to_string(), target.to_string()));
        self
    }

    /// Source and target language of the record: those the chunk was
    /// translated with (`chunk`), else the settings. A conversation goes
    /// both ways; its record names the direction the user reads: from
    /// the other person's language into their own.
    fn languages(
        &self,
        s: &crate::settings::Settings,
        chunk: Option<&(String, String)>,
    ) -> (String, String) {
        if let Some(fixed) = &self.fixed {
            return fixed.clone();
        }
        if let Some(languages) = chunk {
            return languages.clone();
        }
        if self.conversation {
            let pair = crate::conversation::Pair::from_settings(&s.subtitle);
            return (pair.partner, pair.own);
        }
        (
            s.subtitle.source_language.clone(),
            s.subtitle.target_language.clone(),
        )
    }

    /// Feed every event of the run, in order. Storage errors are logged
    /// and never reach the caller: subtitles keep running without history.
    pub fn observe(&self, event: &SubtitleEvent) {
        match event {
            SubtitleEvent::Started { device, .. } => {
                *self.state.lock() = State {
                    source: device.clone(),
                    ..State::default()
                };
            }
            SubtitleEvent::Chunk {
                id,
                original,
                translated,
                at_ms,
                duration_ms,
                record,
                model,
                ..
            } => self.record_chunk(
                *id,
                (original, translated),
                *at_ms,
                *duration_ms,
                record.as_ref(),
                model.as_deref(),
            ),
            SubtitleEvent::Revised(revision) => self.record_revision(revision),
            SubtitleEvent::Stopped
            | SubtitleEvent::Status { .. }
            | SubtitleEvent::Candidate { .. }
            | SubtitleEvent::Error { .. } => {}
        }
    }

    /// A corrected sentence takes the place of the saved lines it was
    /// recognized in, and only when every one of them was saved: with
    /// history off for part of the sentence, its correction would bring
    /// that part in.
    fn record_revision(&self, revision: &Revision) {
        let mut st = self.state.lock();
        let Some(id) = st.id else { return };
        let at = |event: &u64| st.line_ids.iter().position(|l| *l == Some(*event));
        let mut found: Vec<usize> = revision.replaces.iter().filter_map(at).collect();
        found.sort_unstable();
        let Some(&first) = found.first() else {
            return;
        };
        if found.len() < revision.replaces.len() {
            // The start of the next sentence stays in the last line of
            // this one, where no event id names it: that sentence goes
            // uncorrected too, rather than being saved twice.
            return;
        }
        let lines = [
            Some((revision.id, &revision.original, &revision.translated)),
            (revision.rest.as_ref()).map(|r| (r.id, &r.original, &r.translated)),
        ];
        // An empty sentence is a blocked one: its lines just go.
        let lines: Vec<_> = lines
            .into_iter()
            .flatten()
            .filter(|(_, original, _)| !original.is_empty())
            .collect();
        let texts: Vec<(&str, &str)> = lines
            .iter()
            .map(|(_, original, translated)| (original.as_str(), translated.as_str()))
            .collect();
        let known = st.line_ids.len();
        // Only the replaced lines go: in a video call the other person's
        // lines may lie between them, and stay.
        let seqs: Vec<i64> = found.iter().map(|&at| at as i64).collect();
        match self.storage.revise_subtitle_lines(id, &seqs, &texts, known) {
            Ok(()) => {
                let mut ids = Vec::with_capacity(known);
                for (at, event) in st.line_ids.iter().enumerate() {
                    if at == first {
                        ids.extend(lines.iter().map(|(event, ..)| Some(*event)));
                    } else if found.binary_search(&at).is_err() {
                        ids.push(*event);
                    }
                }
                st.line_ids = ids;
            }
            Err(e) => {
                tracing::warn!("subtitle history: revising lines failed: {e:#}");
                if let Ok(Some(record)) = self.storage.subtitle_record(id) {
                    st.forget(record.lines.len());
                }
            }
        }
    }

    fn record_chunk(
        &self,
        event: u64,
        (original, translated): (&str, &str),
        at_ms: u64,
        duration_ms: u64,
        record: Option<&(String, String)>,
        model: Option<&str>,
    ) {
        // Checked for every line, like every other history write:
        // turning history off stops the run in progress from saving too.
        let settings = self.settings.snapshot();
        if !settings.storage.keep_history {
            return;
        }
        let mut st = self.state.lock();
        // One record holds one language pair (a later re-translation
        // uses it for every line): a change starts the next record.
        let languages = self.languages(&settings, record);
        if st.id.is_some() && st.languages != languages {
            st.id = None;
            st.line_ids.clear();
        }
        let Some(id) = st
            .id
            .or_else(|| self.begin(&mut st, &settings, languages, model))
        else {
            return;
        };
        // The model of the translation that came back, not the first of
        // the configured chain (a fallback may have translated it).
        if let (false, Some(model)) = (st.has_model, model) {
            match self.storage.set_record_model(id, model) {
                Ok(()) => st.has_model = true,
                Err(e) => tracing::warn!("subtitle history: saving the model failed: {e:#}"),
            }
        }
        let end = i64::try_from(at_ms).unwrap_or(i64::MAX);
        let heard = end.saturating_sub(i64::try_from(duration_ms).unwrap_or(i64::MAX));
        let start = if self.concurrent {
            heard
        } else {
            heard.max(st.last_end_ms)
        };
        let end = end.max(start.saturating_add(1));
        match self
            .storage
            .append_subtitle_line(id, start, end, original, translated)
        {
            Ok(line) => {
                st.last_end_ms = end;
                if usize::try_from(line.seq) != Ok(st.line_ids.len()) {
                    st.forget(usize::try_from(line.seq).unwrap_or_default());
                }
                st.line_ids.push(Some(event));
            }
            Err(e) => tracing::warn!("subtitle history: appending a line failed: {e:#}"),
        }
    }

    /// Create the record, then apply the retention settings like every
    /// other history write.
    fn begin(
        &self,
        st: &mut State,
        s: &crate::settings::Settings,
        languages: (String, String),
        model: Option<&str>,
    ) -> Option<i64> {
        let id = match self.storage.begin_record(&crate::storage::RecordStart {
            kind: self.kind,
            model,
            source: &st.source,
            source_language: &languages.0,
            target_language: &languages.1,
            conversation: self.conversation,
        }) {
            Ok(id) => id,
            Err(e) => {
                tracing::warn!("subtitle history: creating the record failed: {e:#}");
                return None;
            }
        };
        st.id = Some(id);
        if let Some(path) = &self.path {
            if let Err(e) = self.storage.set_history_path(id, path) {
                tracing::warn!("subtitle history: naming the file failed: {e:#}");
            }
            crate::history_file::keep_identity(&self.storage, id, std::path::Path::new(path));
        }
        st.languages = languages;
        st.has_model = model.is_some();
        if let Err(e) = self
            .storage
            .apply_retention(s.storage.retention_days, s.storage.max_entries)
        {
            tracing::warn!("history retention failed: {e}");
        }
        Some(id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Srt,
    Txt,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Txt => "txt",
        }
    }
}

/// Which text of a line an export carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportContent {
    Translated,
    Original,
    /// The original line, then the translated one.
    Both,
}

pub fn render(record: &SubtitleRecord, format: ExportFormat, content: ExportContent) -> String {
    match format {
        ExportFormat::Srt => render_srt(&record.lines, content),
        ExportFormat::Txt => render_text(&record.lines, content),
    }
}

/// SRT cues, numbered from 1 without gaps. Lines with no text to show
/// are skipped.
pub fn render_srt(lines: &[SubtitleLine], content: ExportContent) -> String {
    let cues = lines
        .iter()
        .filter_map(|l| Some((l, text_lines(l, content)?)));
    let mut out = Vec::new();
    for (index, (line, text)) in cues.enumerate() {
        out.push(format!(
            "{}\n{} --> {}\n{}\n",
            index + 1,
            srt_time(line.start_ms),
            srt_time(line.end_ms),
            text.join("\n")
        ));
    }
    out.join("\n")
}

/// Plain text: one line per cue (`both`: original, translation and a
/// blank line).
pub fn render_text(lines: &[SubtitleLine], content: ExportContent) -> String {
    let blocks: Vec<String> = lines
        .iter()
        .filter_map(|l| text_lines(l, content))
        .map(|text| match content {
            ExportContent::Both => format!("{}\n", text.join("\n")),
            _ => format!("{}\n", text.join(" ")),
        })
        .collect();
    match content {
        ExportContent::Both => blocks.join("\n"),
        _ => blocks.concat(),
    }
}

/// The text of a line for `content`, as non-empty trimmed rows. The
/// other text stands in for an empty one; `None` when neither has any.
pub(crate) fn text_lines(line: &SubtitleLine, content: ExportContent) -> Option<Vec<String>> {
    let rows = |text: &str| -> Vec<String> {
        text.lines()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (original, translated) = (rows(&line.original), rows(&line.translated));
    let chosen = match content {
        ExportContent::Translated if !translated.is_empty() => translated,
        ExportContent::Translated => original,
        ExportContent::Original if !original.is_empty() => original,
        ExportContent::Original => translated,
        ExportContent::Both => [original, translated].concat(),
    };
    (!chosen.is_empty()).then_some(chosen)
}

fn srt_time(ms: i64) -> String {
    let ms = ms.max(0);
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// Default name offered by the save dialog, from the row's creation time
/// in local time: `moonlens-字幕-20250131-0942.srt`.
pub fn export_file_name(created_at: i64, format: ExportFormat) -> String {
    file_name_at(local_time(created_at), format)
}

/// [`export_file_name`] for a history row without a subtitle record:
/// `moonlens-履歴-20250131-0942.txt`.
pub fn entry_file_name(created_at: i64) -> String {
    crate::tr!(
        "subtitle-record:moonlens_history_time_ext",
        time = local_time(created_at).format("%Y%m%d-%H%M"),
        ext = ExportFormat::Txt.extension()
    )
}

fn local_time(created_at: i64) -> chrono::NaiveDateTime {
    chrono::DateTime::from_timestamp(created_at, 0)
        .unwrap_or_default()
        .with_timezone(&chrono::Local)
        .naive_local()
}

/// Text export of a history row without a subtitle record (window, image,
/// text, QR): the chosen text, both separated by a blank line.
pub fn render_entry(source: Option<&str>, result: Option<&str>, content: ExportContent) -> String {
    let parts: Vec<&str> = match content {
        ExportContent::Translated => vec![result.unwrap_or_default()],
        ExportContent::Original => vec![source.unwrap_or_default()],
        ExportContent::Both => vec![source.unwrap_or_default(), result.unwrap_or_default()],
    };
    let parts: Vec<&str> = parts.into_iter().filter(|t| !t.is_empty()).collect();
    if parts.is_empty() {
        return String::new();
    }
    format!("{}\n", parts.join("\n\n"))
}

/// Several exported rows in one file: each piece ends with a newline, so
/// joining with one more leaves a blank line between rows. Empty pieces
/// (a row without the chosen text) are skipped.
pub fn join_exports(pieces: &[String]) -> String {
    pieces
        .iter()
        .filter(|p| !p.trim().is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n")
}

fn file_name_at(at: chrono::NaiveDateTime, format: ExportFormat) -> String {
    crate::tr!(
        "subtitle-record:moonlens_subtitles_time_ext",
        time = at.format("%Y%m%d-%H%M"),
        ext = format.extension()
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn several_rows_join_with_a_blank_line() {
        let pieces = [
            super::render_entry(Some("A"), Some("あ"), super::ExportContent::Both),
            super::render_entry(Some("B"), None, super::ExportContent::Translated),
            super::render_entry(Some("C"), Some("し"), super::ExportContent::Translated),
        ];
        assert_eq!(super::join_exports(&pieces), "A\n\nあ\n\nし\n");
    }

    #[test]
    fn a_plain_entry_exports_the_chosen_text() {
        let (src, res) = (Some("Hello\nWorld"), Some("こんにちは\n世界"));
        assert_eq!(
            render_entry(src, res, ExportContent::Translated),
            "こんにちは\n世界\n"
        );
        assert_eq!(
            render_entry(src, res, ExportContent::Original),
            "Hello\nWorld\n"
        );
        assert_eq!(
            render_entry(src, res, ExportContent::Both),
            "Hello\nWorld\n\nこんにちは\n世界\n"
        );
        // QR: no source; an empty side is left out.
        assert_eq!(
            render_entry(None, Some("https://a"), ExportContent::Both),
            "https://a\n"
        );
        assert_eq!(render_entry(None, Some("x"), ExportContent::Original), "");
        assert!(entry_file_name(1_700_000_000).starts_with("moonlens-履歴-"));
    }

    use super::*;
    use crate::audio::AudioSource;
    use crate::subtitle::Phase;

    fn line(start_ms: i64, end_ms: i64, original: &str, translated: &str) -> SubtitleLine {
        SubtitleLine {
            seq: 0,
            start_ms,
            end_ms,
            original: original.into(),
            translated: translated.into(),
        }
    }

    fn chunk(original: &str, translated: &str, at_ms: u64, duration_ms: u64) -> SubtitleEvent {
        numbered(0, original, translated, at_ms, duration_ms)
    }

    fn numbered(
        id: u64,
        original: &str,
        translated: &str,
        at_ms: u64,
        duration_ms: u64,
    ) -> SubtitleEvent {
        SubtitleEvent::Chunk {
            id,
            original: original.into(),
            translated: translated.into(),
            at_ms,
            duration_ms,
            speaker: None,
            language: "ja".into(),
            record: None,
            model: None,
        }
    }

    struct Fixture {
        storage: Arc<Storage>,
        settings: Arc<SettingsStore>,
        recorder: Recorder,
        _dir: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let settings = Arc::new(SettingsStore::load_from(dir.path().join("config.toml")).unwrap());
        let recorder = Recorder::new(storage.clone(), settings.clone());
        Fixture {
            storage,
            settings,
            recorder,
            _dir: dir,
        }
    }

    fn only_record(storage: &Storage) -> SubtitleRecord {
        let rows = storage.recent(10).unwrap();
        assert_eq!(rows.len(), 1, "exactly one history row");
        storage.subtitle_record(rows[0].id).unwrap().unwrap()
    }

    #[test]
    fn the_record_names_the_model_that_translated_its_lines() {
        let f = fixture();
        let with_model = |id, original: &str, translated: &str, at, model: Option<&str>| {
            let mut ev = numbered(id, original, translated, at, 2_000);
            if let SubtitleEvent::Chunk { model: m, .. } = &mut ev {
                *m = model.map(str::to_string);
            }
            ev
        };
        f.recorder.observe(&SubtitleEvent::Started {
            device: "mic".into(),
            source: AudioSource::System,
        });
        // The first translation failed: no model is known yet.
        f.recorder
            .observe(&with_model(0, "Hello.", "", 2_000, None));
        let id = f.storage.recent(1).unwrap()[0].id;
        assert_eq!(f.storage.entry(id).unwrap().unwrap().model, None);
        // The model that answered (a fallback, say) is the one recorded,
        // and later lines do not change it.
        f.recorder
            .observe(&with_model(1, "Bye.", "さようなら。", 4_000, Some("B")));
        f.recorder
            .observe(&with_model(2, "Yes.", "はい。", 6_000, Some("C")));
        assert_eq!(
            f.storage.entry(id).unwrap().unwrap().model.as_deref(),
            Some("B")
        );
    }

    #[test]
    fn a_run_becomes_one_record_and_exports_as_srt() {
        let f = fixture();
        for ev in [
            SubtitleEvent::Started {
                device: "スピーカー (Realtek)".into(),
                source: AudioSource::System,
            },
            SubtitleEvent::Status {
                phase: Phase::Recognizing,
            },
            chunk("Hello there.", "こんにちは。", 3_000, 3_000),
            SubtitleEvent::Status {
                phase: Phase::Waiting,
            },
            // The lookback overlaps the previous chunk: start is clamped.
            chunk("How are you?", "お元気ですか。", 6_500, 3_800),
            // Translation failed.
            chunk("See you.", "", 83_000, 2_000),
            SubtitleEvent::Stopped,
        ] {
            f.recorder.observe(&ev);
        }
        let rec = only_record(&f.storage);
        assert_eq!(rec.source, "スピーカー (Realtek)");
        assert_eq!(rec.lines.len(), 3);
        let row = f.storage.entry(rec.history_id).unwrap().unwrap();
        assert_eq!(row.kind, "subtitle");
        assert_eq!(
            row.source_text.as_deref(),
            Some("Hello there.\nHow are you?\nSee you.")
        );
        assert_eq!(
            row.result_text.as_deref(),
            Some("こんにちは。\nお元気ですか。")
        );
        assert_eq!(
            render(&rec, ExportFormat::Srt, ExportContent::Translated),
            "1\n00:00:00,000 --> 00:00:03,000\nこんにちは。\n\n\
             2\n00:00:03,000 --> 00:00:06,500\nお元気ですか。\n\n\
             3\n00:01:21,000 --> 00:01:23,000\nSee you.\n"
        );
    }

    #[test]
    fn a_run_that_recognized_nothing_leaves_no_history_row() {
        let f = fixture();
        for ev in [
            SubtitleEvent::Started {
                device: "mic".into(),
                source: AudioSource::System,
            },
            SubtitleEvent::Status {
                phase: Phase::Waiting,
            },
            SubtitleEvent::Error {
                message: "x".into(),
            },
            SubtitleEvent::Stopped,
        ] {
            f.recorder.observe(&ev);
        }
        assert!(f.storage.recent(10).unwrap().is_empty());
    }

    #[test]
    fn history_off_records_nothing() {
        let f = fixture();
        let mut s = (*f.settings.snapshot()).clone();
        s.storage.keep_history = false;
        f.settings.save(s).unwrap();
        f.recorder.observe(&SubtitleEvent::Started {
            device: "mic".into(),
            source: AudioSource::System,
        });
        f.recorder.observe(&chunk("a", "b", 1000, 1000));
        assert!(f.storage.recent(10).unwrap().is_empty());
    }

    #[test]
    fn turning_history_off_stops_a_run_in_progress_from_saving() {
        let f = fixture();
        f.recorder.observe(&SubtitleEvent::Started {
            device: "mic".into(),
            source: AudioSource::System,
        });
        f.recorder.observe(&chunk("kept", "保持", 1000, 1000));
        let mut s = (*f.settings.snapshot()).clone();
        s.storage.keep_history = false;
        f.settings.save(s).unwrap();
        f.recorder.observe(&chunk("private", "非保存", 2000, 1000));
        let rec = only_record(&f.storage);
        assert_eq!(rec.lines.len(), 1);
        assert_eq!(rec.lines[0].original, "kept");
    }

    #[test]
    fn languages_come_from_the_settings_at_creation() {
        let f = fixture();
        let mut s = (*f.settings.snapshot()).clone();
        s.subtitle.source_language = "en".into();
        s.subtitle.target_language = "ja".into();
        f.settings.save(s).unwrap();
        f.recorder.observe(&SubtitleEvent::Started {
            device: "mic".into(),
            source: AudioSource::System,
        });
        f.recorder.observe(&chunk("a", "b", 1000, 1000));
        let rec = only_record(&f.storage);
        assert_eq!(
            (rec.source_language.as_str(), rec.target_language.as_str()),
            ("en", "ja")
        );
    }

    #[test]
    fn fixed_languages_outlast_a_change_of_the_settings() {
        let f = fixture();
        let recorder =
            Recorder::new(f.storage.clone(), f.settings.clone()).languages_fixed("en", "ja");
        recorder.observe(&SubtitleEvent::Started {
            device: "talk.mp4".into(),
            source: AudioSource::System,
        });
        recorder.observe(&chunk("a", "b", 1000, 1000));
        let mut s = (*f.settings.snapshot()).clone();
        s.subtitle.source_language = "ko".into();
        s.subtitle.target_language = "en".into();
        f.settings.save(s).unwrap();
        recorder.observe(&chunk("c", "d", 2000, 1000));
        let rec = only_record(&f.storage);
        assert_eq!(rec.lines.len(), 2);
        assert_eq!(
            (rec.source_language.as_str(), rec.target_language.as_str()),
            ("en", "ja")
        );
    }

    #[test]
    fn a_conversation_is_recorded_from_the_partners_language_into_the_users() {
        let f = fixture();
        let mut s = (*f.settings.snapshot()).clone();
        // The spoken language of the subtitles does not apply.
        s.subtitle.source_language = "fr".into();
        s.subtitle.target_language = "ja".into();
        s.subtitle.conversation_language = "ko".into();
        f.settings.save(s).unwrap();
        let recorder = Recorder::new(f.storage.clone(), f.settings.clone()).conversation(true);
        recorder.observe(&SubtitleEvent::Started {
            device: "mic".into(),
            source: AudioSource::Microphone,
        });
        recorder.observe(&chunk("a", "b", 1000, 1000));
        let rec = only_record(&f.storage);
        assert_eq!(
            (rec.source_language.as_str(), rec.target_language.as_str()),
            ("ko", "ja")
        );
        // Its lines go both ways: history must not translate them again
        // in that one direction.
        assert!(rec.conversation);
    }

    #[test]
    fn retention_applies_after_a_record_is_created() {
        let f = fixture();
        let mut s = (*f.settings.snapshot()).clone();
        s.storage.max_entries = 1;
        f.settings.save(s).unwrap();
        let old = f
            .storage
            .append("text", Some("old"), None, None, false, None)
            .unwrap();
        f.recorder.observe(&SubtitleEvent::Started {
            device: "mic".into(),
            source: AudioSource::System,
        });
        f.recorder.observe(&chunk("a", "b", 1000, 1000));
        let rows = f.storage.recent(10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_ne!(rows[0].id, old);
        assert_eq!(rows[0].kind, "subtitle");
    }

    #[test]
    fn timing_never_overlaps_and_never_collapses() {
        let f = fixture();
        f.recorder.observe(&SubtitleEvent::Started {
            device: "mic".into(),
            source: AudioSource::System,
        });
        f.recorder.observe(&chunk("a", "A", 5_000, 4_000));
        // Starts before the previous end, then a zero-length one.
        f.recorder.observe(&chunk("b", "B", 6_000, 4_000));
        f.recorder.observe(&chunk("c", "C", 6_000, 0));
        // A duration longer than the run so far.
        let f2 = fixture();
        f2.recorder.observe(&SubtitleEvent::Started {
            device: "mic".into(),
            source: AudioSource::System,
        });
        f2.recorder.observe(&chunk("x", "X", 1_000, 9_000));
        let spans = |r: SubtitleRecord| -> Vec<(i64, i64)> {
            r.lines.iter().map(|l| (l.start_ms, l.end_ms)).collect()
        };
        assert_eq!(
            spans(only_record(&f.storage)),
            vec![(1_000, 5_000), (5_000, 6_000), (6_000, 6_001)]
        );
        assert_eq!(spans(only_record(&f2.storage)), vec![(0, 1_000)]);
    }

    #[test]
    fn a_new_run_starts_its_own_record() {
        let f = fixture();
        f.recorder.observe(&SubtitleEvent::Started {
            device: "A".into(),
            source: AudioSource::System,
        });
        f.recorder.observe(&chunk("a", "A", 1000, 1000));
        let second = Recorder::new(f.storage.clone(), f.settings.clone());
        second.observe(&SubtitleEvent::Started {
            device: "B".into(),
            source: AudioSource::System,
        });
        second.observe(&chunk("b", "B", 1000, 1000));
        let rows = f.storage.recent(10).unwrap();
        assert_eq!(rows.len(), 2);
        let sources: Vec<String> = rows
            .iter()
            .map(|r| f.storage.subtitle_record(r.id).unwrap().unwrap().source)
            .collect();
        assert_eq!(sources, vec!["B", "A"]);
    }

    fn sample() -> Vec<SubtitleLine> {
        vec![
            line(0, 1_500, "Hello", "こんにちは"),
            line(1_500, 3_661_042, "Bye", ""),
            line(4_000, 5_000, "", ""),
            line(5_000, 6_000, "", "訳のみ"),
        ]
    }

    #[test]
    fn srt_translated_falls_back_to_original_and_skips_empty_lines() {
        assert_eq!(
            render_srt(&sample(), ExportContent::Translated),
            "1\n00:00:00,000 --> 00:00:01,500\nこんにちは\n\n\
             2\n00:00:01,500 --> 01:01:01,042\nBye\n\n\
             3\n00:00:05,000 --> 00:00:06,000\n訳のみ\n"
        );
    }

    #[test]
    fn srt_original_falls_back_to_translated() {
        assert_eq!(
            render_srt(&sample(), ExportContent::Original),
            "1\n00:00:00,000 --> 00:00:01,500\nHello\n\n\
             2\n00:00:01,500 --> 01:01:01,042\nBye\n\n\
             3\n00:00:05,000 --> 00:00:06,000\n訳のみ\n"
        );
    }

    #[test]
    fn srt_both_puts_the_original_first() {
        assert_eq!(
            render_srt(&sample(), ExportContent::Both),
            "1\n00:00:00,000 --> 00:00:01,500\nHello\nこんにちは\n\n\
             2\n00:00:01,500 --> 01:01:01,042\nBye\n\n\
             3\n00:00:05,000 --> 00:00:06,000\n訳のみ\n"
        );
    }

    #[test]
    fn srt_never_contains_a_blank_line_inside_a_cue() {
        let lines = [line(0, 1_000, "a\n\n  b  ", "")];
        assert_eq!(
            render_srt(&lines, ExportContent::Original),
            "1\n00:00:00,000 --> 00:00:01,000\na\nb\n"
        );
    }

    #[test]
    fn srt_of_nothing_is_empty() {
        assert_eq!(render_srt(&[], ExportContent::Both), "");
        assert_eq!(render_srt(&[line(0, 1, "", "")], ExportContent::Both), "");
    }

    #[test]
    fn text_has_one_line_per_cue() {
        assert_eq!(
            render_text(&sample(), ExportContent::Translated),
            "こんにちは\nBye\n訳のみ\n"
        );
        assert_eq!(
            render_text(&sample(), ExportContent::Original),
            "Hello\nBye\n訳のみ\n"
        );
        assert_eq!(
            render_text(&[line(0, 1, "a\nb", "")], ExportContent::Original),
            "a b\n"
        );
    }

    #[test]
    fn text_both_separates_cues_with_a_blank_line() {
        assert_eq!(
            render_text(&sample(), ExportContent::Both),
            "Hello\nこんにちは\n\nBye\n\n訳のみ\n"
        );
        assert_eq!(render_text(&[], ExportContent::Both), "");
    }

    #[test]
    fn export_formats_and_contents_parse_from_the_ipc_strings() {
        let f: ExportFormat = serde_json::from_str("\"srt\"").unwrap();
        let c: ExportContent = serde_json::from_str("\"both\"").unwrap();
        assert_eq!((f, c), (ExportFormat::Srt, ExportContent::Both));
        assert!(serde_json::from_str::<ExportFormat>("\"pdf\"").is_err());
    }

    #[test]
    fn default_file_name_uses_date_and_minute() {
        let at = chrono::NaiveDate::from_ymd_opt(2025, 1, 31)
            .unwrap()
            .and_hms_opt(9, 42, 7)
            .unwrap();
        assert_eq!(
            file_name_at(at, ExportFormat::Srt),
            "moonlens-字幕-20250131-0942.srt"
        );
        assert_eq!(
            file_name_at(at, ExportFormat::Txt),
            "moonlens-字幕-20250131-0942.txt"
        );
        assert!(export_file_name(1_700_000_000, ExportFormat::Txt).starts_with("moonlens-字幕-"));
    }
    fn revised(
        replaces: &[u64],
        id: u64,
        original: &str,
        translated: &str,
        rest: Option<(u64, &str)>,
    ) -> SubtitleEvent {
        SubtitleEvent::Revised(Revision {
            replaces: replaces.to_vec(),
            id,
            original: original.into(),
            translated: translated.into(),
            rest: rest.map(|(id, original)| crate::subtitle_revise::RevisedRest {
                id,
                original: original.into(),
                translated: String::new(),
            }),
        })
    }

    fn keep_history(f: &Fixture, keep: bool) {
        let mut s = (*f.settings.snapshot()).clone();
        s.storage.keep_history = keep;
        f.settings.save(s).unwrap();
    }

    fn originals(storage: &Storage) -> Vec<String> {
        let lines = only_record(storage).lines;
        lines.into_iter().map(|l| l.original).collect()
    }

    #[test]
    fn a_corrected_sentence_replaces_the_lines_it_was_heard_in() {
        let f = fixture();
        f.recorder
            .observe(&numbered(1, "I went to", "行った", 2_000, 2_000));
        f.recorder
            .observe(&numbered(2, "the shop. Then", "店。それから", 4_000, 2_000));
        f.recorder.observe(&revised(
            &[1, 2],
            3,
            "I went to the shop.",
            "店に行った。",
            Some((4, "Then")),
        ));
        let rec = only_record(&f.storage);
        assert_eq!(rec.lines.len(), 2);
        assert_eq!(rec.lines[0].translated, "店に行った。");
        assert_eq!((rec.lines[0].start_ms, rec.lines[1].end_ms), (0, 4_000));
        assert_eq!(rec.lines[0].end_ms, rec.lines[1].start_ms);
        assert_eq!(rec.lines[1].original, "Then");

        // The rest and a new chunk become the next sentence.
        f.recorder
            .observe(&numbered(5, "I came home.", "帰った", 6_000, 2_000));
        f.recorder.observe(&revised(
            &[4, 5],
            6,
            "Then I came home.",
            "帰宅した。",
            None,
        ));
        assert_eq!(
            originals(&f.storage),
            ["I went to the shop.", "Then I came home."]
        );
        let row = f.storage.recent(1).unwrap().remove(0);
        assert_eq!(row.result_text.as_deref(), Some("店に行った。\n帰宅した。"));
    }

    #[test]
    fn concurrent_lines_keep_the_time_they_were_heard_at() {
        let f = fixture();
        let recorder = Recorder::new(f.storage.clone(), f.settings.clone()).concurrent(true);
        recorder.observe(&SubtitleEvent::Started {
            device: "call".into(),
            source: AudioSource::Call { pid: 1 },
        });
        // The other person's reply was translated first.
        recorder.observe(&numbered(2, "Yes.", "はい。", 5_000, 1_000));
        recorder.observe(&numbered(1, "駅は？", "Station?", 2_000, 2_000));
        let lines = only_record(&f.storage).lines;
        let times: Vec<_> = lines.iter().map(|l| (l.start_ms, l.end_ms)).collect();
        assert_eq!(times, [(4_000, 5_000), (0, 2_000)]);
    }

    #[test]
    fn a_correction_keeps_the_other_persons_line_between_its_chunks() {
        // A video call: the user's sentence (1, 3) and the other person's
        // reply (2) are recognized by two loops and arrive interleaved.
        let f = fixture();
        f.recorder
            .observe(&numbered(1, "駅は", "The station", 2_000, 2_000));
        f.recorder
            .observe(&numbered(2, "Sorry?", "すみません？", 3_000, 1_000));
        f.recorder
            .observe(&numbered(3, "どこですか。", "where", 5_000, 2_000));
        f.recorder.observe(&revised(
            &[1, 3],
            4,
            "駅はどこですか。",
            "Where is the station?",
            None,
        ));
        assert_eq!(originals(&f.storage), ["駅はどこですか。", "Sorry?"]);
        // The ids still find the right lines afterwards.
        f.recorder
            .observe(&revised(&[2], 5, "Sorry? Pardon.", "えっ？", None));
        assert_eq!(
            originals(&f.storage),
            ["駅はどこですか。", "Sorry? Pardon."]
        );
    }

    #[test]
    fn a_blocked_sentence_leaves_the_record_and_unsaved_lines_stay_out() {
        let f = fixture();
        f.recorder
            .observe(&numbered(1, "Hello.", "こんにちは。", 2_000, 2_000));
        f.recorder
            .observe(&numbered(2, "Thanks for watching.", "", 4_000, 2_000));
        f.recorder.observe(&revised(&[2], 3, "", "", None));
        assert_eq!(originals(&f.storage), ["Hello."]);
        // Not one of the saved lines: nothing changes.
        f.recorder
            .observe(&revised(&[9], 10, "Other.", "他。", None));
        assert_eq!(originals(&f.storage), ["Hello."]);
        // The next chunk still lands after the remaining line.
        f.recorder
            .observe(&numbered(11, "Bye.", "では。", 6_000, 2_000));
        f.recorder
            .observe(&revised(&[11], 12, "Goodbye.", "さようなら。", None));
        assert_eq!(originals(&f.storage), ["Hello.", "Goodbye."]);
    }
    #[test]
    fn a_sentence_heard_partly_without_history_is_not_corrected() {
        let f = fixture();
        f.recorder
            .observe(&numbered(1, "My name", "私の名前", 2_000, 2_000));
        keep_history(&f, false);
        f.recorder
            .observe(&numbered(2, "is secret", "秘密", 4_000, 2_000));
        keep_history(&f, true);
        f.recorder
            .observe(&numbered(3, "today. Next", "今日。次", 6_000, 2_000));
        f.recorder.observe(&revised(
            &[1, 2, 3],
            4,
            "My name is secret today.",
            "秘密",
            Some((5, "Next")),
        ));
        assert_eq!(originals(&f.storage), ["My name", "today. Next"]);
        // The next sentence began in a line that stays: not corrected.
        f.recorder
            .observe(&numbered(6, "one.", "一。", 8_000, 2_000));
        f.recorder
            .observe(&revised(&[5, 6], 7, "Next one.", "次の一。", None));
        assert_eq!(originals(&f.storage), ["My name", "today. Next", "one."]);
        // A sentence heard in saved lines only is corrected again.
        f.recorder
            .observe(&numbered(8, "Fine", "良い", 10_000, 2_000));
        f.recorder
            .observe(&revised(&[8], 9, "Fine.", "良い。", None));
        assert_eq!(
            originals(&f.storage),
            ["My name", "today. Next", "one.", "Fine."]
        );
    }

    #[test]
    fn lines_replaced_from_outside_are_not_touched_by_later_corrections() {
        let f = fixture();
        f.recorder.observe(&numbered(1, "a", "A", 2_000, 2_000));
        f.recorder.observe(&numbered(2, "b", "B", 4_000, 2_000));
        f.recorder.observe(&numbered(3, "c", "C", 6_000, 2_000));
        // A re-translation from the history page joins the first two.
        let rec = only_record(&f.storage);
        let joined = [line(0, 4_000, "a b", "AB"), rec.lines[2].clone()];
        f.storage
            .replace_subtitle_lines(rec.history_id, rec.revision, &joined)
            .unwrap();
        // Line 3 is now at another place: its correction is dropped.
        f.recorder.observe(&revised(&[3], 4, "see", "見る", None));
        assert_eq!(originals(&f.storage), ["a b", "c"]);
        // Lines of the run from here on are corrected as before.
        f.recorder.observe(&numbered(5, "d", "D", 8_000, 2_000));
        f.recorder.observe(&revised(&[5], 6, "dee", "ディー", None));
        assert_eq!(originals(&f.storage), ["a b", "c", "dee"]);
    }

    #[test]
    fn a_line_appended_after_an_outside_replacement_is_still_corrected() {
        let f = fixture();
        f.recorder.observe(&numbered(1, "a", "A", 2_000, 2_000));
        f.recorder.observe(&numbered(2, "b", "B", 4_000, 2_000));
        let rec = only_record(&f.storage);
        f.storage
            .replace_subtitle_lines(rec.history_id, rec.revision, &[line(0, 4_000, "a b", "AB")])
            .unwrap();
        f.recorder.observe(&numbered(3, "c", "C", 6_000, 2_000));
        f.recorder.observe(&revised(&[3], 4, "see", "見る", None));
        f.recorder.observe(&revised(&[2], 5, "bee", "蜂", None));
        assert_eq!(originals(&f.storage), ["a b", "see"]);
    }
    #[test]
    fn a_changed_language_pair_starts_the_next_record() {
        let f = fixture();
        f.recorder
            .observe(&numbered(1, "Hello.", "こんにちは。", 2_000, 2_000));
        let mut s = (*f.settings.snapshot()).clone();
        let first = s.subtitle.target_language.clone();
        s.subtitle.target_language = "ko".into();
        f.settings.save(s).unwrap();
        f.recorder
            .observe(&numbered(2, "Bye.", "안녕.", 4_000, 2_000));
        // A correction of the earlier record's line is dropped.
        f.recorder
            .observe(&revised(&[1], 3, "Hello!", "やあ。", None));

        let rows = f.storage.recent(10).unwrap();
        assert_eq!(rows.len(), 2);
        let record = |id| f.storage.subtitle_record(id).unwrap().unwrap();
        let (new, old) = (record(rows[0].id), record(rows[1].id));
        assert_eq!((old.target_language, old.lines.len()), (first, 1));
        assert_eq!(old.lines[0].original, "Hello.");
        assert_eq!(new.target_language, "ko");
        assert_eq!(new.lines[0].original, "Bye.");
        assert_eq!(new.lines[0].start_ms, 2_000);
    }

    #[test]
    fn the_record_takes_the_languages_the_chunk_was_translated_with() {
        let f = fixture();
        let chunk = |id, original: &str, translated: &str, at, pair: (&str, &str)| {
            let mut ev = numbered(id, original, translated, at, 2_000);
            if let SubtitleEvent::Chunk { record, .. } = &mut ev {
                *record = Some((pair.0.into(), pair.1.into()));
            }
            ev
        };
        // Settings say ja: the window chose ko, then fr.
        f.recorder
            .observe(&chunk(1, "Hello.", "안녕하세요.", 2_000, ("en", "ko")));
        f.recorder
            .observe(&chunk(2, "Bye.", "Au revoir.", 4_000, ("en", "fr")));

        let rows = f.storage.recent(10).unwrap();
        let record = |id| f.storage.subtitle_record(id).unwrap().unwrap();
        let targets: Vec<_> = rows.iter().map(|r| record(r.id).target_language).collect();
        assert_eq!(targets, ["fr", "ko"]);
    }
}
