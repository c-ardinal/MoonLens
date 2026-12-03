//! Persistent storage: history (rusqlite).
//!
//! `Storage::open` uses the app-data path, so tests use [`Storage::open_at`]
//! with a temp file. Unit tests exercise append + query to catch schema
//! regressions.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::step_timing::StepTiming;
use crate::tr;
use anyhow::{Context, Result};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

pub struct Storage {
    db: Mutex<Connection>,
    pub data_dir: PathBuf,
    /// Called after every write that changes the history list, with no
    /// lock held. The app forwards it to the windows, so an open history
    /// page follows new and removed rows without a reload button.
    on_change: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub created_at: i64,
    pub kind: String,
    pub source_text: Option<String>,
    pub result_text: Option<String>,
    pub provider: Option<String>,
    pub via_cloud: bool,
    pub image_path: Option<String>,
    /// Display name of the translation model (`None` for rows from before
    /// it was recorded, and for rows no model produced, e.g. QR).
    #[serde(default)]
    pub model: Option<String>,
    /// The texts are the leading part only (history list, see
    /// [`Storage::recent_previews`]): read the row with [`Storage::entry`]
    /// for the whole texts.
    #[serde(default)]
    pub truncated: bool,
    /// Time each step of the translation took (`None` for rows from
    /// before it was recorded and for records of many lines).
    #[serde(default)]
    pub timing: Option<StepTiming>,
}

/// What a new timed record (live or file subtitles) starts with.
#[derive(Debug, Clone, Copy)]
pub struct RecordStart<'a> {
    /// `pipeline::history_kind::SUBTITLE` or `FILE_SUBTITLE`.
    pub kind: &'a str,
    pub model: Option<&'a str>,
    /// Name of the captured device, application or file.
    pub source: &'a str,
    pub source_language: &'a str,
    pub target_language: &'a str,
    pub conversation: bool,
}

/// One timed line of a live-subtitle record. Offsets count from the start
/// of the recognition run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleLine {
    /// 0-based order inside the record.
    pub seq: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub original: String,
    /// Empty when translation failed or was not needed.
    pub translated: String,
}

/// One page of a file translation saved with its history row (an image:
/// page 0; a document: its page number), so the file page can show the
/// row again without translating: the result as the page showed it
/// (JSON of `CaptureFlowResult`), the quarter turns the page was
/// translated at, and the file's size and modification time when it was
/// translated (`stamp`), to tell a file changed since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPage {
    pub page: i64,
    pub turn: i64,
    pub stamp: String,
    pub result: String,
}

/// A live-subtitle run saved to history: the `history` row (kind
/// `subtitle`) holds the joined texts, this holds the timed lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleRecord {
    pub history_id: i64,
    /// Name of the captured device or application.
    pub source: String,
    pub source_language: String,
    pub target_language: String,
    /// A face-to-face conversation: the lines go both ways, so the two
    /// languages above describe only those of the other person.
    #[serde(default)]
    pub conversation: bool,
    /// Counts the changes to the lines. A writer that replaces all lines
    /// names the revision it read, so it cannot discard lines recorded
    /// meanwhile.
    #[serde(default)]
    pub revision: i64,
    pub lines: Vec<SubtitleLine>,
}

impl Storage {
    pub fn open(app: &AppHandle) -> Result<Self> {
        let data_dir = app.path().app_data_dir().context("no data dir")?;
        std::fs::create_dir_all(&data_dir)?;
        Self::open_at(data_dir.join("moonlens.db"), data_dir)
    }

    /// [`Self::open`], but a history database that cannot be opened
    /// (corrupted, written by a newer MoonLens, …) is moved aside and a
    /// fresh one is created, so a broken history never stops the app from
    /// starting. The user is told through a notice.
    pub fn open_or_recover(app: &AppHandle) -> Result<Self> {
        let data_dir = app.path().app_data_dir().context("no data dir")?;
        std::fs::create_dir_all(&data_dir)?;
        Self::open_at_or_recover(data_dir.join("moonlens.db"), data_dir)
    }

    pub fn open_at_or_recover(db_path: PathBuf, data_dir: PathBuf) -> Result<Self> {
        match Self::open_at(&db_path, &data_dir) {
            Ok(s) => Ok(s),
            Err(e) => {
                tracing::warn!("history database unusable: {e:#}");
                let secs = now_seconds();
                let aside = db_path.with_extension(format!("db.broken-{secs}"));
                std::fs::rename(&db_path, &aside)
                    .with_context(|| format!("moving {} aside", db_path.display()))?;
                for ext in ["db-wal", "db-shm", "db-journal"] {
                    let _ = std::fs::remove_file(db_path.with_extension(ext));
                }
                crate::notices::push(
                    "history-db",
                    tr!(
                        "storage:the_history_database_could_not_be_read",
                        file = aside.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    None,
                );
                Self::open_at(&db_path, &data_dir)
            }
        }
    }

    /// Open a storage at an explicit path; used by tests and callers that
    /// want custom locations.
    pub fn open_at(db_path: impl AsRef<Path>, data_dir: impl AsRef<Path>) -> Result<Self> {
        let db = Connection::open(db_path.as_ref())?;
        Self::migrate(&db)?;
        Ok(Self {
            db: Mutex::new(db),
            data_dir: data_dir.as_ref().to_path_buf(),
            on_change: OnceLock::new(),
        })
    }

    /// In-memory storage for tests. Not exposed through the app builder
    /// because the path is ephemeral. Kept `pub` (not `cfg(test)`) so
    /// integration tests in the separate `tests/` crate can use it too.
    pub fn open_in_memory() -> Result<Self> {
        let db = Connection::open_in_memory()?;
        Self::migrate(&db)?;
        Ok(Self {
            db: Mutex::new(db),
            data_dir: PathBuf::new(),
            on_change: OnceLock::new(),
        })
    }

    /// Register the change listener (see `on_change`). Only the first
    /// registration takes effect.
    pub fn set_on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.on_change.set(Box::new(f));
    }

