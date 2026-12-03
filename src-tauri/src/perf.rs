//! Usage figures of this app for the performance overlay of the main
//! window (settings › developer, `developer.perf_overlay`).
//!
//! Nothing here runs unless the overlay asks: the screen polls
//! [`sample`] while the overlay is shown and stops when it is hidden.
//!
//! Memory is split three ways, so "is the memory the models?" has an
//! answer: the models (what each load added to this process, see
//! [`Footprint`]), the rest of this process, and the web view's
//! processes (WebView2 / WebKit run the screens in child processes).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime};

use parking_lot::Mutex;
use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// What a loaded model is, for the diagnostics export
/// ([`crate::diagnostics`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelUse {
    /// The engine's job, e.g. "llm", "ocr", "speech", "align".
    pub role: &'static str,
    /// File (or model set) name, without the folder.
    pub name: String,
    /// Where it computes, e.g. "CPU", "GPU NVIDIA GeForce RTX 4080".
    pub device: String,
}

impl ModelUse {
    /// `path`'s file name stands for the model.
    pub fn file(role: &'static str, path: &Path, device: impl Into<String>) -> Self {
        Self::named(
            role,
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            device,
        )
    }

    pub fn named(role: &'static str, name: impl Into<String>, device: impl Into<String>) -> Self {
        Self {
            role,
            name: name.into(),
            device: device.into(),
        }
    }
}

/// One entry of [`LOADED`].
struct Entry {
    id: u64,
    model: ModelUse,
    bytes: u64,
    loaded_at: SystemTime,
    used: Instant,
}

/// The models loaded now, one entry per living [`Footprint`].
static LOADED: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// One loaded model and the memory it holds, counted while it lives:
/// kept beside the model and dropped with it.
#[derive(Debug)]
pub struct Footprint(u64);

impl Footprint {
    pub fn of(bytes: u64, model: ModelUse) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        LOADED.lock().push(Entry {
            id,
            model,
            bytes,
            loaded_at: SystemTime::now(),
            used: Instant::now(),
        });
        Self(id)
    }

    /// The model ran just now (diagnostics show the time since).
    pub fn touch(&self) {
        if let Some(e) = LOADED.lock().iter_mut().find(|e| e.id == self.0) {
            e.used = Instant::now();
        }
    }
}

impl Drop for Footprint {
    fn drop(&mut self) {
        LOADED.lock().retain(|e| e.id != self.0);
    }
}

/// A loaded model as the diagnostics export lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedModel {
    pub model: ModelUse,
    /// Memory the load added to this process.
    pub bytes: u64,
    pub loaded_at: SystemTime,
    /// Time since it last ran (or since the load).
    pub idle: std::time::Duration,
}

/// The models loaded now, in load order.
pub fn loaded_models() -> Vec<LoadedModel> {
    LOADED
        .lock()
        .iter()
        .map(|e| LoadedModel {
            model: e.model.clone(),
            bytes: e.bytes,
            loaded_at: e.loaded_at,
            idle: e.used.elapsed(),
        })
        .collect()
}

/// Claims made so far and the process memory at the last one.
static LAST_CLAIM: Mutex<(u64, u64)> = Mutex::new((0, 0));

/// What one model load added to this process: started just ahead of
/// the load, finished once the model is in memory. Weights on the GPU
/// do not count: they are not in this process's memory.
///
/// Loads may overlap (the translation and text-recognition models are
/// preloaded together). Growth another load already claimed is not
/// claimed twice: a load that sees a claim made after it started counts
/// only from that claim on. The sum over the loads stays the growth of
/// the process; only the split between overlapping loads is approximate.
pub struct Measure {
    before: u64,
    claims: u64,
}

impl Measure {
    pub fn start() -> Self {
        let claims = LAST_CLAIM.lock().0;
        Self {
            before: process_bytes(),
            claims,
        }
    }

    pub fn finish(self, model: ModelUse) -> Footprint {
        let mut last = LAST_CLAIM.lock();
        let now = process_bytes();
        let bytes = claim(self.before, self.claims, *last, now);
        *last = (last.0 + 1, now);
        Footprint::of(bytes, model)
    }
}

/// Bytes a load claims: growth since `before`, or since the latest
/// claim when one was made during the load (`last.0 != claims_at_start`).
fn claim(before: u64, claims_at_start: u64, last: (u64, u64), now: u64) -> u64 {
    let base = if last.0 != claims_at_start {
        before.max(last.1)
    } else {
        before
    };
    now.saturating_sub(base)
}

