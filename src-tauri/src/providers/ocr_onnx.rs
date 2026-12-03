//! ONNX Runtime for the PP-OCR models: the faster way to run them.
//!
//! The networks [`super::ocr_ppocr`] runs on rten, on ONNX Runtime
//! instead: on the CPU everywhere, and through DirectML on the GPU on
//! Windows. Which of them reads a line fastest differs from PC to PC,
//! so [`super::ocr_ppocr::engine`] measures the ones that load and
//! keeps the fastest (see `PpOcr::load`).
//!
//! ONNX Runtime is not linked in: its library is fetched on request
//! with the OCR models ([`install`]) and checked against a pinned
//! SHA-256. Without it, or where the library does not load, OCR runs
//! on rten.

use std::path::{Path, PathBuf};

/// ONNX Runtime release the app loads. The `api-NN` feature of the
/// `ort` crate must name the same minor version.
pub const RUNTIME_VERSION: &str = "1.24.4";

/// A file fetched as it is and stored under `file`.
#[derive(Debug)]
pub struct Remote {
    pub url: &'static str,
    pub sha256: &'static str,
    pub file: &'static str,
}

impl Remote {
    /// Whether the file is in `models_dir`.
    pub fn present(&self, models_dir: &Path) -> bool {
        present(&models_dir.join(self.file))
    }

    /// Download the file into `models_dir` unless it is there.
    pub async fn install(
        &'static self,
        models_dir: &Path,
        progress: Option<&super::ocr_ocrs::ProgressCb>,
    ) -> anyhow::Result<()> {
        if self.present(models_dir) {
            return Ok(());
        }
        let bytes = fetch(&reqwest::Client::new(), self.url, self.file, progress).await?;
        let dir = models_dir.to_path_buf();
        tokio::task::spawn_blocking(move || verify_and_store(&bytes, self, &dir)).await??;
        Ok(())
    }
}

/// The ONNX Runtime build for one platform: a zip archive (the
/// official Python wheel, the one distribution that carries a single
/// platform's libraries and, on Windows, DirectML with them) and the
/// members taken from it.
pub struct RuntimePackage {
    pub url: &'static str,
    pub sha256: &'static str,
    /// `(path in the archive, file name on disk)`.
    pub members: &'static [(&'static str, &'static str)],
    /// The member ONNX Runtime is loaded from.
    pub library: &'static str,
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub const RUNTIME: Option<RuntimePackage> = Some(RuntimePackage {
    url: "https://files.pythonhosted.org/packages/88/ea/33814eb0ec96775eda4c1d30b0d86e91d7d2cd0d84c66d3915aef0e06fa3/onnxruntime_directml-1.24.4-cp312-cp312-win_amd64.whl",
    sha256: "f2ecb68b7b7b259d2ef3112ae760149f9b5a1e7c0fbb73d539da6250a648a614",
    members: &[
        ("onnxruntime/capi/onnxruntime.dll", "onnxruntime.dll"),
        ("onnxruntime/capi/DirectML.dll", DIRECTML_LIBRARY),
    ],
    library: "onnxruntime.dll",
});

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub const RUNTIME: Option<RuntimePackage> = Some(RuntimePackage {
    url: "https://files.pythonhosted.org/packages/6d/ab/5b68110e0460d73fad814d5bd11c7b1ddcce5c37b10177eb264d6a36e331/onnxruntime-1.24.4-cp312-cp312-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl",
    sha256: "0d640eb9f3782689b55cfa715094474cd5662f2f137be6a6f847a594b6e9705c",
    members: &[(
        "onnxruntime/capi/libonnxruntime.so.1.24.4",
        "libonnxruntime.so",
    )],
    library: "libonnxruntime.so",
});

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
pub const RUNTIME: Option<RuntimePackage> = Some(RuntimePackage {
    url: "https://files.pythonhosted.org/packages/aa/60/c4d1c8043eb42f8a9aa9e931c8c293d289c48ff463267130eca97d13357f/onnxruntime-1.24.4-cp312-cp312-manylinux_2_27_aarch64.manylinux_2_28_aarch64.whl",
    sha256: "1a5c5a544b22f90859c88617ecb30e161ee3349fcc73878854f43d77f00558b5",
    members: &[(
        "onnxruntime/capi/libonnxruntime.so.1.24.4",
        "libonnxruntime.so",
    )],
    library: "libonnxruntime.so",
});

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const RUNTIME: Option<RuntimePackage> = Some(RuntimePackage {
    url: "https://files.pythonhosted.org/packages/d7/38/31db1b232b4ba960065a90c1506ad7a56995cd8482033184e97fadca17cc/onnxruntime-1.24.4-cp312-cp312-macosx_14_0_arm64.whl",
    sha256: "cad1c2b3f455c55678ab2a8caa51fb420c25e6e3cf10f4c23653cdabedc8de78",
    members: &[(
        "onnxruntime/capi/libonnxruntime.1.24.4.dylib",
        "libonnxruntime.dylib",
    )],
    library: "libonnxruntime.dylib",
});

/// No build of this release for the platform: OCR stays on rten.
#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
)))]
pub const RUNTIME: Option<RuntimePackage> = None;

