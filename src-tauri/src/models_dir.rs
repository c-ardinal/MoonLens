//! The folder models are kept in, and moving them to another one.
//!
//! `storage.models_dir` names the folder (empty: the built-in one, see
//! [`crate::providers::ocr_ocrs::builtin_models_dir`]). Every catalog
//! resolves its folder through [`crate::providers::ocr_ocrs::default_models_dir`],
//! which reads [`custom`], so a change applies to the next download or
//! model load without a restart.
//!
//! A move never loses a model: every file is copied (to a temporary name,
//! flushed, renamed into place) before the setting switches, and an
//! original is deleted only once a copy of the same size sits in the new
//! folder. Files that cannot be deleted yet (still loaded, e.g. the ONNX
//! Runtime library) stay listed in a marker file in the new folder;
//! [`finish_pending`] deletes them at the next start.
//! Files already in the destination are never overwritten: an identical
//! one (same size) is kept and counts as moved, a different one stops the
//! move before anything is copied.

use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use parking_lot::RwLock;

/// Lists, in the new folder, the folder a move came from; removed once
/// every moved original is gone.
pub const MOVED_FROM_MARKER: &str = ".moonlens-moved-from";
/// Suffix of a file being copied; renamed away once complete.
const COPY_SUFFIX: &str = ".moonlens-copy";

static CUSTOM: RwLock<Option<PathBuf>> = RwLock::new(None);

/// The folder the user chose, if any.
pub fn custom() -> Option<PathBuf> {
    CUSTOM.read().clone()
}

/// Apply `storage.models_dir`. Returns true when the folder changed.
/// A relative path is ignored (the built-in folder is used): it would
/// depend on the working directory.
pub fn apply(setting: &str) -> bool {
    let next = parse(setting);
    if !setting.trim().is_empty() && next.is_none() {
        tracing::warn!("storage.models_dir is not an absolute path, ignored: {setting}");
    }
    let mut cur = CUSTOM.write();
    if *cur == next {
        return false;
    }
    *cur = next;
    true
}

fn parse(setting: &str) -> Option<PathBuf> {
    let s = setting.trim();
    (!s.is_empty())
        .then(|| PathBuf::from(s))
        .filter(|p| p.is_absolute())
}

/// What a move from `from` to `to` would do.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Files to copy (relative paths) and their sizes.
    pub copy: Vec<(PathBuf, u64)>,
    /// Files the destination already holds with the same size.
    pub present: Vec<PathBuf>,
}

impl Plan {
    pub fn bytes(&self) -> u64 {
        self.copy.iter().map(|(_, n)| n).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.copy.is_empty() && self.present.is_empty()
    }
    /// Every file the new folder holds a verified copy of once [`copy`]
    /// succeeded: only these originals may be deleted.
    pub fn moved(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.copy.iter().map(|(r, _)| r.clone()).collect();
        out.extend(self.present.iter().cloned());
        out
    }
}

/// Why a folder cannot take the models.
#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// The folder in use now.
    Same,
    /// Inside the folder in use, or containing it.
    Nested,
    NotAbsolute,
    /// The destination holds another file under this name.
    Conflict(PathBuf),
    /// A linked folder: its files live elsewhere and are not moved.
    LinkedFolder(PathBuf),
    /// A file or folder that could not be read (access, I/O error).
    Unreadable(PathBuf),
    NoSpace {
        need: u64,
        free: u64,
    },
}

/// Whether `to` can become the models folder instead of `from`.
pub fn check_target(from: &Path, to: &Path) -> Result<(), Problem> {
    if !to.is_absolute() {
        return Err(Problem::NotAbsolute);
    }
    let (f, t) = (normalize(from), normalize(to));
    if f == t {
        return Err(Problem::Same);
    }
    if t.starts_with(&f) || f.starts_with(&t) {
        return Err(Problem::Nested);
    }
    Ok(())
}

/// Path with `.` / `..` folded and, where the folder exists, links
/// resolved, so two spellings of one folder compare equal.
fn normalize(p: &Path) -> PathBuf {
    let mut lexical = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                lexical.pop();
            }
            c => lexical.push(c),
        }
    }
    // The nearest existing parent in its canonical spelling (e.g. Windows
    // short 8.3 names expanded), then the part that does not exist yet.
    let mut base = lexical.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(c) = dunce_canonical(base) {
            return rest.iter().rev().fold(c, |acc, part| acc.join(part));
        }
        match (base.parent(), base.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                base = parent;
            }
            _ => return lexical,
        }
    }
}

