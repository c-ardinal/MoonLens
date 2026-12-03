//! The models in memory now: what each holds, where it runs and
//! whether it is in use, for settings › developer, and freeing them by
//! hand.
//!
//! Each model's holder (llama.cpp, whisper.cpp, the text recognisers,
//! the phrase aligner) keeps a [`Footprint`] beside the model: created
//! with the load, dropped with the model. The list is those footprints;
//! whether a model is in use and how to free it come from its
//! [`Holder`]. Freeing by hand and freeing unused models
//! ([`crate::model_idle`]) go through the same holders.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use serde::Serialize;

/// Which holder keeps a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// llama.cpp: the translation model and the general model.
    Llm,
    /// whisper.cpp: speech recognition.
    Speech,
    /// PP-OCR: text recognition.
    PpOcr,
    /// ocrs: text recognition.
    Ocrs,
    /// LaBSE: phrase alignment.
    Align,
}

/// What computes a model.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Device {
    /// The GPU ("Vulkan0: NVIDIA GeForce RTX 4080", "DirectML");
    /// `None` when the CPU computes all of it.
    pub gpu: Option<String>,
    /// Layers on the GPU and all layers (llama.cpp): fewer on the GPU
    /// means the CPU computes the rest.
    pub layers: Option<(u32, u32)>,
    /// What computes on the CPU, where the holder has a choice
    /// ("ONNX Runtime", "rten").
    pub runtime: Option<&'static str>,
}

impl Device {
    pub fn cpu(runtime: Option<&'static str>) -> Self {
        Self {
            runtime,
            ..Self::default()
        }
    }

    pub fn gpu(name: impl Into<String>) -> Self {
        Self {
            gpu: Some(name.into()),
            ..Self::default()
        }
    }

    /// The first GPU llama.cpp / whisper.cpp offload to, by name.
    pub fn ggml_gpu() -> Self {
        let name = crate::gpu::offload_devices()
            .into_iter()
            .next()
            .unwrap_or_else(|| "GPU".into());
        Self::gpu(name)
    }
}

/// GPU memory of one model.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Vram {
    pub bytes: u64,
    /// Worked out from the weights rather than read from the OS.
    pub estimated: bool,
}

/// What a holder tells about one model when it loads it.
#[derive(Debug, Clone)]
pub struct Model {
    pub kind: Kind,
    /// What the holder knows it by: the model file, or the models
    /// directory for engines of several files.
    pub key: PathBuf,
    /// Shown in the list.
    pub name: String,
    pub device: Device,
    pub vram: Option<Vram>,
}

impl Model {
    /// A model known by its file, shown by its file name.
    pub fn file(kind: Kind, path: &Path, device: Device) -> Self {
        Self {
            kind,
            key: path.to_path_buf(),
            name: path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            device,
            vram: None,
        }
    }

    pub fn with_vram(mut self, vram: Option<Vram>) -> Self {
        self.vram = vram;
        self
    }
}

struct Entry {
    id: u64,
    model: Model,
    ram: u64,
    /// Freeing was asked for; the model goes once its job ends.
    releasing: bool,
}

static ENTRIES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// One loaded model in the list, kept beside the model and dropped
/// with it.
#[derive(Debug)]
pub struct Footprint(u64);

impl Footprint {
    /// `model`, holding what its load added to this process (see
    /// [`crate::perf::Measure`]).
    pub fn since(measure: crate::perf::Measure, model: Model) -> Self {
        Self::of(measure.finish(), model)
    }

    pub fn of(ram: u64, model: Model) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        ENTRIES.lock().push(Entry {
            id,
            model,
            ram,
            releasing: false,
        });
        Self(id)
    }
}

impl Drop for Footprint {
    fn drop(&mut self) {
        ENTRIES.lock().retain(|e| e.id != self.0);
    }
}

/// Memory the loaded models added to this process, in bytes.
pub fn ram_bytes() -> u64 {
    ENTRIES.lock().iter().map(|e| e.ram).sum()
}

/// How a holder sees one of its models now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    /// A job (generation, reading, transcription) runs on it, or it is
    /// loading.
    pub busy: bool,
    /// Since the end of its last job.
    pub idle: Duration,
}

