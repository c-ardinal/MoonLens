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
use std::sync::OnceLock;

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
    /// Oldest OS release the library runs on (`(major, minor)`), when
    /// it is newer than the app's own minimum.
    pub min_os: Option<(u32, u32)>,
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
    min_os: None,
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
    min_os: None,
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
    min_os: None,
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
    // The wheel is built for macOS 14 (`macosx_14_0`). Older Macs run
    // OCR on rten.
    min_os: Some((14, 0)),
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

/// The runtime build this PC can load: [`RUNTIME`] unless the OS is
/// older than the build needs.
pub fn runtime() -> Option<&'static RuntimePackage> {
    static FITS: OnceLock<bool> = OnceLock::new();
    let runtime = RUNTIME.as_ref()?;
    FITS.get_or_init(|| fits(runtime.min_os, os_version()))
        .then_some(runtime)
}

/// Whether a library that needs `min` runs on OS release `os`. An OS
/// release that cannot be read is taken as new enough: the load then
/// fails on its own and OCR stays on rten.
pub fn fits(min: Option<(u32, u32)>, os: Option<(u32, u32)>) -> bool {
    match (min, os) {
        (Some(min), Some(os)) => os >= min,
        _ => true,
    }
}

/// The OS release (`(major, minor)`), where a runtime build depends on it.
#[cfg(target_os = "macos")]
fn os_version() -> Option<(u32, u32)> {
    let mut buf = [0u8; 32];
    let mut len = buf.len();
    // SAFETY: the name is NUL-terminated and `len` is the buffer size.
    let rc = unsafe {
        libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    let text = std::str::from_utf8(&buf[..len])
        .ok()?
        .trim_end_matches('\0');
    parse_os_version(text)
}

#[cfg(not(target_os = "macos"))]
fn os_version() -> Option<(u32, u32)> {
    None
}

/// `"12.7.6"` → `(12, 7)`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_os_version(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().map_or(Some(0), |m| m.parse().ok())?;
    Some((major, minor))
}

/// Whether this build can use ONNX Runtime on this PC at all.
pub fn supported() -> bool {
    cfg!(feature = "ocr-onnx") && runtime().is_some()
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
    Some(runtime_dir(models_dir).join(runtime()?.library))
}