    /// Run a write under the lock, then tell the listener (lock released).
    fn write<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let out = f(&mut self.db.lock());
        if out.is_ok() {
            self.changed();
        }
        out
    }

    fn changed(&self) {
        if let Some(f) = self.on_change.get() {
            f();
        }
    }

    /// Schema version this build writes (`PRAGMA user_version`).
    pub const SCHEMA_VERSION: i64 = 1;

    fn migrate(db: &Connection) -> Result<()> {
        // Fails fast on a file that is not a SQLite database.
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > Self::SCHEMA_VERSION {
            anyhow::bail!(
                "history database schema {version} is newer than this build ({})",
                Self::SCHEMA_VERSION
            );
        }
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at INTEGER NOT NULL,
                kind TEXT NOT NULL,
                source_text TEXT,
                result_text TEXT,
                provider TEXT,
                via_cloud INTEGER,
                image_path TEXT
             );
             CREATE INDEX IF NOT EXISTS history_created_at
                ON history(created_at DESC);
             -- Additive, so the schema version stays: an older build still
             -- opens the file and simply ignores these tables.
             CREATE TABLE IF NOT EXISTS subtitle_session (
                history_id INTEGER PRIMARY KEY,
                source TEXT NOT NULL,
                source_language TEXT NOT NULL,
                target_language TEXT NOT NULL,
                revision INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS subtitle_line (
                history_id INTEGER NOT NULL,
                seq INTEGER NOT NULL,
                start_ms INTEGER NOT NULL,
                end_ms INTEGER NOT NULL,
                original TEXT NOT NULL,
                translated TEXT NOT NULL,
                PRIMARY KEY (history_id, seq)
             );
             -- Phrase links of a row (`crate::align`), per text pair the
             -- view matched (`pair` = hash of both texts). `version` names
             -- the model and method; a mismatch means compute again.
             CREATE TABLE IF NOT EXISTS phrase_links (
                history_id INTEGER NOT NULL,
                pair TEXT NOT NULL,
                version TEXT NOT NULL,
                links TEXT NOT NULL,
                PRIMARY KEY (history_id, pair)
             );
             -- Pages of a file translation (`HistoryPage`).
             CREATE TABLE IF NOT EXISTS history_page (
                history_id INTEGER NOT NULL,
                page INTEGER NOT NULL,
                turn INTEGER NOT NULL,
                stamp TEXT NOT NULL,
                result TEXT NOT NULL,
                PRIMARY KEY (history_id, page)
             );",
        )?;
        // Also additive: an older build leaves the column at its default.
        let marked = db
            .prepare(
                "SELECT 1 FROM pragma_table_info('subtitle_session') WHERE name = 'conversation'",
            )?
            .exists([])?;
        if !marked {
            db.execute_batch(
                "ALTER TABLE subtitle_session
                   ADD COLUMN conversation INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        // Also additive: rows from before it stay without a model.
        let modelled = db
            .prepare("SELECT 1 FROM pragma_table_info('history') WHERE name = 'model'")?
            .exists([])?;
        if !modelled {
            db.execute_batch("ALTER TABLE history ADD COLUMN model TEXT;")?;
        }
        // Also additive: JSON of `StepTiming`, rows from before it stay
        // without one.
        let timed = db
            .prepare("SELECT 1 FROM pragma_table_info('history') WHERE name = 'timing'")?
            .exists([])?;
        if !timed {
            db.execute_batch("ALTER TABLE history ADD COLUMN timing TEXT;")?;
        }
        // An older build may have deleted history rows without knowing
        // about their subtitle records.
        Self::purge_subtitle_orphans(db)?;
        // Future schema changes go here, keyed on `version`.
        db.pragma_update(None, "user_version", Self::SCHEMA_VERSION)?;
        Ok(())
    }

    pub fn append(
        &self,
        kind: &str,
        source_text: Option<&str>,
        result_text: Option<&str>,
        provider: Option<&str>,
        via_cloud: bool,
        image_path: Option<&str>,
    ) -> Result<i64> {
        self.append_with_model(
            kind,
            source_text,
            result_text,
            provider,
            None,
            via_cloud,
            image_path,
            None,
        )
    }

    /// [`Self::append`] naming the translation model (see
    /// [`HistoryEntry::model`]) and the time its steps took
    /// ([`HistoryEntry::timing`]).
    #[allow(clippy::too_many_arguments)]
    pub fn append_with_model(
        &self,
        kind: &str,
        source_text: Option<&str>,
        result_text: Option<&str>,
        provider: Option<&str>,
        model: Option<&str>,
        via_cloud: bool,
        image_path: Option<&str>,
        timing: Option<&StepTiming>,
    ) -> Result<i64> {
        let now = now_seconds();
        let timing = timing.map(serde_json::to_string).transpose()?;
        self.write(|db| {
            db.execute(
                "INSERT INTO history
              (created_at, kind, source_text, result_text, provider, via_cloud, image_path, model,
               timing)
              VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                rusqlite::params![
                    now,
                    kind,
                    source_text,
                    result_text,
                    provider,
                    via_cloud as i32,
                    image_path,
                    model,
                    timing
                ],
            )?;
            Ok(db.last_insert_rowid())
        })
    }

    pub fn recent(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        self.list(None, limit, None)
    }

    /// [`Self::recent`] with only the first `chars` characters of each
    /// text (`truncated` marks a cut row): the history list stays light
    /// however long a record grows.
    pub fn recent_previews(&self, limit: usize, chars: usize) -> Result<Vec<HistoryEntry>> {
        self.list(None, limit, Some(chars))
    }

    /// Newest-first entries whose text, provider or kind contains
    /// `needle` (case-insensitive for ASCII), searched over the whole
    /// history rather than only the most recent rows.
    pub fn search(&self, needle: &str, limit: usize) -> Result<Vec<HistoryEntry>> {
        self.list(Some(needle), limit, None)
    }

    /// [`Self::search`] over the whole texts, returning previews as
    /// [`Self::recent_previews`].
    pub fn search_previews(
        &self,
        needle: &str,
        limit: usize,
        chars: usize,
    ) -> Result<Vec<HistoryEntry>> {
        self.list(Some(needle), limit, Some(chars))
    }

    /// Newest-first rows, optionally matching `needle`, with whole texts
    /// or (`preview`) their first characters. Tie-break by `id` so rows
    /// inserted within the same second still come newest-first.
    fn list(
        &self,
        needle: Option<&str>,
        limit: usize,
        preview: Option<usize>,
    ) -> Result<Vec<HistoryEntry>> {
        let column = |col: &str| match preview {
            Some(_) => format!("substr({col}, 1, ?3), length({col}) > ?3"),
            None => format!("{col}, 0"),
        };
        let filter = if needle.is_some() {
            "WHERE source_text LIKE ?1 ESCAPE '\\'
                OR result_text LIKE ?1 ESCAPE '\\'
                OR provider LIKE ?1 ESCAPE '\\'
                OR kind LIKE ?1 ESCAPE '\\'"
        } else {
            "WHERE ?1 IS NULL"
        };
        let sql = format!(
            "SELECT id, created_at, kind, {}, {}, provider, via_cloud, image_path, model, timing
             FROM history {filter}
             ORDER BY created_at DESC, id DESC LIMIT ?2",
            column("source_text"),
            column("result_text")
        );
        let pattern = needle.map(|n| {
            let escaped = n
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            format!("%{escaped}%")
        });
        let db = self.db.lock();
        let mut stmt = db.prepare(&sql)?;
        let map = |row: &rusqlite::Row<'_>| {
            Ok(HistoryEntry {
                id: row.get(0)?,
                created_at: row.get(1)?,
                kind: row.get(2)?,
                source_text: row.get(3)?,
                result_text: row.get(5)?,
                provider: row.get(7)?,
                via_cloud: row.get::<_, i32>(8)? != 0,
                image_path: row.get(9)?,
                model: row.get(10)?,
                truncated: row.get::<_, Option<bool>>(4)?.unwrap_or(false)
                    || row.get::<_, Option<bool>>(6)?.unwrap_or(false),
                timing: timing_of(row.get(11)?),
            })
        };
        let rows = match preview {
            Some(chars) => {
                stmt.query_map(rusqlite::params![pattern, limit as i64, chars as i64], map)?
            }
            None => stmt.query_map(rusqlite::params![pattern, limit as i64], map)?,
        };
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(Into::into)
    }

    pub fn prune_older_than(&self, epoch_seconds: i64) -> Result<usize> {
        self.write(|db| {
            let n = db.execute("DELETE FROM history WHERE created_at < ?1", [epoch_seconds])?;
            Self::purge_subtitle_orphans(db)?;
            Ok(n)
        })
    }

    /// Delete a single entry by primary key. Returns the number of rows
    /// removed (0 if the id did not exist).
    /// Keep only the newest `max_entries` rows (0 = no limit).
    pub fn prune_to_count(&self, max_entries: u32) -> Result<usize> {
        if max_entries == 0 {
            return Ok(0);
        }
        self.write(|db| {
            let n = db.execute(
                "DELETE FROM history WHERE id NOT IN (
               SELECT id FROM history ORDER BY created_at DESC, id DESC LIMIT ?1
             )",
                [max_entries as i64],
            )?;
            Self::purge_subtitle_orphans(db)?;
            Ok(n)
        })
    }

    /// Apply the history retention settings: drop rows older than
    /// `retention_days` (0 = keep forever), then cap at `max_entries`
    /// (0 = no cap). Returns the number of rows removed.
    pub fn apply_retention(&self, retention_days: u32, max_entries: u32) -> Result<usize> {
        let mut removed = 0;
        if retention_days > 0 {
            let cutoff = now_seconds() - i64::from(retention_days) * 86_400;
            removed += self.prune_older_than(cutoff)?;
        }
        removed += self.prune_to_count(max_entries)?;
        Ok(removed)
    }

    pub fn delete(&self, id: i64) -> Result<usize> {
        Ok(self.delete_keeping_record(id)?.0)
    }

    /// [`Storage::delete`], also returning the row's subtitle record as
    /// it was at that moment, for [`Storage::restore_with_record`]. Read
    /// and delete share one lock, so a run still recording cannot add a
    /// line in between that an undo would then lose.
    pub fn delete_keeping_record(&self, id: i64) -> Result<(usize, Option<SubtitleRecord>)> {
        self.write(|db| {
            let record = read_record(db, id)?;
            let n = db.execute("DELETE FROM history WHERE id = ?1", [id])?;
            Self::purge_subtitle_orphans(db)?;
            Ok((n, record))
        })
    }

    /// Put a deleted row back under its original id and timestamp (undo
    /// of [`Storage::delete`]). Returns 0 when the id is already present.
    pub fn restore(&self, entry: &HistoryEntry) -> Result<usize> {
        self.restore_with_record(entry, None)
    }

    /// [`Storage::restore`] that also puts back the subtitle record of the
    /// row (taken before the delete). Nothing is written for the record
    /// when the id is already present.
    pub fn restore_with_record(
        &self,
        entry: &HistoryEntry,
        record: Option<&SubtitleRecord>,
    ) -> Result<usize> {
        // A preview would put back only the leading part of the texts.
        anyhow::ensure!(!entry.truncated, "history entry {} is a preview", entry.id);
        self.write(|db| {
            let tx = db.transaction()?;
            let n = tx.execute(
                "INSERT OR IGNORE INTO history
              (id, created_at, kind, source_text, result_text, provider, via_cloud, image_path,
               model, timing)
              VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                rusqlite::params![
                    entry.id,
                    entry.created_at,
                    entry.kind,
                    entry.source_text,
                    entry.result_text,
                    entry.provider,
                    entry.via_cloud as i32,
                    entry.image_path,
                    entry.model,
                    entry
                        .timing
                        .as_ref()
                        .map(serde_json::to_string)
                        .transpose()?
                ],
            )?;
            if n > 0 {
                if let Some(r) = record {
                    tx.execute(
                        "INSERT OR REPLACE INTO subtitle_session
                      (history_id, source, source_language, target_language, revision,
                       conversation)
                      VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        rusqlite::params![
                            entry.id,
                            r.source,
                            r.source_language,
                            r.target_language,
                            r.revision,
                            r.conversation
                        ],
                    )?;
                    write_lines(&tx, entry.id, &r.lines)?;
                    // `entry` may be older than the record (lines recorded
                    // after the list was loaded): the lines decide the texts.
                    rebuild_texts(&tx, entry.id)?;
                    tx.execute(
                        "UPDATE subtitle_session SET revision = ?2 WHERE history_id = ?1",
                        rusqlite::params![entry.id, r.revision],
                    )?;
                }
            }
            tx.commit()?;
            Ok(n)
        })
    }

    /// The history row with this id.
    pub fn entry(&self, id: i64) -> Result<Option<HistoryEntry>> {
        let db = self.db.lock();
        let found = db
            .query_row(
                "SELECT id, created_at, kind, source_text, result_text, provider, via_cloud, image_path, model, timing
                 FROM history WHERE id = ?1",
                [id],
                |row| {
                    Ok(HistoryEntry {
                        id: row.get(0)?,
                        created_at: row.get(1)?,
                        kind: row.get(2)?,
                        source_text: row.get(3)?,
                        result_text: row.get(4)?,
                        provider: row.get(5)?,
                        via_cloud: row.get::<_, i32>(6)? != 0,
                        image_path: row.get(7)?,
                        model: row.get(8)?,
                        truncated: false,
                        timing: timing_of(row.get(9)?),
                    })
                },
            )
            .optional()?;
        Ok(found)
    }

    /// Start the record of a live-subtitle run: the history row (kind
    /// `subtitle`, no text yet) and its session, in one transaction.
    pub fn begin_subtitle_record(
        &self,
        source: &str,
        source_language: &str,
        target_language: &str,
    ) -> Result<i64> {
        self.begin_subtitle_record_of(source, source_language, target_language, false)
    }

    /// [`Self::begin_subtitle_record`], naming whether the run is a
    /// face-to-face conversation (lines in both directions).
    pub fn begin_subtitle_record_of(
        &self,
        source: &str,
        source_language: &str,
        target_language: &str,
        conversation: bool,
    ) -> Result<i64> {
        self.begin_record(&RecordStart {
            kind: crate::pipeline::history_kind::SUBTITLE,
            model: None,
            source,
            source_language,
            target_language,
            conversation,
        })
    }

    /// Start a timed record: its history row (`kind`, `model`) and session.
    pub fn begin_record(&self, start: &RecordStart<'_>) -> Result<i64> {
        let RecordStart {
            kind,
            model,
            source,
            source_language,
            target_language,
            conversation,
        } = *start;
        self.write(|db| {
            let tx = db.transaction()?;
            tx.execute(
                "INSERT INTO history
              (created_at, kind, source_text, result_text, provider, via_cloud, image_path, model)
              VALUES (?1, ?2, '', '', NULL, 0, NULL, ?3)",
                rusqlite::params![now_seconds(), kind, model],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO subtitle_session
              (history_id, source, source_language, target_language, conversation)
              VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![id, source, source_language, target_language, conversation],
            )?;
            tx.commit()?;
            Ok(id)
        })
    }

    /// Name the model of a record created before any line was translated
    /// by one. A record that names one keeps it.
    pub fn set_record_model(&self, history_id: i64, model: &str) -> Result<()> {
        self.write(|db| {
            db.execute(
                "UPDATE history SET model = ?2 WHERE id = ?1 AND model IS NULL",
                rusqlite::params![history_id, model],
            )?;
            Ok(())
        })
    }

    /// Append a line after the last one and extend the row's texts.
    /// Returns the line with its assigned `seq`.
    pub fn append_subtitle_line(
        &self,
        id: i64,
        start_ms: i64,
        end_ms: i64,
        original: &str,
        translated: &str,
    ) -> Result<SubtitleLine> {
        self.write(|db| {
            let tx = db.transaction()?;
            require_session(&tx, id)?;
            let seq: i64 = tx.query_row(
                "SELECT COALESCE(MAX(seq) + 1, 0) FROM subtitle_line WHERE history_id = ?1",
                [id],
                |r| r.get(0),
            )?;
            let line = SubtitleLine {
                seq,
                start_ms,
                end_ms,
                original: original.to_string(),
                translated: translated.to_string(),
            };
            insert_line(&tx, id, &line)?;
            rebuild_texts(&tx, id)?;
            tx.commit()?;
            Ok(line)
        })
    }

    /// Replace the lines `seqs` by one line per entry of `texts`
    /// (original, translated), placed where the first of them was. Lines
    /// between them stay (a video call: the other person spoke within
    /// the user's sentence). Together the new lines span from the first
    /// start to the last end, each a share in proportion to the length
    /// of its original. No entry: the lines just go. The other lines
    /// keep their order; seqs are renumbered from 0.
    /// `expected_len` is the number of lines the caller believes the
    /// record has: when it differs, the lines were replaced by someone
    /// else, the seqs mean other lines, and nothing is written.
    pub fn revise_subtitle_lines(
        &self,
        id: i64,
        seqs: &[i64],
        texts: &[(&str, &str)],
        expected_len: usize,
    ) -> Result<()> {
        self.write(|db| {
            let tx = db.transaction()?;
            require_session(&tx, id)?;
            let lines = read_lines(&tx, id)?;
            if lines.len() != expected_len {
                anyhow::bail!(
                    "subtitle record {id} has {} lines, not {expected_len}",
                    lines.len()
                );
            }
            let (inside, outside): (Vec<_>, Vec<_>) =
                lines.into_iter().partition(|l| seqs.contains(&l.seq));
            let (Some(first), Some(last)) = (inside.first(), inside.last()) else {
                anyhow::bail!("no subtitle lines {seqs:?}");
            };
            let (start, span) = (first.start_ms, last.end_ms - first.start_ms);
            let weight = |t: &(&str, &str)| t.0.chars().count().max(1) as i64;
            let total: i64 = texts.iter().map(weight).sum();
            let mut out = outside;
            let mut before = 0;
            for text in texts {
                let from = start + span * before / total;
                before += weight(text);
                out.push(SubtitleLine {
                    seq: first.seq,
                    start_ms: from,
                    end_ms: start + span * before / total,
                    original: text.0.to_string(),
                    translated: text.1.to_string(),
                });
            }
            // Stable: the new lines stay in their order at the first seq.
            out.sort_by_key(|l| l.seq);
            write_lines(&tx, id, &out)?;
            rebuild_texts(&tx, id)?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Replace every line of the record, numbering them from 0 in the
    /// given order, and rebuild the row's texts. `revision` is the one
    /// the caller read the lines at: when the record changed since (a
    /// run still recording appended a line), nothing is written and the
    /// call fails, so no recorded line is lost. Returns the new
    /// revision. Also fails when the row has no record.
    pub fn replace_subtitle_lines(
        &self,
        id: i64,
        revision: i64,
        lines: &[SubtitleLine],
    ) -> Result<i64> {
        self.write(|db| {
            let tx = db.transaction()?;
            require_session(&tx, id)?;
            if revision_of(&tx, id)? != revision {
                anyhow::bail!(crate::tr!(
                    "storage:the_subtitle_record_changed_still_recording"
                ));
            }
            write_lines(&tx, id, lines)?;
            rebuild_texts(&tx, id)?;
            let next = revision_of(&tx, id)?;
            tx.commit()?;
            Ok(next)
        })
    }

    /// Replace the lines of page `page` of a document record (kind
    /// `document`: `start_ms` and `end_ms` hold the page) by `lines`
    /// (original, translated), keeping the lines in page order: pages
    /// arrive in any order (the shown page first, a page translated
    /// again after a turn). Fails when the row has no record.
    pub fn replace_record_page(
        &self,
        id: i64,
        page: i64,
        lines: &[(String, String)],
    ) -> Result<()> {
        self.write(|db| {
            let tx = db.transaction()?;
            require_session(&tx, id)?;
            let mut all: Vec<SubtitleLine> = read_lines(&tx, id)?
                .into_iter()
                .filter(|l| l.start_ms != page)
                .collect();
            let at = all.partition_point(|l| l.start_ms < page);
            all.splice(
                at..at,
                lines.iter().map(|(original, translated)| SubtitleLine {
                    seq: 0,
                    start_ms: page,
                    end_ms: page,
                    original: original.clone(),
                    translated: translated.clone(),
                }),
            );
            write_lines(&tx, id, &all)?;
            rebuild_texts(&tx, id)?;
            tx.commit()?;
            Ok(())
        })
    }

    /// The subtitle record of a history row, `None` when it has none.
    pub fn subtitle_record(&self, id: i64) -> Result<Option<SubtitleRecord>> {
        read_record(&self.db.lock(), id)
    }

    /// Remove session and line rows whose history row is gone. Every path
    /// that deletes history rows calls this, so none leaves a record behind.
    fn purge_subtitle_orphans(db: &Connection) -> Result<()> {
        db.execute_batch(
            "DELETE FROM subtitle_line WHERE history_id NOT IN (SELECT id FROM history);
             DELETE FROM subtitle_session WHERE history_id NOT IN (SELECT id FROM history);
             DELETE FROM phrase_links WHERE history_id NOT IN (SELECT id FROM history);
             DELETE FROM history_page WHERE history_id NOT IN (SELECT id FROM history);",
        )?;
        Ok(())
    }

    /// Stored phrase links of row `id` for text pair `pair`, when made
    /// by `version` (JSON, as given to [`Storage::set_phrase_links`]).
    pub fn phrase_links(&self, id: i64, pair: &str, version: &str) -> Result<Option<String>> {
        let db = self.db.lock();
        let mut q = db.prepare_cached(
            "SELECT links FROM phrase_links WHERE history_id = ?1 AND pair = ?2 AND version = ?3",
        )?;
        let mut rows = q.query(rusqlite::params![id, pair, version])?;
        Ok(match rows.next()? {
            Some(r) => Some(r.get(0)?),
            None => None,
        })
    }

    /// Keep phrase links with row `id` (replacing older ones of `pair`).
    /// Nothing is stored when the row is gone. Not a change of the
    /// history list, so listeners are not told.
    pub fn set_phrase_links(&self, id: i64, pair: &str, version: &str, links: &str) -> Result<()> {
        self.db.lock().execute(
            "INSERT OR REPLACE INTO phrase_links (history_id, pair, version, links)
             SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM history WHERE id = ?1)",
            rusqlite::params![id, pair, version, links],
        )?;
        Ok(())
    }

    /// Name the file row `id` was translated from (kept in `image_path`).
    /// Not a change of the history list, so listeners are not told.
    pub fn set_history_path(&self, id: i64, path: &str) -> Result<()> {
        self.db.lock().execute(
            "UPDATE history SET image_path = ?2 WHERE id = ?1",
            rusqlite::params![id, path],
        )?;
        Ok(())
    }

    /// Keep page `page.page` of row `id` (replacing an earlier one).
    /// Nothing is stored when the row is gone.
    pub fn put_history_page(&self, id: i64, page: &HistoryPage) -> Result<()> {
        self.db.lock().execute(
            "INSERT OR REPLACE INTO history_page (history_id, page, turn, stamp, result)
             SELECT ?1, ?2, ?3, ?4, ?5 WHERE EXISTS (SELECT 1 FROM history WHERE id = ?1)",
            rusqlite::params![id, page.page, page.turn, page.stamp, page.result],
        )?;
        Ok(())
    }

    /// The pages kept with row `id`, in page order.
    pub fn history_pages(&self, id: i64) -> Result<Vec<HistoryPage>> {
        let db = self.db.lock();
        let mut stmt = db.prepare(
            "SELECT page, turn, stamp, result FROM history_page
             WHERE history_id = ?1 ORDER BY page",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok(HistoryPage {
                page: r.get(0)?,
                turn: r.get(1)?,
                stamp: r.get(2)?,
                result: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Drop every history row. Returns the number of rows removed.
    pub fn clear_all(&self) -> Result<usize> {
        self.write(|db| {
            let n = db.execute("DELETE FROM history", [])?;
            Self::purge_subtitle_orphans(db)?;
            Ok(n)
        })
    }
}

fn read_record(db: &Connection, id: i64) -> Result<Option<SubtitleRecord>> {
    let session = db
        .query_row(
            "SELECT source, source_language, target_language, revision, conversation
             FROM subtitle_session WHERE history_id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                ))
            },
        )
        .optional()?;
    let Some((source, source_language, target_language, revision, conversation)) = session else {
        return Ok(None);
    };
    Ok(Some(SubtitleRecord {
        history_id: id,
        source,
        source_language,
        target_language,
        conversation,
        revision,
        lines: read_lines(db, id)?,
    }))
}

