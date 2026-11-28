//! WebAssembly Component Model plugin host.
//!
//! Each WASM plugin implements the `moonlens:plugin/provider` world defined
//! in `wit/moonlens.wit`. The host instantiates the component once at load
//! time, configures a sandbox via WASI preview2 with permissions filtered
//! per the manifest, then calls `provider.run` from the [`Provider`]
//! trait. From the pipeline's perspective WASM and sidecar plugins are
//! interchangeable.
//!
//! Bindings are generated at compile time with `wasmtime::component::bindgen!`
//! against the SDK WIT, which is kept in lockstep with the host WIT.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result};
use async_trait::async_trait;
use parking_lot::Mutex;
use tokio::task;
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store, UpdateDeadline};
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

use crate::providers::{
    Capability, OcrLine, Provider, ProviderError, ProviderHandle, TaskInput, TaskOutput,
    TranscriptSegment,
};

use super::manifest::PluginManifest;

wasmtime::component::bindgen!({
    world: "plugin",
    path: "src/plugins/wit/moonlens.wit",
});

use moonlens::plugin::types as wit_types;

struct State {
    table: ResourceTable,
    wasi: WasiCtx,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

pub struct WasmPlugin {
    provides: Vec<String>,
    instance: Arc<Mutex<Option<LoadedInstance>>>,
    component_bytes: Arc<[u8]>,
}

struct LoadedInstance {
    store: Store<State>,
    bindings: Plugin,
}

impl WasmPlugin {
    pub fn load(manifest: &PluginManifest, dir: &Path) -> Result<Self> {
        let entry = dir.join(&manifest.plugin.entry);
        let component_bytes = std::fs::read(&entry)
            .with_context(|| format!("read wasm component at {}", entry.display()))?;

        // Sanity-check that the component instantiates eagerly so we can
        // surface load-time errors. We then drop the instance and rebuild
        // it on first call to keep memory usage low until the plugin is
        // actually invoked.
        let _ = build_instance(&component_bytes)?;

        // `manifest.plugin.id` is intentionally not stored: the pipeline
        // addresses plugins by the chain id it composes from the id passed
        // into `provider_handles` below, so keeping a second copy here
        // would be dead state. Likewise for `manifest.permissions.network`:
        // the component runs without sockets until WASI p3 lands, so we
        // would be persisting a field we cannot yet honour.
        Ok(Self {
            provides: manifest.capabilities.provides.clone(),
            instance: Arc::new(Mutex::new(None)),
            component_bytes: component_bytes.into(),
        })
    }