/// Memory of the loaded models, in bytes.
pub fn model_bytes() -> u64 {
    LOADED.lock().iter().map(|e| e.bytes).sum()
}

/// Memory of this process now (resident set; the working set on
/// Windows), in bytes.
pub fn process_bytes() -> u64 {
    let pid = Pid::from_u32(std::process::id());
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        false,
        ProcessRefreshKind::nothing().with_memory(),
    );
    system.process(pid).map_or(0, |p| p.memory())
}

/// One reading for the overlay.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Sample {
    /// Load of this process, 0-100 over all logical CPUs.
    pub cpu_percent: f32,
    /// Memory of this process without the models.
    pub app_bytes: u64,
    /// Memory of the loaded models.
    pub model_bytes: u64,
    /// Memory of the web view's processes.
    pub webview_bytes: u64,
    /// Load of the busiest GPU engine this process uses, 0-100.
    /// `None` where the OS does not report it.
    pub gpu_percent: Option<f32>,
    /// Dedicated GPU memory this process holds. `None` where the OS
    /// does not report it.
    pub vram_bytes: Option<u64>,
}

/// Sum of the memory of `root`'s descendants (not `root` itself).
pub fn descendants_memory(processes: &[(u32, Option<u32>, u64)], root: u32) -> u64 {
    let mut total = 0;
    let mut frontier = vec![root];
    while let Some(parent) = frontier.pop() {
        for &(pid, ppid, bytes) in processes {
            if ppid == Some(parent) && pid != root {
                total += bytes;
                frontier.push(pid);
            }
        }
    }
    total
}

/// Keeps what the readings are measured against: CPU load is the time
/// used since the previous reading.
struct Sampler {
    system: System,
    pid: Pid,
    cpus: f32,
    #[cfg(windows)]
    gpu: Option<gpu_counters::Counters>,
}

impl Sampler {
    fn new() -> Self {
        let pid = Pid::from_u32(std::process::id());
        Self {
            system: System::new(),
            pid,
            cpus: std::thread::available_parallelism().map_or(1, |n| n.get()) as f32,
            #[cfg(windows)]
            gpu: gpu_counters::Counters::open(pid.as_u32()),
        }
    }

    fn sample(&mut self) -> Sample {
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory().with_cpu(),
        );
        let (cpu, own) = self
            .system
            .process(self.pid)
            .map_or((0.0, 0), |p| (p.cpu_usage(), p.memory()));
        let tree: Vec<_> = self
            .system
            .processes()
            .values()
            .map(|p| (p.pid().as_u32(), p.parent().map(|q| q.as_u32()), p.memory()))
            .collect();
        let models = model_bytes();
        #[cfg(windows)]
        let (gpu_percent, vram_bytes) = self.gpu.as_mut().map_or((None, None), |g| g.sample());
        #[cfg(not(windows))]
        let (gpu_percent, vram_bytes) = (None, None);
        Sample {
            cpu_percent: (cpu / self.cpus).clamp(0.0, 100.0),
            app_bytes: own.saturating_sub(models),
            model_bytes: models.min(own),
            webview_bytes: descendants_memory(&tree, self.pid.as_u32()),
            gpu_percent,
            vram_bytes,
        }
    }
}

/// One reading. The first one after start shows no CPU load yet.
pub fn sample() -> Sample {
    static SAMPLER: Mutex<Option<Sampler>> = Mutex::new(None);
    SAMPLER.lock().get_or_insert_with(Sampler::new).sample()
}