/// `canonicalize` without Windows' `\\?\` prefix (which would make an
/// existing and a not yet existing folder never compare equal).
fn dunce_canonical(p: &Path) -> std::io::Result<PathBuf> {
    let c = std::fs::canonicalize(p)?;
    #[cfg(windows)]
    {
        let s = c.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            if !rest.starts_with("UNC\\") {
                return Ok(PathBuf::from(rest));
            }
        }
    }
    Ok(c)
}

/// Every file under `from` and what moving it to `to` takes.
pub fn plan(from: &Path, to: &Path) -> Result<Plan, Problem> {
    let mut plan = Plan::default();
    let (mut found, mut skipped) = (Vec::new(), Skipped::default());
    walk(from, Path::new(""), &mut found, &mut skipped);
    if let Some(rel) = skipped.unreadable.into_iter().next() {
        return Err(Problem::Unreadable(rel));
    }
    if let Some(link) = skipped.links.into_iter().next() {
        return Err(Problem::LinkedFolder(link));
    }
    found.sort();
    let source = normalize(from);
    for (rel, size) in found {
        let dst = to.join(&rel);
        // A link in the destination back into the source would make the
        // "copy" the original itself.
        if resolves_into(&dst, &source) {
            return Err(Problem::Nested);
        }
        match std::fs::metadata(&dst) {
            Ok(md) if md.is_file() && md.len() == size && same_content(&from.join(&rel), &dst) => {
                plan.present.push(rel)
            }
            Ok(_) => return Err(Problem::Conflict(rel)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => plan.copy.push((rel, size)),
            Err(_) => return Err(Problem::Unreadable(rel)),
        }
    }
    Ok(plan)
}

/// Whether `path` (or, while it does not exist, its nearest existing
/// parent) lies inside `root` once links are followed.
fn resolves_into(path: &Path, root: &Path) -> bool {
    let mut p = path;
    loop {
        if p.exists() {
            return dunce_canonical(p).is_ok_and(|c| c.starts_with(root));
        }
        match p.parent() {
            Some(parent) => p = parent,
            None => return false,
        }
    }
}

/// Byte-for-byte equality of two files.
fn same_content(a: &Path, b: &Path) -> bool {
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let (mut ba, mut bb) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let Ok(n) = read_full(&mut fa, &mut ba) else {
            return false;
        };
        let Ok(m) = read_full(&mut fb, &mut bb) else {
            return false;
        };
        if n != m || ba[..n] != bb[..m] {
            return false;
        }
        if n == 0 {
            return true;
        }
    }
}

fn read_full(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Fail when the volume of `to` cannot take `plan` (leaving `margin`).
pub fn check_space(plan: &Plan, free: Option<u64>, margin: u64) -> Result<(), Problem> {
    let need = plan.bytes();
    match free {
        Some(free) if need > 0 && need.saturating_add(margin) > free => {
            Err(Problem::NoSpace { need, free })
        }
        _ => Ok(()),
    }
}

/// Every file under `root` with its size. A linked file counts as the
/// file it points to (its content is copied; deleting the original only
/// drops the link). A linked folder is not entered: its files belong to
/// another place, so it goes to `links` instead.
/// What [`walk`] found besides plain files.
#[derive(Default)]
struct Skipped {
    /// Linked folders (not entered).
    links: Vec<PathBuf>,
    /// Entries that could not be read: the listing is incomplete.
    unreadable: Vec<PathBuf>,
}

fn walk(root: &Path, rel: &Path, out: &mut Vec<(PathBuf, u64)>, skipped: &mut Skipped) {
    let rd = match std::fs::read_dir(root.join(rel)) {
        Ok(rd) => rd,
        // No folder yet: nothing in it.
        Err(e) if rel.as_os_str().is_empty() && e.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            skipped.unreadable.push(rel.to_path_buf());
            return;
        }
    };
    for e in rd {
        let Ok(e) = e else {
            skipped.unreadable.push(rel.to_path_buf());
            continue;
        };
        let name = e.file_name();
        let r = rel.join(&name);
        let Ok(t) = e.file_type() else {
            skipped.unreadable.push(r);
            continue;
        };
        if t.is_dir() {
            walk(root, &r, out, skipped);
            continue;
        }
        let md = if t.is_symlink() {
            match std::fs::metadata(e.path()) {
                Ok(md) if md.is_dir() => {
                    skipped.links.push(r);
                    continue;
                }
                Ok(md) => md,
                // A link to nothing holds no model.
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => {
                    skipped.unreadable.push(r);
                    continue;
                }
            }
        } else {
            match e.metadata() {
                Ok(md) => md,
                Err(_) => {
                    skipped.unreadable.push(r);
                    continue;
                }
            }
        };
        if !md.is_file() {
            continue;
        }
        let n = name.to_string_lossy();
        // Leftovers of an earlier move, never models.
        if (rel.as_os_str().is_empty() && n == MOVED_FROM_MARKER) || n.ends_with(COPY_SUFFIX) {
            continue;
        }
        out.push((r, md.len()));
    }
}