    pub fn provider_handles(&self, plugin_id: &str) -> Vec<(String, ProviderHandle)> {
        self.provides
            .iter()
            .filter_map(|cap_str| parse_cap(cap_str).map(|c| (cap_str.clone(), c)))
            .map(|(cap_str, cap)| {
                let chain_id = format!("plugin.{plugin_id}.{cap_str}");
                let handle: ProviderHandle = Arc::new(WasmProvider {
                    id: chain_id.clone(),
                    capability: cap,
                    component: self.component_bytes.clone(),
                    instance: self.instance.clone(),
                });
                (chain_id, handle)
            })
            .collect()
    }
}

fn parse_cap(s: &str) -> Option<Capability> {
    Some(match s {
        "translator" => Capability::Translate,
        "ocr" => Capability::Ocr,
        "asr" => Capability::Asr,
        "explain" => Capability::Explain,
        "summarize" => Capability::Summarize,
        "reverse_image_search" => Capability::ReverseImageSearch,
        "qr_handler" => Capability::QrHandler,
        "intent_classifier" => Capability::IntentClassifier,
        _ => return None,
    })
}

/// One engine for every plugin. Epoch interruption lets a call be
/// stopped from outside ([`Cancel`]): without it a call the pipeline
/// gave up on (timeout) keeps a blocking thread and the plugin's lock
/// busy until it returns, possibly never.
fn engine() -> Result<Engine> {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    if let Some(e) = ENGINE.get() {
        return Ok(e.clone());
    }
    let mut cfg = Config::new();
    cfg.wasm_component_model(true);
    cfg.consume_fuel(false);
    cfg.epoch_interruption(true);
    let engine = Engine::new(&cfg)?;
    Ok(ENGINE.get_or_init(|| engine).clone())
}

/// Period of the epoch ticker while a plugin call runs.
const TICK: std::time::Duration = std::time::Duration::from_millis(100);

/// Plugin calls running now; the ticker sleeps while there are none.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// Marks a plugin call as running: while one runs, the epoch moves
/// every [`TICK`], so a cancel whose own epoch step a callback missed
/// (it read the flag just before the step, then re-armed past it) is
/// still seen within one tick. Idle, the ticker thread is parked.
struct Running;

impl Running {
    fn start(engine: &Engine) -> Self {
        static TICKER: OnceLock<std::thread::Thread> = OnceLock::new();
        let ticker = TICKER.get_or_init(|| {
            let engine = engine.clone();
            std::thread::Builder::new()
                .name("wasm-epoch".into())
                .spawn(move || loop {
                    while RUNNING.load(Ordering::Acquire) == 0 {
                        std::thread::park();
                    }
                    std::thread::sleep(TICK);
                    engine.increment_epoch();
                })
                .expect("spawn wasm epoch ticker")
                .thread()
                .clone()
        });
        RUNNING.fetch_add(1, Ordering::AcqRel);
        ticker.unpark();
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A store whose code runs until a call arms its own cancel check: a
/// new store's epoch deadline is zero, so instrumented code (a start
/// function run while instantiating) would trap at once.
fn new_store<T>(engine: &Engine, data: T) -> Store<T> {
    let mut store = Store::new(engine, data);
    store.set_epoch_deadline(1);
    store.epoch_deadline_callback(|_| Ok(UpdateDeadline::Continue(1)));
    store
}

/// Stops the running call when the caller stops waiting for it (the
/// future of [`WasmProvider::run`] was dropped, e.g. on a timeout).
/// The epoch only moves on such a drop, so a running call pays nothing
/// until then: no ticker thread.
struct Cancel {
    flag: Arc<AtomicBool>,
    engine: Engine,
    finished: bool,
}

impl Drop for Cancel {
    fn drop(&mut self) {
        if !self.finished {
            self.flag.store(true, Ordering::Relaxed);
            self.engine.increment_epoch();
        }
    }
}

fn build_instance(bytes: &[u8]) -> Result<LoadedInstance> {
    let engine = engine()?;
    let component = Component::from_binary(&engine, bytes)?;

    let mut linker = Linker::<State>::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker).context("link wasi to linker")?;

    // No filesystem, no env, no inherited stdio. Network capability
    // will be plumbed via WASI p3 sockets when that stabilises — until
    // then WASM plugins are offline-only by construction.
    let mut wasi_builder = WasiCtxBuilder::new();
    let wasi = wasi_builder.build();
    let state = State {
        table: ResourceTable::new(),
        wasi,
    };

    let mut store = new_store(&engine, state);
    let bindings = Plugin::instantiate(&mut store, &component, &linker)
        .context("instantiate plugin component")?;
    Ok(LoadedInstance { store, bindings })
}

struct WasmProvider {
    id: String,
    capability: Capability,
    component: Arc<[u8]>,
    instance: Arc<Mutex<Option<LoadedInstance>>>,
}

#[async_trait]
impl Provider for WasmProvider {
    fn id(&self) -> &str {
        &self.id
    }
    fn capabilities(&self) -> &[Capability] {
        std::slice::from_ref(&self.capability)
    }
    fn is_local(&self) -> bool {
        // Network access requires p3 wasi sockets which we have not wired
        // yet; while that is the case all WASM plugins are local-only.
        true
    }