/// Keeps models of one [`Kind`] and frees them.
pub trait Holder: Send + Sync {
    fn kind(&self) -> Kind;
    /// The model kept under `key`; `None` once it is no longer kept
    /// (being freed).
    fn usage(&self, key: &Path) -> Option<Usage>;
    /// Free the model kept under `key`. Waits for a running job: call
    /// off the async runtime.
    fn release(&self, key: &Path);
    /// Free what went unused for `limit` and runs nothing. Returns the
    /// keys freed.
    fn unload_idle(&self, limit: Duration) -> Vec<PathBuf>;
    /// Whether [`Holder::unload_idle`] frees anything: some models go
    /// another way (the speech model when subtitles stop).
    fn frees_unused(&self) -> bool {
        true
    }
}

/// The holders of this build.
// Each holder exists only with its feature: pushed one by one.
#[allow(clippy::vec_init_then_push, unused_mut)]
pub fn holders() -> Vec<&'static dyn Holder> {
    let mut h: Vec<&'static dyn Holder> = Vec::new();
    #[cfg(feature = "local-llm")]
    h.push(&crate::providers::translate_llama::HOLDER);
    #[cfg(feature = "local-asr")]
    h.push(&crate::providers::asr_local::HOLDER);
    #[cfg(feature = "ocrs-engine")]
    h.push(&crate::providers::ocr_ppocr::HOLDER);
    #[cfg(feature = "ocrs-engine")]
    h.push(&crate::providers::ocr_ocrs::HOLDER);
    h.push(&crate::align::HOLDER);
    h
}

/// What is open and waiting for work right now: what it needs counts
/// as in use even between jobs.
#[derive(Debug, Clone, Default)]
pub struct Waiting {
    /// Translation windows: the translation model and the text
    /// recognisers.
    pub windows: bool,
    /// Subtitles: the translation model and the speech model.
    pub subtitles: bool,
    /// The translation model's file.
    pub translation_model: Option<PathBuf>,
}

impl Waiting {
    fn needs(&self, kind: Kind, key: &Path) -> bool {
        match kind {
            Kind::Llm => {
                (self.windows || self.subtitles) && self.translation_model.as_deref() == Some(key)
            }
            Kind::PpOcr | Kind::Ocrs => self.windows,
            Kind::Speech => self.subtitles,
            Kind::Align => false,
        }
    }
}

/// What a model is for, as the list shows it.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Translation,
    /// The general model (explain / summarize).
    General,
    Speech,
    Ocr,
    Align,
}

/// Where a model stands.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum State {
    Busy,
    /// Kept for an open window or running subtitles.
    Waiting,
    /// Unused for `idle_secs`; freed by itself after `release_in_secs`
    /// (`None` when unused models stay loaded).
    Idle {
        idle_secs: u64,
        release_in_secs: Option<u64>,
    },
    /// Freeing was asked for; goes once its job ends.
    Releasing,
}

/// One row of the list.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Loaded {
    pub id: u64,
    pub role: Role,
    pub name: String,
    pub device: Device,
    pub ram_bytes: u64,
    pub vram: Option<Vram>,
    pub state: State,
}

/// The loaded models, in load order.
pub fn list(holders: &[&dyn Holder], waiting: &Waiting, limit: Option<Duration>) -> Vec<Loaded> {
    let entries: Vec<_> = ENTRIES
        .lock()
        .iter()
        .map(|e| (e.id, e.model.clone(), e.ram, e.releasing))
        .collect();
    entries
        .into_iter()
        .map(|(id, model, ram, releasing)| {
            let holder = holders.iter().find(|h| h.kind() == model.kind);
            let usage = holder.and_then(|h| h.usage(&model.key));
            let limit = limit.filter(|_| holder.is_some_and(|h| h.frees_unused()));
            let state = match usage {
                _ if releasing => State::Releasing,
                None => State::Releasing,
                Some(u) if u.busy => State::Busy,
                Some(_) if waiting.needs(model.kind, &model.key) => State::Waiting,
                Some(u) => State::Idle {
                    idle_secs: u.idle.as_secs(),
                    release_in_secs: limit.map(|l| l.saturating_sub(u.idle).as_secs()),
                },
            };
            Loaded {
                id,
                role: role(&model, waiting),
                name: model.name,
                device: model.device,
                ram_bytes: ram,
                vram: model.vram,
                state,
            }
        })
        .collect()
}