#[cfg(test)]
fn files(root: &Path) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    walk(root, Path::new(""), &mut out, &mut Skipped::default());
    out
}

/// Point the provider paths (`model_path`, `models_dir`) of `config`
/// that lie inside `from` at the same place inside `to`. True when one
/// changed.
pub fn rebase_paths(config: &mut serde_json::Value, from: &Path, to: &Path) -> bool {
    let Some(obj) = config.as_object_mut() else {
        return false;
    };
    let mut changed = false;
    for key in ["model_path", "models_dir"] {
        let Some(serde_json::Value::String(p)) = obj.get_mut(key) else {
            continue;
        };
        let path = PathBuf::from(p.as_str());
        if let Ok(rel) = path.strip_prefix(from) {
            *p = to.join(rel).to_string_lossy().into_owned();
            changed = true;
        }
    }
    changed
}

/// `progress(copied_bytes, total_bytes)`.
pub type Progress<'a> = &'a (dyn Fn(u64, u64) + Sync);

/// Copy the files of `plan` from `from` into `to`; returns the files
/// made. On failure the copies made so far are removed again and `from`
/// is untouched.
pub fn copy(
    plan: &Plan,
    from: &Path,
    to: &Path,
    progress: Progress,
) -> std::io::Result<Vec<PathBuf>> {
    let total = plan.bytes();
    let mut done = 0u64;
    let mut made: Vec<PathBuf> = Vec::new();
    let result = (|| {
        std::fs::create_dir_all(to)?;
        for (rel, _) in &plan.copy {
            let dst = to.join(rel);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let tmp = with_suffix(&dst);
            copy_file(&from.join(rel), &tmp, &mut |n| {
                done += n;
                progress(done, total);
            })
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&tmp);
            })?;
            std::fs::rename(&tmp, &dst).inspect_err(|_| {
                let _ = std::fs::remove_file(&tmp);
            })?;
            made.push(dst);
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(made),
        Err(e) => {
            discard(&made);
            Err(e)
        }
    }
}

/// Delete the files a [`copy`] made (the switch did not happen).
pub fn discard(made: &[PathBuf]) {
    for p in made {
        let _ = std::fs::remove_file(p);
    }
}

fn with_suffix(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(COPY_SUFFIX);
    PathBuf::from(s)
}

fn copy_file(src: &Path, dst: &Path, step: &mut dyn FnMut(u64)) -> std::io::Result<()> {
    let mut input = std::fs::File::open(src)?;
    let mut output = std::fs::File::create(dst)?;
    let mut buf = vec![0u8; 4 << 20];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        output.write_all(&buf[..n])?;
        step(n as u64);
    }
    output.sync_all()
}

/// Record in `to` that `moved` came from `from` (one path per line).
pub fn write_marker(from: &Path, to: &Path, moved: &[PathBuf]) -> std::io::Result<()> {
    let mut text = from.to_string_lossy().into_owned();
    for rel in moved {
        text.push('\n');
        text.push_str(&rel.to_string_lossy());
    }
    std::fs::write(to.join(MOVED_FROM_MARKER), text)
}