/// GPU figures from the performance counters of Windows (the source of
/// Task Manager's GPU columns): any GPU and driver, no vendor library.
#[cfg(windows)]
mod gpu_counters {
    use std::collections::HashMap;

    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_FMT_LARGE, PDH_HCOUNTER,
        PDH_HQUERY, PDH_MORE_DATA,
    };

    pub struct Counters {
        query: PDH_HQUERY,
        engine: PDH_HCOUNTER,
        memory: PDH_HCOUNTER,
        /// Instance names of this process start with this.
        tag: String,
    }

    // The query is only used under the sampler's lock.
    unsafe impl Send for Counters {}

    impl Counters {
        pub fn open(pid: u32) -> Option<Self> {
            let mut query = PDH_HQUERY::default();
            let mut engine = PDH_HCOUNTER::default();
            let mut memory = PDH_HCOUNTER::default();
            unsafe {
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                    return None;
                }
                let added = PdhAddEnglishCounterW(
                    query,
                    w!("\\GPU Engine(*)\\Utilization Percentage"),
                    0,
                    &mut engine,
                ) == 0
                    && PdhAddEnglishCounterW(
                        query,
                        w!("\\GPU Process Memory(*)\\Dedicated Usage"),
                        0,
                        &mut memory,
                    ) == 0;
                if !added {
                    PdhCloseQuery(query);
                    return None;
                }
                // Utilisation is a rate: the first reading is the baseline.
                PdhCollectQueryData(query);
            }
            Some(Self {
                query,
                engine,
                memory,
                tag: format!("pid_{pid}_"),
            })
        }

        pub fn sample(&mut self) -> (Option<f32>, Option<u64>) {
            if unsafe { PdhCollectQueryData(self.query) } != 0 {
                return (None, None);
            }
            let engines = read(self.engine, PDH_FMT_DOUBLE, &self.tag, |v| unsafe {
                v.Anonymous.doubleValue
            });
            let memory = read(self.memory, PDH_FMT_LARGE, &self.tag, |v| unsafe {
                v.Anonymous.largeValue as f64
            });
            (
                engines.map(|e| busiest_engine(&e) as f32),
                memory.map(|m| m.iter().map(|(_, v)| *v).sum::<f64>() as u64),
            )
        }
    }

    impl Drop for Counters {
        fn drop(&mut self) {
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    /// Task Manager's figure: engines of one type (3D, compute, copy …)
    /// add up, the busiest type counts.
    fn busiest_engine(items: &[(String, f64)]) -> f64 {
        let mut by_type: HashMap<&str, f64> = HashMap::new();
        for (name, v) in items {
            let kind = name.rsplit("engtype_").next().unwrap_or(name);
            *by_type.entry(kind).or_default() += v;
        }
        by_type.into_values().fold(0.0, f64::max).clamp(0.0, 100.0)
    }

    /// Values of the instances of this process (name, value).
    fn read(
        counter: PDH_HCOUNTER,
        format: windows::Win32::System::Performance::PDH_FMT,
        tag: &str,
        value: impl Fn(&windows::Win32::System::Performance::PDH_FMT_COUNTERVALUE) -> f64,
    ) -> Option<Vec<(String, f64)>> {
        let mut size = 0u32;
        let mut count = 0u32;
        let status =
            unsafe { PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, None) };
        if status != PDH_MORE_DATA {
            // No instance at all: this process uses no GPU.
            return Some(Vec::new());
        }
        // u64 words keep the items aligned.
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let status = unsafe {
            PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, Some(items))
        };
        if status != 0 {
            return None;
        }
        let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
        Some(
            items
                .iter()
                .filter_map(|i| {
                    let name = unsafe { i.szName.to_string() }.ok()?;
                    name.starts_with(tag).then(|| (name, value(&i.FmtValue)))
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descendants_sum_children_and_grandchildren_only() {
        let tree = [
            (1, None, 100),
            (10, Some(1), 5),
            (11, Some(10), 7),
            (12, Some(10), 3),
            (20, Some(2), 999),
        ];
        assert_eq!(descendants_memory(&tree, 1), 15);
        assert_eq!(descendants_memory(&tree, 10), 10);
        assert_eq!(descendants_memory(&tree, 20), 0);
    }

    #[test]
    fn footprint_counts_while_alive() {
        let base = model_bytes();
        let m = |name: &str| ModelUse::named("test", name, "CPU");
        let a = Footprint::of(300, m("perf-a"));
        let b = Footprint::of(200, m("perf-b"));
        let listed = |n: &str| loaded_models().into_iter().any(|l| l.model.name == n);
        assert!(listed("perf-a") && listed("perf-b"));
        assert_eq!(model_bytes(), base + 500);
        drop(a);
        assert!(!listed("perf-a") && listed("perf-b"));
        assert_eq!(model_bytes(), base + 200);
        drop(b);
        assert!(!listed("perf-b"));
        assert_eq!(model_bytes(), base);
    }

    #[test]
    fn overlapping_loads_do_not_claim_growth_twice() {
        // A and B start at 1000; A finishes at 1500, B at 1800.
        let a = claim(1000, 0, (0, 0), 1500);
        let b = claim(1000, 0, (1, 1500), 1800);
        assert_eq!((a, b), (500, 300));
        assert_eq!(a + b, 800);
        // No claim during the load: growth since its start.
        assert_eq!(claim(1200, 1, (1, 1800), 1700), 500);
        // The process shrank: nothing claimed.
        assert_eq!(claim(1000, 0, (0, 0), 900), 0);
    }

    #[test]
    fn sample_reports_this_process() {
        let s = sample();
        assert!(s.app_bytes + s.model_bytes > 0);
        assert!((0.0..=100.0).contains(&s.cpu_percent));
    }
}