fn present(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

/// Whether the runtime library is on disk.
pub fn installed(models_dir: &Path) -> bool {
    let Some(runtime) = runtime() else {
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
/// or this PC has no runtime build. Installers (OCR, phrase links)
/// share the runtime's files, so one runs at a time and the next finds
/// them already present.
pub async fn install(
    models_dir: &Path,
    progress: Option<&super::ocr_ocrs::ProgressCb>,
) -> anyhow::Result<()> {
    static INSTALLING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let Some(runtime) = runtime() else {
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

/// The recognition network with its last step done on the device.
///
/// Recognition ends in a score for every character of the dictionary
/// (some 18,000) at every step of the line; the decoder only keeps the
/// best of them. Copying all of them back from the GPU and through
/// memory cost more than reading the line. [`with_best_class`] adds a
/// `TopK` (k = 1) behind that output, so the network itself returns
/// the best class and its score per step.
pub mod best_class {
    use anyhow::{anyhow, bail, Result};

    /// Outputs of the rewritten network, in this order.
    pub const SCORE: &str = "moonlens_best_score";
    pub const CLASS: &str = "moonlens_best_class";
    const K: &str = "moonlens_k";

    /// The best class and its score at every step of `n` lines, line
    /// after line: what recognition hands the CTC decoder.
    #[derive(Debug, Clone, PartialEq)]
    pub struct BestClasses {
        pub steps: usize,
        pub class: Vec<u32>,
        pub score: Vec<f32>,
    }

    impl BestClasses {
        /// From every class's score, `[n, steps, classes]` row-major
        /// (where the network itself did not pick).
        pub fn from_scores(scores: &[f32], steps: usize, classes: usize) -> Self {
            let (class, score) = scores
                .chunks_exact(classes.max(1))
                .map(|row| {
                    row.iter()
                        .copied()
                        .enumerate()
                        .fold((0u32, f32::MIN), |acc, (i, v)| {
                            if v > acc.1 {
                                (i as u32, v)
                            } else {
                                acc
                            }
                        })
                })
                .unzip();
            Self {
                steps,
                class,
                score,
            }
        }

        /// Line `i`'s steps.
        pub fn line(&self, i: usize) -> (&[u32], &[f32]) {
            let r = i * self.steps..(i + 1) * self.steps;
            (&self.class[r.clone()], &self.score[r])
        }
    }

    /// `model` (ONNX bytes) with its first output replaced by the best
    /// class (`int64`) and score (`float`) on the last axis.
    pub fn with_best_class(model: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(model.len() + 256);
        let mut graphs = 0;
        let opset = default_opset(model)?;
        for f in fields(model)? {
            if f.number == 7 && f.wire == 2 {
                graphs += 1;
                put_bytes(&mut out, 7, &graph(f.payload, opset)?);
            } else {
                out.extend_from_slice(f.raw);
            }
        }
        if graphs != 1 {
            bail!("model has {graphs} graphs");
        }
        Ok(out)
    }

    /// The version of the default (`ai.onnx`) operator set the model
    /// imports (ModelProto field 8). `TopK` takes `k` as an input from
    /// version 10 and as an attribute before it; the additional-script
    /// recognition models import an older set than the standard ones.
    fn default_opset(model: &[u8]) -> Result<u64> {
        let mut version = None;
        for f in fields(model)? {
            if f.number != 8 || f.wire != 2 {
                continue;
            }
            let (mut domain, mut v) = (String::new(), 0);
            for g in fields(f.payload)? {
                match (g.number, g.wire) {
                    (1, 2) => domain = String::from_utf8(g.payload.to_vec())?,
                    (2, 0) => v = varint(&mut { g.payload })?,
                    _ => {}
                }
            }
            if domain.is_empty() || domain == "ai.onnx" {
                version = Some(v);
            }
        }
        // No import of the default set: the newest form.
        Ok(version.unwrap_or(u64::MAX))
    }

    fn graph(graph: &[u8], opset: u64) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(graph.len() + 256);
        let mut scores = None;
        for f in fields(graph)? {
            // 12: the graph's outputs.
            if f.number == 12 && f.wire == 2 {
                if scores.is_none() {
                    scores = Some(value_name(f.payload)?);
                }
            } else {
                out.extend_from_slice(f.raw);
            }
        }
        let scores = scores.ok_or_else(|| anyhow!("graph has no output"))?;
        let k_input = opset >= 10;
        if k_input {
            // 5: initializer, k = [1] as int64.
            let mut k = Vec::new();
            put_varint_field(&mut k, 1, 1); // dims
            put_varint_field(&mut k, 2, INT64); // data_type
            put_bytes(&mut k, 8, K.as_bytes()); // name
            put_bytes(&mut k, 9, &1i64.to_le_bytes()); // raw_data
            put_bytes(&mut out, 5, &k);
        }
        // 1: node TopK(scores[, k]) -> (score, class), on the last axis.
        let mut node = Vec::new();
        put_bytes(&mut node, 1, scores.as_bytes());
        if k_input {
            put_bytes(&mut node, 1, K.as_bytes());
        }
        put_bytes(&mut node, 2, SCORE.as_bytes());
        put_bytes(&mut node, 2, CLASS.as_bytes());
        put_bytes(&mut node, 3, b"moonlens_best_class");
        put_bytes(&mut node, 4, b"TopK");
        if !k_input {
            // 5: attribute k = 1 (AttributeProto: name, i, type INT).
            let mut k = Vec::new();
            put_bytes(&mut k, 1, b"k");
            put_varint_field(&mut k, 3, 1);
            put_varint_field(&mut k, 20, 2);
            put_bytes(&mut node, 5, &k);
        }
        put_bytes(&mut out, 1, &node);
        put_bytes(&mut out, 12, &value_info(SCORE, FLOAT));
        put_bytes(&mut out, 12, &value_info(CLASS, INT64));
        Ok(out)
    }

    const FLOAT: u64 = 1;
    const INT64: u64 = 7;

    /// ValueInfoProto { name, type { tensor_type { elem_type } } }.
    fn value_info(name: &str, elem: u64) -> Vec<u8> {
        let mut tensor = Vec::new();
        put_varint_field(&mut tensor, 1, elem);
        let mut ty = Vec::new();
        put_bytes(&mut ty, 1, &tensor);
        let mut v = Vec::new();
        put_bytes(&mut v, 1, name.as_bytes());
        put_bytes(&mut v, 2, &ty);
        v
    }

    fn value_name(info: &[u8]) -> Result<String> {
        for f in fields(info)? {
            if f.number == 1 && f.wire == 2 {
                return Ok(String::from_utf8(f.payload.to_vec())?);
            }
        }
        bail!("output without a name")
    }

    struct Field<'a> {
        number: u64,
        wire: u8,
        /// The whole field, tag included.
        raw: &'a [u8],
        /// The bytes of a length-delimited field, or a varint's bytes.
        payload: &'a [u8],
    }

    fn fields(mut b: &[u8]) -> Result<Vec<Field<'_>>> {
        let mut out = Vec::new();
        while !b.is_empty() {
            let start = b;
            let tag = varint(&mut b)?;
            let wire = (tag & 7) as u8;
            let payload: &[u8] = match wire {
                0 => {
                    let at = b;
                    varint(&mut b)?;
                    &at[..at.len() - b.len()]
                }
                1 => take(&mut b, 8)?,
                2 => {
                    let n = usize::try_from(varint(&mut b)?)?;
                    take(&mut b, n)?
                }
                5 => take(&mut b, 4)?,
                w => bail!("unsupported wire type {w}"),
            };
            let used = start.len() - b.len();
            out.push(Field {
                number: tag >> 3,
                wire,
                raw: &start[..used],
                payload,
            });
        }
        Ok(out)
    }

    fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
        if b.len() < n {
            bail!("truncated model");
        }
        let (head, rest) = b.split_at(n);
        *b = rest;
        Ok(head)
    }

    fn varint(b: &mut &[u8]) -> Result<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *take(b, 1)?.first().unwrap_or(&0);
            v |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(v);
            }
        }
        bail!("bad varint")
    }

    fn put_varint(out: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            out.push((v as u8) | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    fn put_varint_field(out: &mut Vec<u8>, number: u64, v: u64) {
        put_varint(out, number << 3);
        put_varint(out, v);
    }

    fn put_bytes(out: &mut Vec<u8>, number: u64, bytes: &[u8]) {
        put_varint(out, (number << 3) | 2);
        put_varint(out, bytes.len() as u64);
        out.extend_from_slice(bytes);
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn varints_round_trip() {
            for v in [0u64, 1, 127, 128, 300, 1 << 40] {
                let mut b = Vec::new();
                put_varint(&mut b, v);
                assert_eq!(varint(&mut b.as_slice()).unwrap(), v);
            }
        }

        #[test]
        fn the_first_output_feeds_top_k() {
            let mut graph = Vec::new();
            put_bytes(&mut graph, 2, b"g");
            put_bytes(&mut graph, 12, &value_info("logits", FLOAT));
            let mut model = Vec::new();
            put_varint_field(&mut model, 1, 8);
            put_bytes(&mut model, 7, &graph);
            let rewritten = with_best_class(&model).unwrap();
            let g = fields(&rewritten)
                .unwrap()
                .into_iter()
                .find(|f| f.number == 7)
                .unwrap()
                .payload;
            let outputs: Vec<String> = fields(g)
                .unwrap()
                .iter()
                .filter(|f| f.number == 12)
                .map(|f| value_name(f.payload).unwrap())
                .collect();
            assert_eq!(outputs, [SCORE, CLASS]);
            let node = fields(g)
                .unwrap()
                .into_iter()
                .find(|f| f.number == 1)
                .unwrap();
            let inputs: Vec<&[u8]> = fields(node.payload)
                .unwrap()
                .iter()
                .filter(|f| f.number == 1)
                .map(|f| f.payload)
                .collect();
            assert_eq!(inputs, [b"logits".as_slice(), K.as_bytes()]);
        }

        /// A model importing `ai.onnx` at `version`, with one output.
        fn model_with_opset(version: Option<u64>) -> Vec<u8> {
            let mut graph = Vec::new();
            put_bytes(&mut graph, 2, b"g");
            put_bytes(&mut graph, 12, &value_info("logits", FLOAT));
            let mut model = Vec::new();
            put_varint_field(&mut model, 1, 8);
            if let Some(v) = version {
                let mut set = Vec::new();
                put_bytes(&mut set, 1, b"");
                put_varint_field(&mut set, 2, v);
                put_bytes(&mut model, 8, &set);
            }
            put_bytes(&mut model, 7, &graph);
            model
        }

        /// The TopK node of a rewritten model: (inputs, attribute count).
        fn top_k(model: &[u8]) -> (Vec<Vec<u8>>, usize) {
            let rewritten = with_best_class(model).unwrap();
            let g = fields(&rewritten)
                .unwrap()
                .into_iter()
                .find(|f| f.number == 7)
                .unwrap()
                .payload;
            let node = fields(g)
                .unwrap()
                .into_iter()
                .find(|f| f.number == 1)
                .unwrap();
            let all = fields(node.payload).unwrap();
            (
                all.iter()
                    .filter(|f| f.number == 1)
                    .map(|f| f.payload.to_vec())
                    .collect(),
                all.iter().filter(|f| f.number == 5).count(),
            )
        }

        #[test]
        fn k_is_an_input_from_operator_set_10() {
            for v in [Some(10), Some(17), None] {
                let (inputs, attrs) = top_k(&model_with_opset(v));
                assert_eq!(inputs, [b"logits".to_vec(), K.as_bytes().to_vec()], "{v:?}");
                assert_eq!(attrs, 0);
            }
        }

        #[test]
        fn k_is_an_attribute_before_operator_set_10() {
            for v in [7, 9] {
                let (inputs, attrs) = top_k(&model_with_opset(Some(v)));
                assert_eq!(inputs, [b"logits".to_vec()], "opset {v}");
                assert_eq!(attrs, 1);
            }
        }

        #[test]
        fn garbage_is_an_error() {
            assert!(with_best_class(&[0xff, 0xff]).is_err());
            assert!(with_best_class(&[]).is_err());
        }
    }
}

#[cfg(feature = "ocr-onnx")]
pub mod runtime {
    //! Sessions on the loaded library.

    use std::path::Path;
    use std::sync::OnceLock;

    use anyhow::{anyhow, Result};
    use ort::environment::Environment;
    use ort::session::Session;
    use ort::value::Tensor;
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
        builder(models_dir, device, threads)?
            .commit_from_file(models_dir.join(file))
            .map_err(|e| anyhow!("load {file}: {e}"))
    }

    fn builder(
        models_dir: &Path,
        device: Device,
        threads: usize,
    ) -> Result<ort::session::builder::SessionBuilder> {
        let env = environment(models_dir)?;
        let mut builder = Session::builder(env).map_err(|e| anyhow!("{e}"))?;
        builder = match device {
            Device::Cpu => builder
                .with_intra_threads(threads)
                .map_err(|e| anyhow!("{e}"))?,
            Device::DirectMl => directml(builder)?,
        };
        Ok(builder)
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
    /// caller (see [`Recognizer::run`]).
    pub struct Recognizer(Vec<Mutex<Session>>);

    impl Recognizer {
        /// `callers`: how many threads will call [`Recognizer::run`]
        /// at the same time; the cores are split between them.
        /// The network returns the best class per step
        /// ([`super::best_class`]), not every class's score.
        pub fn load(models_dir: &Path, file: &str, device: Device, callers: usize) -> Result<Self> {
            let callers = callers.clamp(1, cores());
            let model =
                std::fs::read(models_dir.join(file)).map_err(|e| anyhow!("read {file}: {e}"))?;
            let model =
                super::best_class::with_best_class(&model).map_err(|e| anyhow!("{file}: {e}"))?;
            Ok(Self(
                (0..callers)
                    .map(|_| {
                        builder(models_dir, device, (cores() / callers).max(1))?
                            .commit_from_memory(&model)
                            .map_err(|e| anyhow!("load {file}: {e}"))
                            .map(Mutex::new)
                    })
                    .collect::<Result<_>>()?,
            ))
        }

        /// Run recognition on `n` lines of `[3, h, w]`: the best class
        /// and its score at each step, `[n, steps]` each.
        pub fn run(
            &self,
            input: Vec<f32>,
            n: usize,
            h: usize,
            w: usize,
        ) -> Result<super::best_class::BestClasses> {
            use super::best_class::{CLASS, SCORE};
            // A free session when there is one, else wait for the first.
            let mut session = self
                .0
                .iter()
                .find_map(|s| s.try_lock())
                .unwrap_or_else(|| self.0[0].lock());
            let input = Tensor::from_array(([n, 3, h, w], input)).map_err(|e| anyhow!("{e}"))?;
            let out = session
                .run(ort::inputs!["x" => input])
                .map_err(|e| anyhow!("{e}"))?;
            let (shape, score) = out[SCORE]
                .try_extract_tensor::<f32>()
                .map_err(|e| anyhow!("{e}"))?;
            let (_, class) = out[CLASS]
                .try_extract_tensor::<i64>()
                .map_err(|e| anyhow!("{e}"))?;
            // [n, steps, 1]
            if shape.len() != 3 || shape[0] as usize != n || score.len() != class.len() {
                anyhow::bail!("unexpected rec output shape {shape:?}");
            }
            Ok(super::best_class::BestClasses {
                steps: shape[1] as usize,
                class: class.iter().map(|&c| c.max(0) as u32).collect(),
                score: score.to_vec(),
            })
        }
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

    #[test]
    fn a_build_for_a_newer_os_is_left_out() {
        // The macOS wheel needs 14: a Mac on 12.7 runs OCR on rten.
        assert!(!fits(Some((14, 0)), Some((12, 7))));
        assert!(!fits(Some((14, 0)), Some((13, 6))));
        assert!(fits(Some((14, 0)), Some((14, 0))));
        assert!(fits(Some((14, 0)), Some((26, 1))));
        // No minimum, or an OS release that cannot be read: try to load.
        assert!(fits(None, Some((12, 7))));
        assert!(fits(Some((14, 0)), None));
    }

    #[test]
    fn os_versions_parse() {
        assert_eq!(parse_os_version("12.7.6"), Some((12, 7)));
        assert_eq!(parse_os_version("14.0"), Some((14, 0)));
        assert_eq!(parse_os_version("26"), Some((26, 0)));
        assert_eq!(parse_os_version(" 15.1\n"), Some((15, 1)));
        assert_eq!(parse_os_version(""), None);
        assert_eq!(parse_os_version("x.1"), None);
    }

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
            min_os: None,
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
            min_os: None,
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
            min_os: None,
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