    async fn run(&self, input: TaskInput) -> Result<TaskOutput, ProviderError> {
        let component = self.component.clone();
        let cell = self.instance.clone();
        let mut cancel = Cancel {
            flag: Arc::new(AtomicBool::new(false)),
            engine: engine().map_err(provider_other)?,
            finished: false,
        };
        let flag = cancel.flag.clone();
        // wasmtime is synchronous in the configuration we use; offload to
        // the blocking pool so the async runtime stays responsive.
        let out: Result<TaskOutput, ProviderError> = task::spawn_blocking(move || {
            let mut guard = cell.lock();
            // Given up on while waiting for another call to finish.
            if flag.load(Ordering::Relaxed) {
                return Err(ProviderError::Other("plugin call cancelled".into()));
            }
            if guard.is_none() {
                *guard = Some(build_instance(&component).map_err(provider_other)?);
            }
            let inst = guard.as_mut().unwrap();
            // Checked whenever the epoch moves: another call's cancel
            // lets this one go on.
            inst.store.set_epoch_deadline(1);
            let stop = flag.clone();
            inst.store.epoch_deadline_callback(move |_| {
                if stop.load(Ordering::Relaxed) {
                    anyhow::bail!("plugin call cancelled");
                }
                Ok(UpdateDeadline::Continue(1))
            });
            // Given up on before the check above was armed: its epoch
            // step came too early to reach the callback.
            if flag.load(Ordering::Relaxed) {
                return Err(ProviderError::Other("plugin call cancelled".into()));
            }
            let wit_input = to_wit_input(input);
            let running = Running::start(&inst.store.engine().clone());
            let res = inst
                .bindings
                .moonlens_plugin_provider()
                .call_run(&mut inst.store, &wit_input);
            drop(running);
            if flag.load(Ordering::Relaxed) {
                // A trapped instance may be left half-way: start afresh.
                *guard = None;
                return Err(ProviderError::Other("plugin call cancelled".into()));
            }
            let res = res.map_err(provider_other)?;
            match res {
                Ok(out) => Ok(from_wit_output(out)),
                Err(err) => Err(map_wit_error(err)),
            }
        })
        .await
        .map_err(provider_other_join)?;
        cancel.finished = true;
        out
    }
}

fn provider_other<E: std::fmt::Display>(e: E) -> ProviderError {
    ProviderError::Other(e.to_string())
}

fn provider_other_join(e: tokio::task::JoinError) -> ProviderError {
    ProviderError::Other(e.to_string())
}

fn to_wit_input(input: TaskInput) -> wit_types::TaskInput {
    use wit_types::TaskInput as W;
    match input {
        TaskInput::Translate {
            text,
            source_language,
            target_language,
            ..
        } => W::Translate(wit_types::TranslateInput {
            text,
            source_language,
            target_language,
        }),
        TaskInput::Ocr {
            image_png,
            languages,
        } => W::Ocr(wit_types::OcrInput {
            image_png,
            languages,
        }),
        TaskInput::Asr {
            audio_pcm16_mono_16k,
            language_hint,
            ..
        } => W::Asr(wit_types::AsrInput {
            audio: audio_pcm16_mono_16k,
            language_hint,
        }),
        TaskInput::Explain { prompt, image_png } => {
            W::Explain(wit_types::ExplainInput { prompt, image_png })
        }
        TaskInput::Summarize { text } => W::Summarize(text),
        TaskInput::ReverseImageSearch { image_url } => W::ReverseImageSearch(image_url),
        TaskInput::QrHandler { payload } => W::QrHandler(payload),
        TaskInput::IntentClassifier { image_png } => W::IntentClassifier(image_png),
    }
}

fn from_wit_output(out: wit_types::TaskOutput) -> TaskOutput {
    use wit_types::TaskOutput as W;
    match out {
        W::Text(t) => TaskOutput::Text(t),
        W::TextChunk(c) => TaskOutput::TextChunk {
            delta: c.delta,
            done: c.done,
        },
        W::Ocr(lines) => TaskOutput::Ocr {
            lines: lines
                .into_iter()
                .map(|l| OcrLine {
                    text: l.text,
                    bbox: [l.bbox.0, l.bbox.1, l.bbox.2, l.bbox.3],
                    confidence: l.confidence,
                })
                .collect(),
        },
        W::Transcript(segments) => TaskOutput::Transcript {
            segments: segments
                .into_iter()
                .map(|s| TranscriptSegment {
                    start_s: s.start_s,
                    end_s: s.end_s,
                    text: s.text,
                })
                .collect(),
            language: None,
        },
        W::OpenedExternalUrl(u) => TaskOutput::OpenedExternalUrl(u),
        W::Intent(_) => TaskOutput::Intent(crate::providers::Intent::Unknown),
        W::Empty => TaskOutput::Empty,
    }
}

fn map_wit_error(err: wit_types::ProviderError) -> ProviderError {
    use wit_types::ProviderError as W;
    match err {
        W::Timeout(ms) => ProviderError::Timeout(ms),
        W::Offline => ProviderError::Offline,
        W::RateLimit => ProviderError::RateLimit,
        W::UnsupportedLanguage((a, b)) => ProviderError::UnsupportedLanguage(a, b),
        W::LowConfidence => ProviderError::LowConfidence,
        W::Other(s) => ProviderError::Other(s),
    }
}

#[cfg(test)]
mod cancel_tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A call that never returns stops once its caller gives up.
    #[test]
    fn a_dropped_call_stops_a_running_plugin() {
        let engine = engine().unwrap();
        let module = wasmtime::Module::new(
            &engine,
            wat::parse_str(r#"(module (func (export "spin") (loop $l (br $l))))"#).unwrap(),
        )
        .unwrap();
        let cancel = Cancel {
            flag: Arc::new(AtomicBool::new(false)),
            engine: engine.clone(),
            finished: false,
        };
        let flag = cancel.flag.clone();
        let started = Instant::now();
        let run = std::thread::spawn(move || {
            let mut store = Store::new(&engine, ());
            store.set_epoch_deadline(1);
            store.epoch_deadline_callback(move |_| {
                if flag.load(Ordering::Relaxed) {
                    anyhow::bail!("plugin call cancelled");
                }
                Ok(UpdateDeadline::Continue(1))
            });
            let instance = wasmtime::Instance::new(&mut store, &module, &[]).unwrap();
            let spin = instance
                .get_typed_func::<(), ()>(&mut store, "spin")
                .unwrap();
            spin.call(&mut store, ())
        });
        std::thread::sleep(Duration::from_millis(200));
        drop(cancel);
        let res = run.join().unwrap();
        assert!(res.is_err(), "the call should have been stopped");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// A cancel whose epoch step went unseen (a callback read the flag
    /// just before it and re-armed past it) still stops the call: the
    /// ticker moves the epoch while a call runs.
    #[test]
    fn a_cancel_missed_by_the_callback_still_stops_the_call() {
        let engine = engine().unwrap();
        let module = wasmtime::Module::new(
            &engine,
            wat::parse_str(r#"(module (func (export "spin") (loop $l (br $l))))"#).unwrap(),
        )
        .unwrap();
        let flag = Arc::new(AtomicBool::new(false));
        let stop = flag.clone();
        let started = Instant::now();
        let run = std::thread::spawn(move || {
            let mut store = new_store(&engine, ());
            store.set_epoch_deadline(1);
            store.epoch_deadline_callback(move |_| {
                if stop.load(Ordering::Relaxed) {
                    anyhow::bail!("plugin call cancelled");
                }
                Ok(UpdateDeadline::Continue(1))
            });
            let instance = wasmtime::Instance::new(&mut store, &module, &[]).unwrap();
            let spin = instance
                .get_typed_func::<(), ()>(&mut store, "spin")
                .unwrap();
            let _running = Running::start(&engine);
            spin.call(&mut store, ())
        });
        std::thread::sleep(Duration::from_millis(200));
        // The flag alone, without the epoch step of `Cancel::drop`.
        flag.store(true, Ordering::Relaxed);
        let res = run.join().unwrap();
        assert!(res.is_err(), "the call should have been stopped");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// A start function runs while instantiating, before any call arms
    /// its cancel check.
    #[test]
    fn a_start_function_runs_on_a_new_store() {
        let engine = engine().unwrap();
        let module = wasmtime::Module::new(
            &engine,
            wat::parse_str(
                r#"(module (global $n (mut i32) (i32.const 0))
                    (func $init (loop $l
                      (global.set $n (i32.add (global.get $n) (i32.const 1)))
                      (br_if $l (i32.lt_u (global.get $n) (i32.const 1000)))))
                    (start $init))"#,
            )
            .unwrap(),
        )
        .unwrap();
        let mut store = new_store(&engine, ());
        wasmtime::Instance::new(&mut store, &module, &[]).unwrap();
    }

    /// Another call's cancel does not stop this one.
    #[test]
    fn a_call_survives_another_calls_cancel() {
        let engine = engine().unwrap();
        let module = wasmtime::Module::new(
            &engine,
            wat::parse_str(
                r#"(module (func (export "count") (param i32) (result i32)
                    (local $i i32)
                    (loop $l
                      (local.set $i (i32.add (local.get $i) (i32.const 1)))
                      (br_if $l (i32.lt_u (local.get $i) (local.get 0))))
                    (local.get $i)))"#,
            )
            .unwrap(),
        )
        .unwrap();
        let mine = Arc::new(AtomicBool::new(false));
        let other = Cancel {
            flag: Arc::new(AtomicBool::new(false)),
            engine: engine.clone(),
            finished: false,
        };
        let mut store = Store::new(&engine, ());
        store.set_epoch_deadline(1);
        let stop = mine.clone();
        store.epoch_deadline_callback(move |_| {
            if stop.load(Ordering::Relaxed) {
                anyhow::bail!("plugin call cancelled");
            }
            Ok(UpdateDeadline::Continue(1))
        });
        drop(other);
        let instance = wasmtime::Instance::new(&mut store, &module, &[]).unwrap();
        let count = instance
            .get_typed_func::<i32, i32>(&mut store, "count")
            .unwrap();
        assert_eq!(count.call(&mut store, 1_000_000).unwrap(), 1_000_000);
    }
}