fn role(model: &Model, waiting: &Waiting) -> Role {
    match model.kind {
        Kind::Llm if waiting.translation_model.as_deref() == Some(&*model.key) => Role::Translation,
        Kind::Llm => Role::General,
        Kind::Speech => Role::Speech,
        Kind::PpOcr | Kind::Ocrs => Role::Ocr,
        Kind::Align => Role::Align,
    }
}

/// Free the models `ids` (all of them for `None`) by hand. Returns at
/// once: each is freed on a thread of its own, after its running job.
pub fn release(holders: &[&'static dyn Holder], ids: Option<&[u64]>) {
    let picked: Vec<(Kind, PathBuf, String)> = {
        let mut entries = ENTRIES.lock();
        entries
            .iter_mut()
            .filter(|e| !e.releasing && ids.is_none_or(|ids| ids.contains(&e.id)))
            .map(|e| {
                e.releasing = true;
                (e.model.kind, e.model.key.clone(), e.model.name.clone())
            })
            .collect()
    };
    for (kind, key, name) in picked {
        let Some(holder) = holders.iter().copied().find(|h| h.kind() == kind) else {
            continue;
        };
        let shown = name.clone();
        let spawned = std::thread::Builder::new()
            .name("model-release".into())
            .spawn(move || {
                holder.release(&key);
                tracing::info!("freed model {name} (by hand)");
            });
        if let Err(e) = spawned {
            tracing::warn!("freeing {shown}: {e}");
        }
    }
}

/// Retry `try_free` until it frees the model (true): for holders whose
/// jobs hold a copy of the model rather than a lock. Runs on the
/// release thread ([`release`]).
pub fn when_unused(mut try_free: impl FnMut() -> bool) {
    while !try_free() {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// GPU memory a load took, read from the OS: [`crate::perf::gpu_memory_bytes`]
/// before and after. `None` where the OS does not tell.
pub fn measured_vram(before: Option<u64>) -> Option<Vram> {
    let after = crate::perf::gpu_memory_bytes()?;
    Some(Vram {
        bytes: after.saturating_sub(before?),
        estimated: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One fake model per key: busy or idle for so long; `release`
    /// forgets it.
    struct Fake {
        kind: Kind,
        kept: Mutex<Vec<(PathBuf, Usage)>>,
    }

    impl Holder for Fake {
        fn kind(&self) -> Kind {
            self.kind
        }
        fn usage(&self, key: &Path) -> Option<Usage> {
            self.kept.lock().iter().find(|k| k.0 == key).map(|k| k.1)
        }
        fn release(&self, key: &Path) {
            self.kept.lock().retain(|k| k.0 != key);
        }
        fn unload_idle(&self, _: Duration) -> Vec<PathBuf> {
            Vec::new()
        }
    }

    fn leak(kind: Kind, kept: Vec<(PathBuf, Usage)>) -> &'static Fake {
        Box::leak(Box::new(Fake {
            kind,
            kept: Mutex::new(kept),
        }))
    }

    fn idle(secs: u64) -> Usage {
        Usage {
            busy: false,
            idle: Duration::from_secs(secs),
        }
    }

    // The entries are process-wide: each test looks only at its own
    // ids, since tests run in parallel.
    fn mine(all: Vec<Loaded>, ids: &[u64]) -> Vec<Loaded> {
        all.into_iter().filter(|l| ids.contains(&l.id)).collect()
    }

    #[test]
    fn footprints_list_while_alive_and_add_up() {
        let a = Footprint::of(
            300,
            Model::file(Kind::Align, Path::new("/t/a"), Device::cpu(None)),
        );
        let b = Footprint::of(
            200,
            Model::file(Kind::Align, Path::new("/t/b"), Device::cpu(None)),
        );
        let ids = [a.0, b.0];
        let all = list(&[], &Waiting::default(), None);
        assert_eq!(mine(all, &ids).len(), 2);
        assert!(ram_bytes() >= 500);
        drop(a);
        let all = list(&[], &Waiting::default(), None);
        let left = mine(all, &ids);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].name, "b");
        assert_eq!(left[0].ram_bytes, 200);
    }

    #[test]
    fn state_follows_the_holder_and_what_waits() {
        let tr = PathBuf::from("/s/translate.gguf");
        let gen = PathBuf::from("/s/general.gguf");
        let busy = Usage {
            busy: true,
            idle: Duration::ZERO,
        };
        let llm = leak(Kind::Llm, vec![(tr.clone(), idle(30)), (gen.clone(), busy)]);
        let ocr = leak(Kind::Ocrs, vec![(PathBuf::from("/s/ocr"), idle(90))]);
        let holders: Vec<&dyn Holder> = vec![llm, ocr];
        let f1 = Footprint::of(1, Model::file(Kind::Llm, &tr, Device::ggml_gpu()));
        let f2 = Footprint::of(1, Model::file(Kind::Llm, &gen, Device::cpu(None)));
        let f3 = Footprint::of(
            1,
            Model::file(Kind::Ocrs, Path::new("/s/ocr"), Device::cpu(Some("rten"))),
        );
        let ids = [f1.0, f2.0, f3.0];

        let nothing_open = Waiting {
            translation_model: Some(tr.clone()),
            ..Waiting::default()
        };
        let rows = mine(
            list(&holders, &nothing_open, Some(Duration::from_secs(600))),
            &ids,
        );
        assert_eq!(rows[0].role, Role::Translation);
        assert_eq!(
            rows[0].state,
            State::Idle {
                idle_secs: 30,
                release_in_secs: Some(570)
            }
        );
        assert_eq!(rows[1].role, Role::General);
        assert_eq!(rows[1].state, State::Busy);
        assert_eq!(rows[2].role, Role::Ocr);
        assert_eq!(
            rows[2].state,
            State::Idle {
                idle_secs: 90,
                release_in_secs: Some(510)
            }
        );

        let window_open = Waiting {
            windows: true,
            ..nothing_open.clone()
        };
        let rows = mine(list(&holders, &window_open, None), &ids);
        assert_eq!(rows[0].state, State::Waiting);
        assert_eq!(rows[1].state, State::Busy, "busy wins over waiting");
        assert_eq!(rows[2].state, State::Waiting);

        let subtitles = Waiting {
            subtitles: true,
            ..nothing_open
        };
        let rows = mine(list(&holders, &subtitles, None), &ids);
        assert_eq!(rows[0].state, State::Waiting);
        assert!(
            matches!(rows[2].state, State::Idle { .. }),
            "subtitles read no screen"
        );
    }

    #[test]
    fn release_marks_then_the_holder_frees() {
        let key = PathBuf::from("/r/model.bin");
        let holder = leak(Kind::Speech, vec![(key.clone(), idle(5))]);
        let holders: Vec<&'static dyn Holder> = vec![holder];
        let f = Footprint::of(1, Model::file(Kind::Speech, &key, Device::cpu(None)));
        release(&holders, Some(&[f.0]));
        let rows = mine(list(&holders, &Waiting::default(), None), &[f.0]);
        assert_eq!(rows[0].state, State::Releasing);
        // The holder forgets the model on the release thread.
        for _ in 0..200 {
            if holder.usage(&key).is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the holder was not asked to free the model");
    }

    #[test]
    fn a_model_its_holder_no_longer_keeps_is_being_freed() {
        let holder = leak(Kind::Align, Vec::new());
        let holders: Vec<&dyn Holder> = vec![holder];
        let f = Footprint::of(
            1,
            Model::file(Kind::Align, Path::new("/x/gone"), Device::cpu(None)),
        );
        let rows = mine(list(&holders, &Waiting::default(), None), &[f.0]);
        assert_eq!(rows[0].state, State::Releasing);
    }
}