/// DirectML ships beside ONNX Runtime: the copy in System32 is older
/// than the one this release needs.
pub const DIRECTML_LIBRARY: &str = "DirectML.dll";

/// Whether this build can use ONNX Runtime on this platform at all.
pub fn supported() -> bool {
    cfg!(feature = "ocr-onnx") && RUNTIME.is_some()
}

/// Where the runtime libraries live; one directory per release, so an
/// update never loads a library of another version.
pub fn runtime_dir(models_dir: &Path) -> PathBuf {
    models_dir.join(format!("onnxruntime-{RUNTIME_VERSION}"))
}

/// The library to load: `MOONLENS_ONNXRUNTIME` (a development
/// override) or the installed one.
pub fn library_path(models_dir: &Path) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MOONLENS_ONNXRUNTIME") {
        return Some(PathBuf::from(p));
    }
    Some(runtime_dir(models_dir).join(RUNTIME.as_ref()?.library))
}

fn present(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

/// Whether the runtime library is on disk.
pub fn installed(models_dir: &Path) -> bool {
    let Some(runtime) = RUNTIME.as_ref() else {
        return false;
    };
    let dir = runtime_dir(models_dir);
    runtime.members.iter().all(|(_, f)| present(&dir.join(f)))
}

fn check(bytes: &[u8], sha256: &str, what: &str) -> anyhow::Result<()> {
    use sha2::{Digest, Sha256};
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if digest != sha256 {
        anyhow::bail!("{what} failed integrity check");
    }
    Ok(())
}

/// Write through a temporary name so a crash never leaves a truncated
/// file that looks installed.
fn store(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)?;
    Ok(())
}

/// Check `bytes` against the pinned hash and store them as the model.
pub fn verify_and_store(bytes: &[u8], model: &Remote, models_dir: &Path) -> anyhow::Result<()> {
    check(bytes, model.sha256, model.file)?;
    std::fs::create_dir_all(models_dir)?;
    store(&models_dir.join(model.file), bytes)
}

/// Check the archive against the pinned hash, then take the runtime
/// libraries out of it. Nothing else in the archive is written.
pub fn verify_and_unpack(
    zip: &[u8],
    package: &RuntimePackage,
    models_dir: &Path,
) -> anyhow::Result<()> {
    use std::io::Read;
    check(zip, package.sha256, "ONNX Runtime")?;
    let dir = runtime_dir(models_dir);
    std::fs::create_dir_all(&dir)?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip))?;
    for (member, file) in package.members {
        let mut entry = archive
            .by_name(member)
            .map_err(|e| anyhow::anyhow!("ONNX Runtime archive lacks {member}: {e}"))?;
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;
        store(&dir.join(file), &bytes)?;
    }
    Ok(())
}

/// Download the runtime into `models_dir`. No-op when it is installed
/// or the platform has no runtime build. Installers (OCR, phrase links)
/// share the runtime's files, so one runs at a time and the next finds
/// them already present.
pub async fn install(
    models_dir: &Path,
    progress: Option<&super::ocr_ocrs::ProgressCb>,
) -> anyhow::Result<()> {
    static INSTALLING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let Some(runtime) = RUNTIME.as_ref() else {
        return Ok(());
    };
    let _one = INSTALLING.lock().await;
    let dir = runtime_dir(models_dir);
    if !runtime.members.iter().all(|(_, f)| present(&dir.join(f))) {
        let client = reqwest::Client::new();
        let bytes = fetch(&client, runtime.url, "onnxruntime", progress).await?;
        let dir = models_dir.to_path_buf();
        tokio::task::spawn_blocking(move || verify_and_unpack(&bytes, runtime, &dir)).await??;
    }
    Ok(())
}