/// Delete the originals `moved` under `from` that `to` still holds a
/// same-size copy of (outside `from`), then the folders left empty.
/// Other files are never touched. Returns how many originals remain
/// (in use).
pub fn remove_originals(from: &Path, to: &Path, moved: &[PathBuf]) -> usize {
    let source = normalize(from);
    let mut left = 0;
    for rel in moved {
        // Only plain relative paths: a record never reaches outside `from`.
        if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
            continue;
        }
        let original = from.join(rel);
        if !original.parent().is_some_and(|p| resolves_into(p, &source)) {
            continue;
        }
        let Ok(md) = std::fs::metadata(&original) else {
            continue;
        };
        let copy = to.join(rel);
        let copied = !resolves_into(&copy, &source)
            && std::fs::metadata(&copy).is_ok_and(|m| m.is_file() && m.len() == md.len());
        if !copied || std::fs::remove_file(&original).is_err() {
            left += 1;
        }
    }
    let _ = std::fs::remove_file(from.join(MOVED_FROM_MARKER));
    remove_empty_dirs(from);
    left
}

fn remove_empty_dirs(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.filter_map(|e| e.ok()) {
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                remove_empty_dirs(&e.path());
            }
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// A move into `root` still has originals to delete.
pub fn has_pending(root: &Path) -> bool {
    root.join(MOVED_FROM_MARKER).exists()
}

/// At start: finish a move into `root` whose originals could not all be
/// deleted then. The marker stays while some of them remain.
pub fn finish_pending(root: &Path) {
    let marker = root.join(MOVED_FROM_MARKER);
    let Ok(text) = std::fs::read_to_string(&marker) else {
        return;
    };
    let mut lines = text.lines();
    let from = PathBuf::from(lines.next().unwrap_or("").trim());
    let moved: Vec<PathBuf> = lines.filter(|l| !l.is_empty()).map(PathBuf::from).collect();
    if from.as_os_str().is_empty() || check_target(&from, root).is_err() {
        let _ = std::fs::remove_file(&marker);
        return;
    }
    let left = if from.is_dir() {
        remove_originals(&from, root, &moved)
    } else {
        0
    };
    if left == 0 {
        let _ = std::fs::remove_file(&marker);
    } else {
        tracing::warn!("{left} moved models in {} are still in use", from.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, rel: &str, bytes: &[u8]) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    fn noop(_: u64, _: u64) {}

    #[test]
    fn same_nested_and_relative_targets_are_refused() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a");
        std::fs::create_dir_all(&a).unwrap();
        assert_eq!(check_target(&a, &a.join(".")), Err(Problem::Same));
        assert_eq!(check_target(&a, &a.join("sub")), Err(Problem::Nested));
        assert_eq!(check_target(&a, t.path()), Err(Problem::Nested));
        assert_eq!(
            check_target(&a, Path::new("rel")),
            Err(Problem::NotAbsolute)
        );
        assert_eq!(check_target(&a, &t.path().join("b")), Ok(()));
    }

    #[test]
    fn move_copies_everything_then_deletes_originals() {
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("old"), t.path().join("new"));
        put(&from, "llm/m.gguf", b"model");
        put(&from, "whisper/w.bin", b"speech");
        put(&from, "det.onnx", b"ocr");
        let plan = plan(&from, &to).unwrap();
        assert_eq!(plan.bytes(), 14);
        let seen = std::sync::Mutex::new(0);
        copy(&plan, &from, &to, &|d, total| {
            assert_eq!(total, 14);
            *seen.lock().unwrap() = d;
        })
        .unwrap();
        assert_eq!(*seen.lock().unwrap(), 14);
        assert_eq!(std::fs::read(to.join("llm/m.gguf")).unwrap(), b"model");
        assert_eq!(remove_originals(&from, &to, &plan.moved()), 0);
        assert!(!from.exists());
        assert_eq!(std::fs::read(to.join("whisper/w.bin")).unwrap(), b"speech");
    }

    #[test]
    fn identical_files_in_target_are_kept_and_different_ones_stop_the_move() {
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("old"), t.path().join("new"));
        put(&from, "llm/m.gguf", b"model");
        put(&to, "llm/m.gguf", b"model");
        put(&to, "other.txt", b"kept");
        let p = plan(&from, &to).unwrap();
        assert!(p.copy.is_empty());
        assert_eq!(p.present, vec![PathBuf::from("llm/m.gguf")]);

        put(&from, "x.bin", b"aaaa");
        put(&to, "x.bin", b"b");
        assert_eq!(
            plan(&from, &to),
            Err(Problem::Conflict(PathBuf::from("x.bin")))
        );
        assert_eq!(std::fs::read(to.join("x.bin")).unwrap(), b"b");

        // Same name and length, other bytes: not a copy either.
        put(&to, "x.bin", b"bbbb");
        assert_eq!(
            plan(&from, &to),
            Err(Problem::Conflict(PathBuf::from("x.bin")))
        );
    }

    #[test]
    fn a_failed_copy_leaves_no_partial_files() {
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("old"), t.path().join("new"));
        put(&from, "a.bin", b"a");
        put(&from, "b.bin", b"b");
        let mut p = plan(&from, &to).unwrap();
        // A file that vanished after planning makes the copy fail.
        p.copy.push((PathBuf::from("gone.bin"), 1));
        assert!(copy(&p, &from, &to, &noop).is_err());
        let left = files(&to);
        assert!(left.is_empty(), "{left:?}");
        assert!(from.join("a.bin").exists() && from.join("b.bin").exists());
    }

    #[test]
    fn only_moved_originals_with_a_copy_are_deleted() {
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("old"), t.path().join("new"));
        put(&from, "a.bin", b"a");
        put(&from, "late.bin", b"written after the copy");
        put(&from, "gone.bin", b"copy deleted since");
        put(&to, "a.bin", b"a");
        put(&to, "late.bin", b"written after the copy");
        let moved = [PathBuf::from("a.bin"), PathBuf::from("gone.bin")];
        assert_eq!(remove_originals(&from, &to, &moved), 1);
        assert!(from.join("gone.bin").exists());
        assert!(from.join("late.bin").exists());
        assert!(!from.join("a.bin").exists());
    }

    #[test]
    fn space_check_counts_only_files_to_copy() {
        let p = Plan {
            copy: vec![(PathBuf::from("a"), 100)],
            present: vec![],
        };
        assert_eq!(check_space(&p, Some(150), 10), Ok(()));
        assert_eq!(
            check_space(&p, Some(105), 10),
            Err(Problem::NoSpace {
                need: 100,
                free: 105
            })
        );
        assert_eq!(check_space(&p, None, 10), Ok(()));
        assert_eq!(check_space(&Plan::default(), Some(0), 10), Ok(()));
    }

    #[test]
    fn pending_originals_are_deleted_at_start() {
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("old"), t.path().join("new"));
        put(&from, "lib.dll", b"runtime");
        put(&from, "user-file.txt", b"not ours");
        put(&to, "lib.dll", b"runtime");
        write_marker(&from, &to, &[PathBuf::from("lib.dll")]).unwrap();
        finish_pending(&to);
        assert!(!from.join("lib.dll").exists());
        assert!(from.join("user-file.txt").exists());
        assert!(!to.join(MOVED_FROM_MARKER).exists());
        assert!(!has_pending(&to));
    }

    #[test]
    fn a_record_with_originals_still_present_stays() {
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("old"), t.path().join("new"));
        put(&from, "lib.dll", b"runtime");
        // The copy is gone: the original must stay, and so must the record.
        std::fs::create_dir_all(&to).unwrap();
        write_marker(&from, &to, &[PathBuf::from("lib.dll")]).unwrap();
        finish_pending(&to);
        assert!(from.join("lib.dll").exists());
        assert!(has_pending(&to));
    }

    #[test]
    fn marker_and_copy_leftovers_are_not_moved() {
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("old"), t.path().join("new"));
        put(&from, MOVED_FROM_MARKER, b"/elsewhere");
        put(&from, "m.gguf.moonlens-copy", b"half");
        put(&from, "m.gguf", b"m");
        let p = plan(&from, &to).unwrap();
        assert_eq!(p.copy, vec![(PathBuf::from("m.gguf"), 1)]);
    }

    #[test]
    fn apply_ignores_relative_paths() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("  "), None);
        assert_eq!(parse("models"), None);
        let abs = std::env::temp_dir().join("m");
        assert_eq!(parse(&abs.to_string_lossy()), Some(abs));
    }

    #[cfg(unix)]
    #[test]
    fn linked_files_are_copied_and_linked_folders_stop_the_move() {
        let t = tempfile::tempdir().unwrap();
        let (from, to, elsewhere) = (
            t.path().join("old"),
            t.path().join("new"),
            t.path().join("x"),
        );
        put(&elsewhere, "m.gguf", b"model");
        std::fs::create_dir_all(from.join("llm")).unwrap();
        std::os::unix::fs::symlink(elsewhere.join("m.gguf"), from.join("llm/m.gguf")).unwrap();
        let p = plan(&from, &to).unwrap();
        assert_eq!(p.copy, vec![(PathBuf::from("llm/m.gguf"), 5)]);
        copy(&p, &from, &to, &noop).unwrap();
        assert_eq!(std::fs::read(to.join("llm/m.gguf")).unwrap(), b"model");
        assert_eq!(remove_originals(&from, &to, &p.moved()), 0);
        // Only the link went; the file it pointed to stays.
        assert!(elsewhere.join("m.gguf").exists());

        std::fs::create_dir_all(&from).unwrap();
        std::os::unix::fs::symlink(&elsewhere, from.join("whisper")).unwrap();
        assert_eq!(
            plan(&from, &to),
            Err(Problem::LinkedFolder(PathBuf::from("whisper")))
        );
    }

    #[test]
    fn provider_paths_inside_the_old_folder_follow_the_move() {
        let (from, to) = (Path::new("/old"), Path::new("/new"));
        let mut cfg = serde_json::json!({
            "model_path": "/old/llm/custom.gguf",
            "models_dir": "/elsewhere",
            "model": "plamo"
        });
        assert!(rebase_paths(&mut cfg, from, to));
        assert_eq!(
            Path::new(cfg["model_path"].as_str().unwrap()),
            Path::new("/new/llm/custom.gguf")
        );
        assert_eq!(cfg["models_dir"], "/elsewhere");
        assert!(!rebase_paths(&mut cfg, from, to));
    }

    #[cfg(unix)]
    #[test]
    fn destination_links_into_the_source_stop_the_move() {
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("old"), t.path().join("new"));
        put(&from, "llm/m.gguf", b"model");
        std::fs::create_dir_all(&to).unwrap();
        std::os::unix::fs::symlink(from.join("llm"), to.join("llm")).unwrap();
        assert_eq!(plan(&from, &to), Err(Problem::Nested));
        // Even with a stale record, the original stays.
        assert_eq!(
            remove_originals(&from, &to, &[PathBuf::from("llm/m.gguf")]),
            1
        );
        assert!(from.join("llm/m.gguf").exists());
    }

    #[test]
    fn records_never_reach_outside_the_old_folder() {
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("old"), t.path().join("new"));
        put(&t.path().join("other"), "keep.txt", b"unrelated");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        let outside = t.path().join("other/keep.txt");
        let records = [outside.clone(), PathBuf::from("../other/keep.txt")];
        remove_originals(&from, &to, &records);
        assert!(outside.exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_folder_stops_the_move() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let (from, to) = (t.path().join("old"), t.path().join("new"));
        put(&from, "llm/m.gguf", b"model");
        std::fs::set_permissions(from.join("llm"), std::fs::Permissions::from_mode(0o000)).unwrap();
        let blocked = std::fs::read_dir(from.join("llm")).is_err();
        let result = plan(&from, &to);
        std::fs::set_permissions(from.join("llm"), std::fs::Permissions::from_mode(0o755)).unwrap();
        // Root may read anything; the check only means something otherwise.
        if blocked {
            assert_eq!(result, Err(Problem::Unreadable(PathBuf::from("llm"))));
        }
    }

    #[test]
    fn a_missing_old_folder_has_nothing_to_move() {
        let t = tempfile::tempdir().unwrap();
        let p = plan(&t.path().join("none"), &t.path().join("new")).unwrap();
        assert!(p.is_empty());
    }
}