fn revision_of(db: &Connection, id: i64) -> Result<i64> {
    Ok(db.query_row(
        "SELECT revision FROM subtitle_session WHERE history_id = ?1",
        [id],
        |r| r.get(0),
    )?)
}

fn require_session(db: &Connection, id: i64) -> Result<()> {
    let found: Option<i64> = db
        .query_row(
            "SELECT history_id FROM subtitle_session WHERE history_id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    found
        .map(|_| ())
        .with_context(|| format!("history entry {id} has no subtitle record"))
}

fn read_lines(db: &Connection, id: i64) -> Result<Vec<SubtitleLine>> {
    let mut stmt = db.prepare(
        "SELECT seq, start_ms, end_ms, original, translated
         FROM subtitle_line WHERE history_id = ?1 ORDER BY seq",
    )?;
    let rows = stmt.query_map([id], |r| {
        Ok(SubtitleLine {
            seq: r.get(0)?,
            start_ms: r.get(1)?,
            end_ms: r.get(2)?,
            original: r.get(3)?,
            translated: r.get(4)?,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

fn insert_line(db: &Connection, id: i64, line: &SubtitleLine) -> Result<()> {
    db.execute(
        "INSERT INTO subtitle_line (history_id, seq, start_ms, end_ms, original, translated)
          VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        rusqlite::params![
            id,
            line.seq,
            line.start_ms,
            line.end_ms,
            line.original,
            line.translated
        ],
    )?;
    Ok(())
}

/// Replace all lines of `id`, numbering them from 0 in the given order.
fn write_lines(db: &Connection, id: i64, lines: &[SubtitleLine]) -> Result<()> {
    db.execute("DELETE FROM subtitle_line WHERE history_id = ?1", [id])?;
    for (seq, line) in lines.iter().enumerate() {
        insert_line(
            db,
            id,
            &SubtitleLine {
                seq: seq as i64,
                ..line.clone()
            },
        )?;
    }
    Ok(())
}

/// The history row's texts: originals and non-empty translations, one
/// per line, in line order.
fn rebuild_texts(db: &Connection, id: i64) -> Result<()> {
    let lines = read_lines(db, id)?;
    let join = |texts: Vec<&str>| texts.join("\n");
    let source = join(
        lines
            .iter()
            .map(|l| l.original.as_str())
            .filter(|t| !t.is_empty())
            .collect(),
    );
    let result = join(
        lines
            .iter()
            .map(|l| l.translated.as_str())
            .filter(|t| !t.is_empty())
            .collect(),
    );
    db.execute(
        "UPDATE history SET source_text = ?2, result_text = ?3 WHERE id = ?1",
        rusqlite::params![id, source, result],
    )?;
    // Every change to the lines ends here: count it.
    db.execute(
        "UPDATE subtitle_session SET revision = revision + 1 WHERE history_id = ?1",
        [id],
    )?;
    Ok(())
}

/// The `timing` column of a row; unreadable JSON counts as none.
fn timing_of(json: Option<String>) -> Option<StepTiming> {
    json.and_then(|j| serde_json::from_str(&j).ok())
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn phrase_links_follow_their_row_and_version() {
        let s = Storage::open_in_memory().unwrap();
        let id = s
            .append("text", Some("a"), Some("b"), None, false, None)
            .unwrap();
        assert_eq!(s.phrase_links(id, "p", "v1").unwrap(), None);
        s.set_phrase_links(id, "p", "v1", "[[0,1,0,1]]").unwrap();
        assert_eq!(
            s.phrase_links(id, "p", "v1").unwrap().as_deref(),
            Some("[[0,1,0,1]]")
        );
        // Another method version computes again, then replaces.
        assert_eq!(s.phrase_links(id, "p", "v2").unwrap(), None);
        s.set_phrase_links(id, "p", "v2", "[]").unwrap();
        assert_eq!(s.phrase_links(id, "p", "v1").unwrap(), None);
        // Gone with the row, and never stored for a missing row.
        s.delete(id).unwrap();
        assert_eq!(s.phrase_links(id, "p", "v2").unwrap(), None);
        s.set_phrase_links(id, "p", "v2", "[]").unwrap();
        let n: i64 =
            s.db.lock()
                .query_row("SELECT COUNT(*) FROM phrase_links", [], |r| r.get(0))
                .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn every_write_tells_the_listener_and_reads_do_not() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let s = Storage::open_in_memory().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        s.set_on_change(move || {
            c.fetch_add(1, Ordering::SeqCst);
        });
        let id = s
            .append("text", Some("a"), Some("b"), None, false, None)
            .unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        s.recent(10).unwrap();
        s.search("a", 10).unwrap();
        s.entry(id).unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let rec = s.begin_subtitle_record("mic", "en", "ja").unwrap();
        s.append_subtitle_line(rec, 0, 10, "hi", "やあ").unwrap();
        let (_, _) = s.delete_keeping_record(id).unwrap();
        s.clear_all().unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 5);
        // A failed write changes nothing and stays silent.
        assert!(s.append_subtitle_line(9999, 0, 1, "x", "y").is_err());
        assert_eq!(count.load(Ordering::SeqCst), 5);
    }

    #[test]
    fn round_trip_append_then_recent() {
        let s = Storage::open_in_memory().unwrap();
        let id = s
            .append(
                "translate",
                Some("hello"),
                Some("こんにちは"),
                Some("ollama.gemma4"),
                false,
                None,
            )
            .unwrap();
        assert!(id > 0);
        let entries = s.recent(10).unwrap();
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(e.kind, "translate");
        assert_eq!(e.source_text.as_deref(), Some("hello"));
        assert_eq!(e.result_text.as_deref(), Some("こんにちは"));
        assert_eq!(e.provider.as_deref(), Some("ollama.gemma4"));
        assert!(!e.via_cloud);
    }

    #[test]
    fn recent_returns_newest_first() {
        let s = Storage::open_in_memory().unwrap();
        for i in 0..5 {
            s.append("translate", Some(&format!("s{i}")), None, None, false, None)
                .unwrap();
        }
        let entries = s.recent(3).unwrap();
        assert_eq!(entries.len(), 3);
        let ids: Vec<i64> = entries.iter().map(|e| e.id).collect();
        // Newest inserts have the largest ids; ordering must be desc.
        let mut sorted = ids.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(ids, sorted);
    }

    #[test]
    fn prune_older_than_removes_old_rows() {
        let s = Storage::open_in_memory().unwrap();
        // Insert one row, then drop everything dated before "now + 1s".
        s.append("translate", None, None, None, false, None)
            .unwrap();
        let deleted = s.prune_older_than(now_seconds() + 1).unwrap();
        assert_eq!(deleted, 1);
        assert!(s.recent(10).unwrap().is_empty());
    }

    #[test]
    fn prune_to_count_keeps_the_newest_rows() {
        let s = Storage::open_in_memory().unwrap();
        for i in 0..5 {
            s.append("translate", Some(&i.to_string()), None, None, false, None)
                .unwrap();
        }
        assert_eq!(s.prune_to_count(2).unwrap(), 3);
        let left: Vec<_> = s
            .recent(10)
            .unwrap()
            .into_iter()
            .map(|e| e.source_text.unwrap())
            .collect();
        assert_eq!(left, vec!["4", "3"]);
        // 0 means "no cap".
        assert_eq!(s.prune_to_count(0).unwrap(), 0);
        assert_eq!(s.recent(10).unwrap().len(), 2);
    }

    #[test]
    fn apply_retention_zero_keeps_everything() {
        let s = Storage::open_in_memory().unwrap();
        s.append("translate", Some("a"), None, None, false, None)
            .unwrap();
        assert_eq!(s.apply_retention(0, 0).unwrap(), 0);
        assert_eq!(s.apply_retention(30, 10).unwrap(), 0);
        assert_eq!(s.recent(10).unwrap().len(), 1);
    }

    #[test]
    fn via_cloud_flag_is_preserved() {
        let s = Storage::open_in_memory().unwrap();
        s.append("translate", Some("x"), Some("y"), Some("deepl"), true, None)
            .unwrap();
        let entries = s.recent(1).unwrap();
        assert!(entries[0].via_cloud);
    }

    #[test]
    fn empty_database_recent_returns_empty_vec() {
        let s = Storage::open_in_memory().unwrap();
        assert!(s.recent(10).unwrap().is_empty());
    }

    #[test]
    fn recent_with_zero_limit_returns_empty() {
        let s = Storage::open_in_memory().unwrap();
        s.append("translate", Some("x"), Some("y"), None, false, None)
            .unwrap();
        assert!(s.recent(0).unwrap().is_empty());
    }

    #[test]
    fn recent_limit_larger_than_row_count_returns_all_rows() {
        let s = Storage::open_in_memory().unwrap();
        for i in 0..3 {
            s.append("translate", Some(&i.to_string()), None, None, false, None)
                .unwrap();
        }
        assert_eq!(s.recent(1000).unwrap().len(), 3);
    }

    #[test]
    fn empty_string_is_stored_distinct_from_none() {
        let s = Storage::open_in_memory().unwrap();
        // Empty `Some("")` and `None` mean different things (an empty
        // translation vs. no translation). The schema must preserve that.
        s.append("translate", Some(""), Some(""), None, false, None)
            .unwrap();
        s.append("translate", None, None, None, false, None)
            .unwrap();
        let rows = s.recent(10).unwrap();
        // Newest first → row with Nones first, row with empties second.
        assert!(rows[0].source_text.is_none());
        assert_eq!(rows[1].source_text.as_deref(), Some(""));
    }

    #[test]
    fn unicode_is_preserved_in_all_text_fields() {
        let s = Storage::open_in_memory().unwrap();
        s.append(
            "translate",
            Some("猫が鳴く 🐱"),
            Some("Cat meows 🐱"),
            Some("plugin.🔌"),
            true,
            Some("/tmp/猫.png"),
        )
        .unwrap();
        let e = &s.recent(1).unwrap()[0];
        assert_eq!(e.source_text.as_deref(), Some("猫が鳴く 🐱"));
        assert_eq!(e.result_text.as_deref(), Some("Cat meows 🐱"));
        assert_eq!(e.provider.as_deref(), Some("plugin.🔌"));
        assert_eq!(e.image_path.as_deref(), Some("/tmp/猫.png"));
    }

    #[test]
    fn prune_with_epoch_zero_removes_no_rows() {
        let s = Storage::open_in_memory().unwrap();
        s.append("translate", None, None, None, false, None)
            .unwrap();
        assert_eq!(s.prune_older_than(0).unwrap(), 0);
        assert_eq!(s.recent(10).unwrap().len(), 1);
    }

    #[test]
    fn prune_with_epoch_max_removes_everything() {
        let s = Storage::open_in_memory().unwrap();
        for _ in 0..4 {
            s.append("translate", None, None, None, false, None)
                .unwrap();
        }
        let deleted = s.prune_older_than(i64::MAX).unwrap();
        assert_eq!(deleted, 4);
        assert!(s.recent(10).unwrap().is_empty());
    }

    fn page(n: i64, result: &str) -> HistoryPage {
        HistoryPage {
            page: n,
            turn: 1,
            stamp: "10:20".into(),
            result: result.into(),
        }
    }

    #[test]
    fn a_row_keeps_its_file_and_pages_until_it_is_deleted() {
        let s = Storage::open_in_memory().unwrap();
        let id = s
            .append("image", Some("a"), Some("イ"), None, false, None)
            .unwrap();
        s.set_history_path(id, "/docs/猫.png").unwrap();
        s.put_history_page(id, &page(2, "two")).unwrap();
        s.put_history_page(id, &page(1, "one")).unwrap();
        s.put_history_page(id, &page(2, "two again")).unwrap();
        assert_eq!(
            s.entry(id).unwrap().unwrap().image_path.as_deref(),
            Some("/docs/猫.png")
        );
        assert_eq!(
            s.history_pages(id).unwrap(),
            vec![page(1, "one"), page(2, "two again")]
        );
        s.delete(id).unwrap();
        assert!(s.history_pages(id).unwrap().is_empty());
        // A row that is gone takes no page.
        s.put_history_page(id, &page(1, "late")).unwrap();
        assert!(s.history_pages(id).unwrap().is_empty());
    }

    #[test]
    fn delete_removes_only_the_requested_row() {
        let s = Storage::open_in_memory().unwrap();
        let ids: Vec<i64> = (0..3)
            .map(|i| {
                s.append("translate", Some(&format!("s{i}")), None, None, false, None)
                    .unwrap()
            })
            .collect();
        let removed = s.delete(ids[1]).unwrap();
        assert_eq!(removed, 1);
        let remaining: Vec<i64> = s.recent(10).unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(remaining.len(), 2);
        assert!(!remaining.contains(&ids[1]));
        assert!(remaining.contains(&ids[0]));
        assert!(remaining.contains(&ids[2]));
    }

    #[test]
    fn restore_puts_a_deleted_row_back_unchanged() {
        let s = Storage::open_in_memory().unwrap();
        for i in 0..3 {
            s.append(
                "translate",
                Some(&format!("s{i}")),
                Some("r"),
                Some("p"),
                false,
                None,
            )
            .unwrap();
        }
        let timing = StepTiming {
            ocr_ms: Some(40),
            translate_ms: Some(900),
            ..Default::default()
        };
        s.append_with_model(
            "lens",
            Some("s"),
            Some("r"),
            None,
            None,
            false,
            None,
            Some(&timing),
        )
        .unwrap();
        let before = s.recent(10).unwrap();
        let target = before[0].clone();
        assert_eq!(target.timing, Some(timing));
        assert_eq!(s.entry(target.id).unwrap().unwrap().timing, Some(timing));
        assert_eq!(s.delete(target.id).unwrap(), 1);
        assert_eq!(s.restore(&target).unwrap(), 1);
        assert_eq!(s.recent(10).unwrap(), before);
        // 既存 id への復元は無処理（重複挿入・上書きなし）
        assert_eq!(s.restore(&target).unwrap(), 0);
        assert_eq!(s.recent(10).unwrap(), before);
    }

    #[test]
    fn delete_missing_id_is_a_noop() {
        let s = Storage::open_in_memory().unwrap();
        s.append("translate", Some("x"), None, None, false, None)
            .unwrap();
        // Removing a non-existent id must not panic and must not touch
        // any other row.
        assert_eq!(s.delete(9_999_999).unwrap(), 0);
        assert_eq!(s.recent(10).unwrap().len(), 1);
    }

    #[test]
    fn clear_all_empties_the_history() {
        let s = Storage::open_in_memory().unwrap();
        for _ in 0..5 {
            s.append("translate", None, None, None, false, None)
                .unwrap();
        }
        let removed = s.clear_all().unwrap();
        assert_eq!(removed, 5);
        assert!(s.recent(10).unwrap().is_empty());
    }

    #[test]
    fn clear_all_on_empty_db_returns_zero() {
        let s = Storage::open_in_memory().unwrap();
        assert_eq!(s.clear_all().unwrap(), 0);
    }

    #[test]
    fn search_reaches_beyond_the_recent_window() {
        let s = Storage::open_in_memory().unwrap();
        s.append("translate", Some("needle 100%"), None, None, false, None)
            .unwrap();
        for i in 0..50 {
            s.append(
                "translate",
                Some(&format!("hay {i}")),
                None,
                None,
                false,
                None,
            )
            .unwrap();
        }
        let hits = s.search("NEEDLE", 10).unwrap();
        assert_eq!(hits.len(), 1);
        // LIKE wildcards in the query are literal.
        assert_eq!(s.search("100%", 10).unwrap().len(), 1);
        assert_eq!(s.search("1_0", 10).unwrap().len(), 0);
    }

    #[test]
    fn garbage_file_is_moved_aside_and_recreated() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("moonlens.db");
        std::fs::write(&db, b"this is not a sqlite database at all, just text....").unwrap();
        assert!(Storage::open_at(&db, dir.path()).is_err());
        let s = Storage::open_at_or_recover(db.clone(), dir.path().to_path_buf()).unwrap();
        s.append("translate", Some("x"), None, None, false, None)
            .unwrap();
        let aside = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().contains(".db.broken-"));
        assert!(aside);
    }

    #[test]
    fn newer_schema_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("moonlens.db");
        {
            let c = Connection::open(&db).unwrap();
            c.pragma_update(None, "user_version", Storage::SCHEMA_VERSION + 1)
                .unwrap();
        }
        assert!(Storage::open_at(&db, dir.path()).is_err());
    }

    #[test]
    fn very_long_text_round_trips() {
        // 1 MiB of text: common ceiling for pathological OCR output. The
        // schema must not truncate or reject.
        let big = "あ".repeat(300_000); // ~900 KB in UTF-8
        let s = Storage::open_in_memory().unwrap();
        s.append("translate", Some(&big), None, None, false, None)
            .unwrap();
        let e = &s.recent(1).unwrap()[0];
        assert_eq!(e.source_text.as_ref().map(|s| s.len()), Some(big.len()));
    }

    fn line(
        seq: i64,
        start_ms: i64,
        end_ms: i64,
        original: &str,
        translated: &str,
    ) -> SubtitleLine {
        SubtitleLine {
            seq,
            start_ms,
            end_ms,
            original: original.into(),
            translated: translated.into(),
        }
    }

    fn record_with_three_lines(s: &Storage) -> i64 {
        let id = s.begin_subtitle_record("スピーカー", "auto", "ja").unwrap();
        s.append_subtitle_line(id, 0, 1000, "one", "一").unwrap();
        s.append_subtitle_line(id, 1000, 2500, "two", "").unwrap();
        s.append_subtitle_line(id, 2500, 4000, "three", "三")
            .unwrap();
        id
    }

    fn table_count(s: &Storage, table: &str) -> i64 {
        s.db.lock()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn a_conversation_record_keeps_its_mark_through_delete_and_restore() {
        let s = Storage::open_in_memory().unwrap();
        let id = s.begin_subtitle_record_of("mic", "en", "ja", true).unwrap();
        let entry = s.entry(id).unwrap().unwrap();
        let (_, record) = s.delete_keeping_record(id).unwrap();
        assert!(record.as_ref().unwrap().conversation);
        s.restore_with_record(&entry, record.as_ref()).unwrap();
        assert!(s.subtitle_record(id).unwrap().unwrap().conversation);
        // Live subtitles are not marked.
        let plain = s.begin_subtitle_record("speaker", "en", "ja").unwrap();
        assert!(!s.subtitle_record(plain).unwrap().unwrap().conversation);
    }

    #[test]
    fn a_database_from_before_conversations_gains_the_mark_unset() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE subtitle_session (
                history_id INTEGER PRIMARY KEY,
                source TEXT NOT NULL,
                source_language TEXT NOT NULL,
                target_language TEXT NOT NULL,
                revision INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at INTEGER NOT NULL,
                kind TEXT NOT NULL,
                source_text TEXT,
                result_text TEXT,
                provider TEXT,
                via_cloud INTEGER,
                image_path TEXT
             );
             INSERT INTO history (id, created_at, kind) VALUES (7, 1, 'subtitle');
             INSERT INTO subtitle_session VALUES (7, 'speaker', 'en', 'ja', 3);",
        )
        .unwrap();
        Storage::migrate(&db).unwrap();
        // Running it again leaves the column alone.
        Storage::migrate(&db).unwrap();
        let rec = read_record(&db, 7).unwrap().unwrap();
        assert!(!rec.conversation);
        assert_eq!(rec.revision, 3);
    }

    #[test]
    fn subtitle_record_round_trips_with_history_row() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        let row = s.entry(id).unwrap().unwrap();
        assert_eq!(row.kind, "subtitle");
        assert_eq!(row.source_text.as_deref(), Some("one\ntwo\nthree"));
        // The empty translation is not joined.
        assert_eq!(row.result_text.as_deref(), Some("一\n三"));
        assert_eq!(s.recent(10).unwrap().len(), 1);
        let rec = s.subtitle_record(id).unwrap().unwrap();
        assert_eq!(rec.history_id, id);
        assert_eq!(rec.source, "スピーカー");
        assert_eq!(rec.source_language, "auto");
        assert_eq!(rec.target_language, "ja");
        assert_eq!(
            rec.lines,
            vec![
                line(0, 0, 1000, "one", "一"),
                line(1, 1000, 2500, "two", ""),
                line(2, 2500, 4000, "three", "三"),
            ]
        );
    }

    #[test]
    fn begun_record_is_empty_and_ordinary_rows_have_none() {
        let s = Storage::open_in_memory().unwrap();
        let id = s.begin_subtitle_record("mic", "en", "ja").unwrap();
        assert!(s.subtitle_record(id).unwrap().unwrap().lines.is_empty());
        let plain = s
            .append("translate", Some("x"), None, None, false, None)
            .unwrap();
        assert!(s.subtitle_record(plain).unwrap().is_none());
        assert!(s.subtitle_record(9_999).unwrap().is_none());
    }

    #[test]
    fn append_to_a_missing_record_fails() {
        let s = Storage::open_in_memory().unwrap();
        let plain = s
            .append("translate", Some("x"), None, None, false, None)
            .unwrap();
        assert!(s.append_subtitle_line(plain, 0, 1, "a", "b").is_err());
        assert!(s.append_subtitle_line(404, 0, 1, "a", "b").is_err());
    }

    #[test]
    fn merging_consecutive_lines_spans_them_and_keeps_order() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        s.revise_subtitle_lines(id, &[0, 1], &[("one two", "一二")], 3)
            .unwrap();
        let rec = s.subtitle_record(id).unwrap().unwrap();
        assert_eq!(
            rec.lines,
            vec![
                line(0, 0, 2500, "one two", "一二"),
                line(1, 2500, 4000, "three", "三"),
            ]
        );
        let row = s.entry(id).unwrap().unwrap();
        assert_eq!(row.source_text.as_deref(), Some("one two\nthree"));
        assert_eq!(row.result_text.as_deref(), Some("一二\n三"));
        // A later append continues after the renumbered lines.
        let next = s
            .append_subtitle_line(id, 4000, 5000, "four", "四")
            .unwrap();
        assert_eq!(next.seq, 2);
    }

    #[test]
    fn merging_the_middle_or_a_missing_range() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        assert!(s
            .revise_subtitle_lines(id, &[5, 6], &[("x", "y")], 3)
            .is_err());
        s.revise_subtitle_lines(id, &[1], &[("TWO", "二")], 3)
            .unwrap();
        // The lines are not the ones the caller knows.
        assert!(s.revise_subtitle_lines(id, &[1], &[("x", "y")], 2).is_err());
        let rec = s.subtitle_record(id).unwrap().unwrap();
        assert_eq!(rec.lines[1], line(1, 1000, 2500, "TWO", "二"));
        assert_eq!(rec.lines.len(), 3);
    }

    #[test]
    fn revising_lines_apart_keeps_the_line_between() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        s.revise_subtitle_lines(id, &[0, 2], &[("one three", "一三")], 3)
            .unwrap();
        let rec = s.subtitle_record(id).unwrap().unwrap();
        assert_eq!(
            rec.lines,
            vec![
                line(0, 0, 4000, "one three", "一三"),
                line(1, 1000, 2500, "two", ""),
            ]
        );
    }

    #[test]
    fn revising_into_two_lines_shares_the_time_and_into_none_removes() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        s.revise_subtitle_lines(id, &[0, 1], &[("abcd", "ア"), ("e", "")], 3)
            .unwrap();
        let rec = s.subtitle_record(id).unwrap().unwrap();
        assert_eq!(
            rec.lines,
            vec![
                line(0, 0, 2000, "abcd", "ア"),
                line(1, 2000, 2500, "e", ""),
                line(2, 2500, 4000, "three", "三"),
            ]
        );
        s.revise_subtitle_lines(id, &[0, 1], &[], 3).unwrap();
        let rec = s.subtitle_record(id).unwrap().unwrap();
        assert_eq!(rec.lines, vec![line(0, 2500, 4000, "three", "三")]);
        let row = s.entry(id).unwrap().unwrap();
        assert_eq!(row.source_text.as_deref(), Some("three"));
    }

    #[test]
    fn replacing_lines_renumbers_and_rebuilds_texts() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        let new = vec![
            line(7, 0, 500, "alpha", "ア"),
            line(3, 500, 900, "beta", ""),
        ];
        let read = s.subtitle_record(id).unwrap().unwrap().revision;
        let written = s.replace_subtitle_lines(id, read, &new).unwrap();
        let rec = s.subtitle_record(id).unwrap().unwrap();
        assert_eq!(rec.revision, written);
        assert_eq!(
            rec.lines,
            vec![
                line(0, 0, 500, "alpha", "ア"),
                line(1, 500, 900, "beta", "")
            ]
        );
        let row = s.entry(id).unwrap().unwrap();
        assert_eq!(row.source_text.as_deref(), Some("alpha\nbeta"));
        assert_eq!(row.result_text.as_deref(), Some("ア"));
        // Replacing with nothing empties the record but keeps it.
        s.replace_subtitle_lines(id, written, &[]).unwrap();
        assert!(s.subtitle_record(id).unwrap().unwrap().lines.is_empty());
    }

    #[test]
    fn deleting_hands_back_the_record_as_it_was_for_undo() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        let entry = s.entry(id).unwrap().unwrap();
        let (n, record) = s.delete_keeping_record(id).unwrap();
        assert_eq!(n, 1);
        assert_eq!(record.as_ref().unwrap().lines.len(), 3);
        assert!(s.subtitle_record(id).unwrap().is_none());
        s.restore_with_record(&entry, record.as_ref()).unwrap();
        assert_eq!(s.subtitle_record(id).unwrap(), record);
        // A row without a record, and a missing row.
        let plain = s
            .append("text", Some("a"), None, None, false, None)
            .unwrap();
        assert_eq!(s.delete_keeping_record(plain).unwrap(), (1, None));
        assert_eq!(s.delete_keeping_record(plain).unwrap(), (0, None));
    }

    #[test]
    fn restoring_with_an_older_row_takes_the_texts_from_the_lines() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        // The list was loaded, then one more line was recorded.
        let stale = s.entry(id).unwrap().unwrap();
        s.append_subtitle_line(id, 4000, 5000, "four", "四")
            .unwrap();
        let current = s.entry(id).unwrap().unwrap();
        let (_, record) = s.delete_keeping_record(id).unwrap();
        s.restore_with_record(&stale, record.as_ref()).unwrap();
        assert_eq!(s.entry(id).unwrap().unwrap(), current);
        assert_eq!(s.subtitle_record(id).unwrap(), record);
        assert_eq!(s.search("four", 10).unwrap().len(), 1);
    }

    #[test]
    fn replacing_lines_read_before_a_new_line_was_recorded_changes_nothing() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        let read = s.subtitle_record(id).unwrap().unwrap();
        // The run is still recording while the lines are re-translated.
        s.append_subtitle_line(id, 4000, 5000, "four", "四")
            .unwrap();
        assert!(s
            .replace_subtitle_lines(id, read.revision, &read.lines[..1])
            .is_err());
        assert_eq!(s.subtitle_record(id).unwrap().unwrap().lines.len(), 4);
    }

    #[test]
    fn replacing_lines_without_a_record_fails_and_writes_nothing() {
        let s = Storage::open_in_memory().unwrap();
        let plain = s
            .append("translate", Some("x"), Some("y"), None, false, None)
            .unwrap();
        assert!(s
            .replace_subtitle_lines(plain, 0, &[line(0, 0, 1, "a", "b")])
            .is_err());
        assert_eq!(table_count(&s, "subtitle_line"), 0);
        let row = s.entry(plain).unwrap().unwrap();
        assert_eq!(row.source_text.as_deref(), Some("x"));
    }

    #[test]
    fn every_delete_path_removes_the_record() {
        // delete
        let s = Storage::open_in_memory().unwrap();
        let keep = record_with_three_lines(&s);
        let gone = record_with_three_lines(&s);
        s.delete(gone).unwrap();
        assert!(s.subtitle_record(gone).unwrap().is_none());
        assert!(s.subtitle_record(keep).unwrap().is_some());
        assert_eq!(table_count(&s, "subtitle_session"), 1);
        assert_eq!(table_count(&s, "subtitle_line"), 3);

        // prune_to_count
        let s = Storage::open_in_memory().unwrap();
        let old = record_with_three_lines(&s);
        let new = record_with_three_lines(&s);
        s.prune_to_count(1).unwrap();
        assert!(s.subtitle_record(old).unwrap().is_none());
        assert!(s.subtitle_record(new).unwrap().is_some());
        assert_eq!(table_count(&s, "subtitle_line"), 3);

        // prune_older_than
        let s = Storage::open_in_memory().unwrap();
        record_with_three_lines(&s);
        s.prune_older_than(now_seconds() + 1).unwrap();
        assert_eq!(table_count(&s, "subtitle_session"), 0);
        assert_eq!(table_count(&s, "subtitle_line"), 0);

        // clear_all
        let s = Storage::open_in_memory().unwrap();
        record_with_three_lines(&s);
        record_with_three_lines(&s);
        s.clear_all().unwrap();
        assert_eq!(table_count(&s, "subtitle_session"), 0);
        assert_eq!(table_count(&s, "subtitle_line"), 0);
    }

    #[test]
    fn restore_with_record_puts_everything_back() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        let entry = s.entry(id).unwrap().unwrap();
        let record = s.subtitle_record(id).unwrap().unwrap();
        s.delete(id).unwrap();
        assert_eq!(s.restore_with_record(&entry, Some(&record)).unwrap(), 1);
        assert_eq!(s.entry(id).unwrap().unwrap(), entry);
        assert_eq!(s.subtitle_record(id).unwrap().unwrap(), record);
        // Already present: nothing is written again.
        let read = s.subtitle_record(id).unwrap().unwrap().revision;
        s.replace_subtitle_lines(id, read, &[]).unwrap();
        assert_eq!(s.restore_with_record(&entry, Some(&record)).unwrap(), 0);
        assert!(s.subtitle_record(id).unwrap().unwrap().lines.is_empty());
    }

    #[test]
    fn restore_without_a_record_leaves_no_session() {
        let s = Storage::open_in_memory().unwrap();
        let id = record_with_three_lines(&s);
        let entry = s.entry(id).unwrap().unwrap();
        s.delete(id).unwrap();
        assert_eq!(s.restore(&entry).unwrap(), 1);
        assert!(s.subtitle_record(id).unwrap().is_none());
    }

    #[test]
    fn opening_purges_records_of_rows_an_older_build_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("moonlens.db");
        {
            let s = Storage::open_at(&path, dir.path()).unwrap();
            let id = record_with_three_lines(&s);
            // What an older build does: delete the row only.
            s.db.lock()
                .execute("DELETE FROM history WHERE id = ?1", [id])
                .unwrap();
            assert_eq!(table_count(&s, "subtitle_line"), 3);
        }
        let s = Storage::open_at(&path, dir.path()).unwrap();
        assert_eq!(table_count(&s, "subtitle_session"), 0);
        assert_eq!(table_count(&s, "subtitle_line"), 0);
    }

    #[test]
    fn subtitle_tables_do_not_change_the_schema_version() {
        let s = Storage::open_in_memory().unwrap();
        let v: i64 =
            s.db.lock()
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
        assert_eq!(v, 1);
    }
}