async fn fetch(
    client: &reqwest::Client,
    url: &str,
    label: &str,
    progress: Option<&super::ocr_ocrs::ProgressCb>,
) -> anyhow::Result<Vec<u8>> {
    use futures::StreamExt;
    let resp = client.get(url).send().await?.error_for_status()?;
    let total = resp.content_length();
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::with_capacity(total.unwrap_or(16 << 20) as usize);
    while let Some(chunk) = stream.next().await {
        buf.extend_from_slice(&chunk?);
        if let Some(cb) = progress {
            cb(label, buf.len() as u64, total);
        }
    }
    Ok(buf)
}

#[cfg(feature = "ocr-onnx")]
pub mod runtime {
    //! Sessions on the loaded library.

    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, OnceLock};
    use std::time::Instant;

    use anyhow::{anyhow, Result};
    use ort::environment::Environment;
    use ort::session::Session;
    use ort::value::{Tensor, ValueType};
    use parking_lot::Mutex;

    use super::library_path;

    /// What the networks run on.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Device {
        Cpu,
        /// The GPU through DirectML (Windows).
        DirectMl,
    }

    /// The library loads once per process, and so does its failure:
    /// a library that is there but did not load is not tried again.
    static ENVIRONMENT: OnceLock<Result<Environment, String>> = OnceLock::new();

    fn environment(models_dir: &Path) -> Result<&'static Environment> {
        let path =
            library_path(models_dir).ok_or_else(|| anyhow!("no ONNX Runtime for this platform"))?;
        // Checked before the one-time load, so that "not installed yet"
        // is not what the process remembers: the library can arrive
        // while the app runs.
        if !path.is_file() {
            return Err(anyhow!("{} is not installed", path.display()));
        }
        ENVIRONMENT
            .get_or_init(|| {
                // ONNX Runtime imports the PC's MSVCP140.dll: an old one
                // would crash the process at the first lock.
                #[cfg(windows)]
                crate::vc_runtime::check()?;
                preload_directml(&path);
                ort::init_from(&path)
                    .map_err(|e| format!("load {}: {e}", path.display()))?
                    .with_name("moonlens")
                    .build()
                    .map_err(|e| format!("start ONNX Runtime: {e}"))
            })
            .as_ref()
            .map_err(|e| anyhow!("{e}"))
    }

    /// ONNX Runtime asks Windows for `DirectML.dll` by name, and Windows
    /// would answer with the older System32 copy. Loading ours first
    /// makes it the one that name resolves to.
    #[cfg(windows)]
    fn preload_directml(library: &Path) {
        static KEEP: OnceLock<Option<libloading::Library>> = OnceLock::new();
        KEEP.get_or_init(|| {
            let path = library.with_file_name(super::DIRECTML_LIBRARY);
            // SAFETY: a Microsoft system library whose bytes passed the
            // pinned hash at install; loading it runs no code of ours.
            match unsafe { libloading::Library::new(&path) } {
                Ok(l) => Some(l),
                Err(e) => {
                    tracing::debug!("DirectML not preloaded from {}: {e}", path.display());
                    None
                }
            }
        });
    }

    #[cfg(not(windows))]
    fn preload_directml(_library: &Path) {}

    fn cores() -> usize {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, 8)
    }

    fn open(models_dir: &Path, file: &str, device: Device, threads: usize) -> Result<Session> {
        let env = environment(models_dir)?;
        let mut builder = Session::builder(env).map_err(|e| anyhow!("{e}"))?;
        builder = match device {
            Device::Cpu => builder
                .with_intra_threads(threads)
                .map_err(|e| anyhow!("{e}"))?,
            Device::DirectMl => directml(builder)?,
        };
        builder
            .commit_from_file(models_dir.join(file))
            .map_err(|e| anyhow!("load {file}: {e}"))
    }

    /// A CPU session on any network in `models_dir` (`file` relative
    /// to it), for users of the runtime other than OCR.
    pub fn cpu_session(models_dir: &Path, file: &str, threads: usize) -> Result<Session> {
        open(models_dir, file, Device::Cpu, threads.clamp(1, cores()))
    }

    /// The detection network on one device.
    pub struct Detector(Mutex<Session>);

    impl Detector {
        pub fn load(models_dir: &Path, file: &str, device: Device) -> Result<Self> {
            Ok(Self(Mutex::new(open(models_dir, file, device, cores())?)))
        }

        /// Run the detector on one `[1, 3, h, w]` picture.
        pub fn run(&self, input: Vec<f32>, h: usize, w: usize) -> Result<(Vec<f32>, Vec<usize>)> {
            run(self.0.lock(), input, [1, 3, h, w])
        }
    }

    /// A recognition network on one device: one session per concurrent
    /// caller (see [`Recognizer::run`]), and on the GPU sessions of
    /// fixed shape beside them (see [`FixedShapes`]).
    pub struct Recognizer {
        sessions: Vec<Mutex<Session>>,
        fixed: Option<Arc<FixedShapes>>,
    }

    impl Recognizer {
        /// `callers`: how many threads will call [`Recognizer::run`]
        /// at the same time; the cores are split between them.
        pub fn load(models_dir: &Path, file: &str, device: Device, callers: usize) -> Result<Self> {
            let callers = callers.clamp(1, cores());
            let sessions: Vec<Mutex<Session>> = (0..callers)
                .map(|_| open(models_dir, file, device, (cores() / callers).max(1)).map(Mutex::new))
                .collect::<Result<_>>()?;
            let fixed = if device == Device::DirectMl {
                FixedShapes::new(models_dir, file, device, &sessions[0].lock())
            } else {
                None
            };
            Ok(Self { sessions, fixed })
        }

        /// Run every width on a session of fixed shape, made at its
        /// first call (on the GPU only widths seen often get one, made
        /// in the background).
        #[cfg(test)]
        pub fn with_fixed_shapes(mut self, models_dir: &Path, file: &str, device: Device) -> Self {
            self.fixed =
                FixedShapes::new(models_dir, file, device, &self.sessions[0].lock()).map(|f| {
                    let mut f = Arc::into_inner(f).expect("just made");
                    f.eager = true;
                    Arc::new(f)
                });
            self
        }

        /// Run recognition on `n` lines of `[3, h, w]`.
        pub fn run(
            &self,
            input: Vec<f32>,
            n: usize,
            h: usize,
            w: usize,
        ) -> Result<(Vec<f32>, Vec<usize>)> {
            if let Some(fixed) = &self.fixed {
                if let Some(session) = fixed.session(w) {
                    FIXED_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    return run_fixed(&session, input, n, h, w);
                }
                fixed.note(h, w);
                if fixed.eager {
                    if let Some(session) = fixed.session(w) {
                        return run_fixed(&session, input, n, h, w);
                    }
                }
            }
            // A free session when there is one, else wait for the first.
            let session = self
                .sessions
                .iter()
                .find_map(|s| s.try_lock())
                .unwrap_or_else(|| self.sessions[0].lock());
            run(session, input, [n, 3, h, w])
        }
    }

    /// Recognition sessions of one fixed input shape each, by width.
    ///
    /// DirectML optimises a network as a whole only when its input
    /// shape is known when the session is created; with the width open
    /// it pays a fixed cost on every call (about 60 ms on an RTX 4080,
    /// whatever the lines). Widths that keep coming back get a session
    /// of their own, made in the background so that no reading waits
    /// for it. The network and its weights are the same, so is the
    /// text.
    struct FixedShapes {
        models_dir: PathBuf,
        file: String,
        device: Device,
        /// The symbols of the open input dimensions: lines and width.
        lines_symbol: String,
        width_symbol: String,
        state: Mutex<FixedState>,
        /// One session made at a time.
        making: Mutex<()>,
        /// Made at the first call, before it returns (tests).
        eager: bool,
    }

    #[derive(Default)]
    struct FixedState {
        ready: Vec<FixedSession>,
        seen: HashMap<usize, u32>,
        /// Being made, or failed to make (not tried again).
        pending: HashSet<usize>,
    }

    struct FixedSession {
        width: usize,
        session: Arc<Mutex<Session>>,
        used: Instant,
    }

    impl FixedShapes {
        /// Lines per call. Fewer lines are padded with blank ones, more
        /// take several calls.
        const LINES: usize = 4;
        /// Sessions kept, the least recently used dropped first: each
        /// holds the network on the GPU once more.
        const KEEP: usize = 16;
        /// Calls of a width before it gets its own session.
        const CALLS_BEFORE: u32 = 3;

        fn new(models_dir: &Path, file: &str, device: Device, open: &Session) -> Option<Arc<Self>> {
            let input = open.inputs().first()?;
            let ValueType::Tensor {
                dimension_symbols, ..
            } = input.dtype()
            else {
                return None;
            };
            let [lines, _, _, width] = &dimension_symbols[..] else {
                return None;
            };
            if lines.is_empty() || width.is_empty() {
                return None;
            }
            Some(Arc::new(Self {
                models_dir: models_dir.to_path_buf(),
                file: file.to_string(),
                device,
                lines_symbol: lines.clone(),
                width_symbol: width.clone(),
                state: Mutex::new(FixedState::default()),
                making: Mutex::new(()),
                eager: false,
            }))
        }

        fn session(&self, width: usize) -> Option<Arc<Mutex<Session>>> {
            let mut state = self.state.lock();
            let ready = state.ready.iter_mut().find(|r| r.width == width)?;
            ready.used = Instant::now();
            Some(ready.session.clone())
        }

        /// Count a call of `width` on the open session.
        fn note(self: &Arc<Self>, height: usize, width: usize) {
            let mut state = self.state.lock();
            if state.pending.contains(&width) {
                return;
            }
            let calls = state.seen.entry(width).or_default();
            *calls += 1;
            if *calls < Self::CALLS_BEFORE && !self.eager {
                return;
            }
            state.pending.insert(width);
            drop(state);
            if self.eager {
                return self.build(height, width);
            }
            let this = self.clone();
            let spawned = std::thread::Builder::new()
                .name("ocr-fixed-shape".into())
                .spawn(move || this.build(height, width));
            if let Err(e) = spawned {
                tracing::warn!("ocr: no thread for a fixed-shape session: {e}");
            }
        }

        fn build(&self, height: usize, width: usize) {
            let _one = self.making.lock();
            let started = Instant::now();
            let made = self.open(width).and_then(|session| {
                // The first run pays the one-time costs.
                let blank = vec![0.0; Self::LINES * 3 * height * width];
                let session = Mutex::new(session);
                run(session.lock(), blank, [Self::LINES, 3, height, width])?;
                Ok(session)
            });
            let mut state = self.state.lock();
            match made {
                Ok(session) => {
                    state.pending.remove(&width);
                    if state.ready.len() >= Self::KEEP {
                        if let Some(oldest) =
                            (0..state.ready.len()).min_by_key(|&i| state.ready[i].used)
                        {
                            let gone = state.ready.swap_remove(oldest);
                            state.seen.remove(&gone.width);
                        }
                    }
                    state.ready.push(FixedSession {
                        width,
                        session: Arc::new(session),
                        used: Instant::now(),
                    });
                    tracing::info!(
                        "ocr: fixed-shape recognition for width {width} ready in {} ms ({} kept)",
                        started.elapsed().as_millis(),
                        state.ready.len()
                    );
                }
                // Stays pending: the open session keeps the width.
                Err(e) => {
                    debug_assert!(!self.eager, "fixed-shape session for width {width}: {e:#}");
                    tracing::warn!("ocr: fixed-shape session for width {width}: {e:#}");
                }
            }
        }

        fn open(&self, width: usize) -> Result<Session> {
            let env = environment(&self.models_dir)?;
            let builder = Session::builder(env)
                .map_err(|e| anyhow!("{e}"))?
                .with_dimension_override(&self.lines_symbol, Self::LINES as i64)
                .map_err(|e| anyhow!("{e}"))?
                .with_dimension_override(&self.width_symbol, width as i64)
                .map_err(|e| anyhow!("{e}"))?;
            let mut builder = match self.device {
                Device::Cpu => builder
                    .with_intra_threads(cores())
                    .map_err(|e| anyhow!("{e}"))?,
                Device::DirectMl => directml(builder)?,
            };
            builder
                .commit_from_file(self.models_dir.join(&self.file))
                .map_err(|e| anyhow!("load {}: {e}", self.file))
        }
    }

    static FIXED_CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// Recognition calls served by fixed-shape sessions so far (for the
    /// log).
    pub fn fixed_shape_calls() -> u64 {
        FIXED_CALLS.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// `n` lines through a session of [`FixedShapes::LINES`] lines.
    fn run_fixed(
        session: &Mutex<Session>,
        input: Vec<f32>,
        n: usize,
        h: usize,
        w: usize,
    ) -> Result<(Vec<f32>, Vec<usize>)> {
        let line = 3 * h * w;
        let lines = FixedShapes::LINES;
        let mut data = Vec::new();
        let mut out_shape = Vec::new();
        for chunk in input.chunks(lines * line).take(n.div_ceil(lines)) {
            let real = chunk.len() / line;
            let mut batch = chunk.to_vec();
            batch.resize(lines * line, 0.0);
            let (out, shape) = run(session.lock(), batch, [lines, 3, h, w])?;
            let [_, steps, classes] = shape[..] else {
                return Err(anyhow!("unexpected rec output shape {shape:?}"));
            };
            data.extend_from_slice(&out[..real * steps * classes]);
            out_shape = vec![n, steps, classes];
        }
        Ok((data, out_shape))
    }

    fn run(
        mut session: parking_lot::MutexGuard<'_, Session>,
        input: Vec<f32>,
        shape: [usize; 4],
    ) -> Result<(Vec<f32>, Vec<usize>)> {
        let input = Tensor::from_array((shape, input)).map_err(|e| anyhow!("{e}"))?;
        let out = session
            .run(ort::inputs!["x" => input])
            .map_err(|e| anyhow!("{e}"))?;
        let (shape, data) = out[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| anyhow!("{e}"))?;
        Ok((data.to_vec(), shape.iter().map(|&d| d as usize).collect()))
    }

    #[cfg(windows)]
    fn directml(
        builder: ort::session::builder::SessionBuilder,
    ) -> Result<ort::session::builder::SessionBuilder> {
        // DirectML requires both: no memory pattern, one run at a time.
        builder
            .with_memory_pattern(false)
            .map_err(|e| anyhow!("{e}"))?
            .with_parallel_execution(false)
            .map_err(|e| anyhow!("{e}"))?
            .with_execution_providers([ort::ep::DirectML::default().build().error_on_failure()])
            .map_err(|e| anyhow!("DirectML: {e}"))
    }

    #[cfg(not(windows))]
    fn directml(
        _builder: ort::session::builder::SessionBuilder,
    ) -> Result<ort::session::builder::SessionBuilder> {
        Err(anyhow!("DirectML is a Windows feature"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha256(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(bytes).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn only_the_named_libraries_leave_the_archive() {
        let zip = archive(&[
            ("pkg/capi/lib.bin", b"library"),
            ("pkg/capi/other.py", b"not wanted"),
        ]);
        let package = RuntimePackage {
            url: "",
            sha256: Box::leak(sha256(&zip).into_boxed_str()),
            members: &[("pkg/capi/lib.bin", "lib.bin")],
            library: "lib.bin",
        };
        let dir = tempfile::tempdir().unwrap();
        verify_and_unpack(&zip, &package, dir.path()).unwrap();
        let out = runtime_dir(dir.path());
        assert_eq!(std::fs::read(out.join("lib.bin")).unwrap(), b"library");
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
    }

    #[test]
    fn an_archive_with_another_hash_is_rejected_and_nothing_is_written() {
        let zip = archive(&[("pkg/capi/lib.bin", b"library")]);
        let package = RuntimePackage {
            url: "",
            sha256: "00",
            members: &[("pkg/capi/lib.bin", "lib.bin")],
            library: "lib.bin",
        };
        let dir = tempfile::tempdir().unwrap();
        assert!(verify_and_unpack(&zip, &package, dir.path()).is_err());
        assert!(!runtime_dir(dir.path()).exists());
    }

    #[test]
    fn an_archive_without_the_library_is_an_error() {
        let zip = archive(&[("pkg/capi/other.py", b"x")]);
        let package = RuntimePackage {
            url: "",
            sha256: Box::leak(sha256(&zip).into_boxed_str()),
            members: &[("pkg/capi/lib.bin", "lib.bin")],
            library: "lib.bin",
        };
        let dir = tempfile::tempdir().unwrap();
        assert!(verify_and_unpack(&zip, &package, dir.path()).is_err());
    }

    #[test]
    fn a_model_with_another_hash_is_not_stored() {
        let dir = tempfile::tempdir().unwrap();
        let model = Remote {
            url: "",
            sha256: "00",
            file: "m.onnx",
        };
        assert!(verify_and_store(b"model", &model, dir.path()).is_err());
        assert!(!dir.path().join("m.onnx").exists());
    }

    /// Needs the real archive of this platform: download `RUNTIME.url`
    /// and run `MOONLENS_ORT_ARCHIVE=/path cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn real_archive_verifies_and_unpacks() {
        let zip = std::fs::read(std::env::var("MOONLENS_ORT_ARCHIVE").unwrap()).unwrap();
        let package = RUNTIME.as_ref().unwrap();
        let dir = tempfile::tempdir().unwrap();
        verify_and_unpack(&zip, package, dir.path()).unwrap();
        assert!(runtime_dir(dir.path()).join(package.library).is_file());
    }

    #[test]
    fn nothing_counts_as_installed_in_an_empty_directory() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!installed(dir.path()));
    }
}
