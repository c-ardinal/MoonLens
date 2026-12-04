//! Orchestrates capture -> intent -> provider chain -> storage + UI events.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Result;
use parking_lot::RwLock;
use serde::Serialize;
use tokio::time::timeout;

use futures::StreamExt;

use crate::{
    erase, intent, lang, layout, ocr_cleanup,
    plugins::PluginRegistry,
    providers::{
        asr_whisper::WhisperCppProvider, glossary::TranslateOptions, ocr_ocrs::OcrsProvider,
        qr_rqrr::RqrrProvider, search_serpapi::BrowserSearchProvider,
        translate_deepl::DeepLTranslator, translate_gemini::GeminiProvider,
        translate_llama::LlamaTranslator, translate_ollama::OllamaTranslator, Capability, Intent,
        OcrLine, ProviderError, ProviderHandle, TaskInput, TaskOutput, TranslateContext,
    },
    scan_margin::Visible,
    settings::{
        schema::{FallbackCondition, TaskChain},
        SettingsStore,
    },
    step_timing::{self, StepTiming},
    storage::Storage,
    text_style, translate_plan,
    translation_cache::{self, CachedTranslation, DiskCache, Lookup, TranslationCache},
};

/// Outcome reported to the UI per task attempt. `used_provider`/`via_cloud`
/// power the privacy indicator and chain-visualization in the settings UI.
#[derive(Debug, Clone, Serialize)]
pub struct TaskResult {
    pub task: String,
    pub output: TaskOutput,
    pub used_provider: String,
    /// Display name of the model `used_provider` ran (see
    /// [`crate::providers::Provider::model_label`]).
    pub used_model: Option<String>,
    pub via_cloud: bool,
    pub latency_ms: u64,
    pub fallback_reasons: Vec<String>,
}

/// Callback signature used by streaming translators to publish each
/// token delta. Kept behind a type alias so `Pipeline` does not trip
/// the `clippy::type_complexity` lint every time it appears.
pub type ChunkSink = Arc<dyn Fn(String, bool) + Send + Sync>;

/// Callback fired before each translation request of a capture; see
/// [`Pipeline::translate_capture_with_progress`].
pub type ProgressSink<'a> = dyn Fn(&TranslationProgress) + Send + Sync + 'a;

/// Where a capture's translation stands, sent to the selector before
/// each request so it can show finished blocks and stream the next ones
/// into the right places.
#[derive(Debug, Clone, Serialize)]
pub struct TranslationProgress {
    pub blocks: Vec<LensBlock>,
    /// Indices into `blocks` that the next request streams into, in
    /// order.
    pub streaming: Vec<usize>,
}

fn notify(progress: Option<&ProgressSink<'_>>, bundle: &CaptureFlowResult, streaming: &[usize]) {
    if let Some(p) = progress {
        p(&TranslationProgress {
            blocks: bundle.blocks.clone(),
            streaming: streaming.to_vec(),
        });
    }
}

pub struct Pipeline {
    settings: Arc<SettingsStore>,
    storage: Arc<Storage>,
    plugins: Option<Arc<PluginRegistry>>,
    providers: RwLock<HashMap<String, ProviderHandle>>,
    sticky: RwLock<HashMap<String, (String, Instant)>>,
    /// Optional callback fired whenever a streaming translator emits a
    /// chunk. Used by the Tauri wiring to forward chunks to the
    /// overlay webview; unset in test builds that construct a pipeline
    /// directly.
    chunk_sink: RwLock<Option<ChunkSink>>,
    /// Per-paragraph translations, so text seen before shows instantly.
    cache: TranslationCache,
}

/// Time a local translator gets per source character on top of nothing:
/// the chain timeout is the floor. A CPU-only PC generates roughly 50
/// Japanese characters a second with the default 2B model, so a fixed
/// 15 s cut the later paragraphs of a long capture (about 1,800
/// characters) and left them untranslated.
const LOCAL_TRANSLATE_MS_PER_CHAR: u64 = 40;

/// `true` when an OCR chain error only says "no text here": every engine
/// returned a low-confidence (empty) result or is not installed. Timeouts
/// and engine errors are real failures and return `false`.
pub fn ocr_found_nothing(e: &ProviderError) -> bool {
    match e {
        ProviderError::LowConfidence => true,
        ProviderError::Other(msg) => msg.strip_prefix("all providers failed: ").is_some_and(|r| {
            let low = ProviderError::LowConfidence.to_string();
            // At least one engine must have run: a chain of unknown ids
            // (e.g. a config written by another build) is a setup error.
            r.split("; ").any(|reason| reason.ends_with(&low))
                && r.split("; ").all(|reason| {
                    reason.ends_with(&low)
                        || reason.contains(": not installed")
                        || reason.ends_with(": not registered")
                })
        }),
        _ => false,
    }
}

/// Time local OCR gets per megapixel on top of the chain timeout floor.
/// A full 3840x2160 frame (8.3 MP) on a slower CPU needs more than the
/// default 5 s, and a timeout there used to read as "no text".
const LOCAL_OCR_MS_PER_MEGAPIXEL: u64 = 1500;

/// Width and height from a PNG header, without decoding the image.
fn png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
    Some((w, h))
}

/// Least time a local explain / summarize request gets. The general
/// model (about 5 GB) is loaded on the first request, not at launch, and
/// the answer is free text whose length does not follow the input: the
/// chain's 10 s ran out during the load itself.
const LOCAL_ASSIST_MIN_MS: u64 = 180_000;

/// Time a local explain / summarize request gets per prompt character
/// (reading the prompt), on top of [`LOCAL_ASSIST_MIN_MS`].
const LOCAL_ASSIST_MS_PER_CHAR: u64 = 40;

/// Timeout for one provider call. Local translation scales with the
/// text length (generation time grows with it), local OCR with the image
/// area, local explain / summarize get the time a model load plus a free
/// text answer needs; everything else, and any cloud provider, keeps the
/// chain's fixed timeout.
pub fn effective_timeout(chain_ms: u32, input: &TaskInput, is_local: bool) -> Duration {
    let floor = u64::from(chain_ms);
    let ms = match input {
        TaskInput::Translate { text, .. } if is_local => {
            floor.max(text.chars().count() as u64 * LOCAL_TRANSLATE_MS_PER_CHAR)
        }
        TaskInput::Ocr { image_png, .. } if is_local => match png_dimensions(image_png) {
            Some((w, h)) => {
                floor.max(u64::from(w) * u64::from(h) * LOCAL_OCR_MS_PER_MEGAPIXEL / 1_000_000)
            }
            None => floor,
        },
        TaskInput::Explain { prompt: text, .. } | TaskInput::Summarize { text } if is_local => {
            floor.max(LOCAL_ASSIST_MIN_MS + text.chars().count() as u64 * LOCAL_ASSIST_MS_PER_CHAR)
        }
        _ => floor,
    };
    Duration::from_millis(ms)
}

impl Pipeline {
    pub fn new(
        settings: Arc<SettingsStore>,
        storage: Arc<Storage>,
        plugins: Arc<PluginRegistry>,
    ) -> Self {
        let mut cache = TranslationCache::default();
        if !storage.data_dir.as_os_str().is_empty() {
            match DiskCache::open(storage.data_dir.join(DiskCache::FILE_NAME)) {
                Ok(disk) => cache = cache.with_disk(disk),
                Err(e) => tracing::warn!("translation cache stays in memory: {e:#}"),
            }
        }
        let me = Self {
            settings,
            storage,
            plugins: Some(plugins),
            providers: RwLock::new(HashMap::new()),
            sticky: RwLock::new(HashMap::new()),
            chunk_sink: RwLock::new(None),
            cache,
        };
        me.rebuild_providers();
        me
    }

    /// Plugin-free constructor used by integration tests and any future
    /// headless entry point. Caller supplies an explicit provider map;
    /// no discovery or built-in lookup happens.
    pub fn with_providers(
        settings: Arc<SettingsStore>,
        storage: Arc<Storage>,
        providers: HashMap<String, ProviderHandle>,
    ) -> Self {
        Self {
            settings,
            storage,
            plugins: None,
            providers: RwLock::new(providers),
            sticky: RwLock::new(HashMap::new()),
            chunk_sink: RwLock::new(None),
            cache: TranslationCache::default(),
        }
    }

    /// Replace the translation cache (tests: one that also writes to
    /// disk).
    pub fn with_translation_cache(mut self, cache: TranslationCache) -> Self {
        self.cache = cache;
        self
    }

    /// Install a callback that every Ollama-style streaming provider
    /// will invoke per chunk. Re-runs provider discovery so existing
    /// provider instances see the new sink.
    pub fn set_chunk_sink(&self, sink: Option<ChunkSink>) {
        *self.chunk_sink.write() = sink;
        self.rebuild_providers();
    }

    /// Delete cached translations, on disk too: those read from one app
    /// (`Some("")` = text that belongs to no app), or all of them.
    pub fn clear_translation_cache(&self, app: Option<&str>) -> anyhow::Result<usize> {
        self.cache.clear(app)
    }

    /// Developer setting: translate every paragraph, without reading or
    /// writing the translation cache (until the next launch). Only while
    /// developer features are on; switching them off ends it too.
    pub fn set_translation_cache_bypassed(&self, on: bool) {
        self.cache
            .set_bypassed(on && self.settings.snapshot().developer.enabled);
    }

    pub fn translation_cache_bypassed(&self) -> bool {
        self.cache.bypassed()
    }

    /// Size of the translation cache on disk.
    pub fn translation_cache_usage(&self) -> anyhow::Result<translation_cache::Usage> {
        self.cache.usage()
    }

    /// What cached translations are checked against under the current
    /// settings. Take one per capture.
    fn cache_stamp(&self, bundle: &CaptureFlowResult) -> CacheStamp {
        let s = self.settings.snapshot();
        // What the translator is shown with the text shapes the result
        // (who "he" is, which subject was left out): the same words after
        // other lines are another cache entry.
        let context = if bundle.earlier.is_empty() || !self.translator_takes_context() {
            String::new()
        } else {
            translation_cache::fingerprint(
                bundle
                    .earlier
                    .iter()
                    .flat_map(|(source, translation)| [source.as_str(), translation.as_str()]),
            )
        };
        // A translation plugin that was updated answers differently
        // under the same id and config.
        let plugins: Vec<(String, String)> = self
            .plugins
            .iter()
            .flat_map(|p| p.list())
            .filter(|p| p.enabled)
            .map(|p| (p.id, p.version))
            .collect();
        CacheStamp {
            engine: engine_fingerprint(&s, &plugins),
            // The glossary of the app the text was read from.
            options: TranslateOptions::from_settings(&s.translation)
                .effective(bundle.app.as_deref()),
            context,
            persist: s.storage.keep_translation_cache,
        }
    }

    /// Digest of everything outside the text that shapes a translation
    /// for `app` into `target`: engine setup, style, the whole glossary.
    /// Translations made under one epoch may be shown again without
    /// asking the cache; after a change each paragraph goes through the
    /// cache, which knows what the change touched.
    pub fn translation_epoch(&self, app: Option<&str>, target: &str) -> String {
        let s = self.settings.snapshot();
        let plugins: Vec<(String, String)> = self
            .plugins
            .iter()
            .flat_map(|p| p.list())
            .filter(|p| p.enabled)
            .map(|p| (p.id, p.version))
            .collect();
        // The app's own glossary where it has one: editing another
        // app's leaves this one's translations as they are.
        let options = TranslateOptions::from_settings(&s.translation);
        let options = format!("{:?}", options.effective(app));
        translation_cache::fingerprint([
            engine_fingerprint(&s, &plugins).as_str(),
            options.as_str(),
            app.unwrap_or_default(),
            target.trim().to_ascii_lowercase().as_str(),
        ])
    }

    /// Rebuild the in-memory provider map from the current settings. Called
    /// on startup and whenever settings hot-reload.
    pub fn rebuild_providers(&self) {
        let s = self.settings.snapshot();
        let mut map: HashMap<String, ProviderHandle> = HashMap::new();
        let empty = serde_json::Value::Object(Default::default());
        let sink = self.chunk_sink.read().clone();
        let use_gpu = s.performance.use_gpu_if_available;
        let opts = Arc::new(TranslateOptions::from_settings(&s.translation));
        for (id, cfg) in &s.providers.configs {
            if let Some(h) = builtin_provider(id, cfg, sink.as_ref(), use_gpu, &opts) {
                map.insert(id.clone(), h);
            }
        }
        // Plugin providers register themselves through the registry. The
        // registry is optional so the pipeline can be constructed headless
        // in tests or future non-Tauri entry points.
        if let Some(plugins) = &self.plugins {
            for (id, handle) in plugins.providers() {
                map.insert(id, handle);
            }
        }
        // Any built-in id referenced by a chain without a `configs` entry
        // still gets a provider with default settings. Without this, a
        // user config that omits e.g. `[providers.configs.rqrr]` (the
        // shipped default does) silently disabled QR decoding.
        // Chains as `run` sees them, so ids added by the upgrades
        // (e.g. Windows OCR, renamed ids) get registered too.
        for id in [
            Capability::Translate,
            Capability::Ocr,
            Capability::Asr,
            Capability::Explain,
            Capability::Summarize,
            Capability::ReverseImageSearch,
            Capability::QrHandler,
            Capability::IntentClassifier,
        ]
        .into_iter()
        .flat_map(|cap| pick_chain(&s, cap).chain)
        {
            if map.contains_key(&id) {
                continue;
            }
            if let Some(h) = builtin_provider(&id, &empty, sink.as_ref(), use_gpu, &opts) {
                map.insert(id, h);
            }
        }
        // Report chain entries the running build cannot serve (an id from
        // an older version, a disabled plugin, a typo).
        let mut registered: HashMap<String, Vec<Capability>> = map
            .iter()
            .map(|(id, h)| (id.clone(), h.capabilities().to_vec()))
            .collect();
        // Served inside the pipeline, not by a registered provider.
        registered
            .entry(BUILTIN_INTENT_ID.to_string())
            .or_default()
            .push(Capability::IntentClassifier);
        crate::settings::validate::publish(
            crate::settings::validate::Source::Providers,
            crate::settings::validate::check_providers(&s, &registered),
        );
        *self.providers.write() = map;
    }

    /// Preload the first local provider of the translate chain (and of
    /// explain / summarize when it differs) so the first capture after
    /// launch does not pay a multi-second model load. Best-effort:
    /// failures are logged, never surfaced.
    pub async fn warm_up(&self) {
        let s = self.settings.snapshot();
        let providers = self.providers.read().clone();
        let mut seen = std::collections::HashSet::new();
        for chain in [
            &s.providers.translate.chain,
            &s.providers.explain.chain,
            &s.providers.summarize.chain,
        ] {
            let first_local = chain
                .iter()
                .filter_map(|id| providers.get(id).map(|p| (id, p)))
                .find(|(_, p)| p.is_local());
            if let Some((id, p)) = first_local {
                if seen.insert(id.clone()) {
                    match p.warm_up().await {
                        Ok(()) => tracing::info!("warmed up provider {id}"),
                        Err(e) => tracing::warn!("warm-up of {id} failed: {e}"),
                    }
                }
            }
        }
    }

    /// Load the built-in translation model in the background when the
    /// translate chain uses it and it is installed, so the first capture does not pay the
    /// multi-second load. Set `preload = false` in its config to skip.
    /// The handle ends when the model is ready.
    pub fn preload_local_llm(&self) -> Option<std::thread::JoinHandle<()>> {
        let s = self.settings.snapshot();
        let (path, cfg) = local_llm(&s)?;
        if cfg.get("preload").and_then(|v| v.as_bool()) == Some(false) {
            return None;
        }
        let use_gpu = s.performance.use_gpu_if_available;
        crate::providers::translate_llama::preload(path, use_gpu, &cfg)
    }

    /// The file of the built-in translation model when the translate
    /// chain uses it.
    pub fn local_llm_path(&self) -> Option<std::path::PathBuf> {
        local_llm(&self.settings.snapshot()).map(|(path, _)| path)
    }

    /// Load what reading the screen needs (the translation model and
    /// the first installed local text recogniser) in the background: both may
    /// have been freed while unused (see [`crate::model_idle`]), and a
    /// window that opens should not wait for them at its first reading.
    pub fn preload_for_reading(&self) {
        self.preload_local_llm();
        self.preload_ocr();
    }

    /// Load the first installed local text recogniser in the
    /// background. A GPU recogniser measures its backends on loading,
    /// so a reading that started it would wait for the measurement.
    pub fn preload_ocr(&self) {
        let s = self.settings.snapshot();
        let providers = self.providers.read();
        // In chain order, as `run` falls through: the first local
        // recogniser that loads is the one a reading will use.
        let chain: Vec<ProviderHandle> = pick_chain(&s, Capability::Ocr)
            .chain
            .iter()
            .filter_map(|id| providers.get(id))
            .filter(|p| p.is_local())
            .cloned()
            .collect();
        tauri::async_runtime::spawn(async move {
            for p in chain {
                match p.warm_up().await {
                    Ok(()) => break,
                    Err(ProviderError::NotInstalled(_)) => {}
                    Err(e) => tracing::warn!("loading {} ahead of use failed: {e}", p.id()),
                }
            }
        });
    }

    /// Run a task through the configured chain, respecting privacy gates,
    /// timeouts, fallback conditions, and session stickiness.
    pub async fn run(
        &self,
        capability: Capability,
        input: TaskInput,
    ) -> Result<TaskResult, ProviderError> {
        let s = self.settings.snapshot();
        let chain = pick_chain(&s, capability);
        let allow_cloud_global = s.privacy.allow_cloud_globally;
        let providers = self.providers.read().clone();
        let mut reasons = Vec::new();
        // Providers that could not run because their model is missing.
        let mut not_installed: Vec<String> = Vec::new();
        let started = Instant::now();

        let ordered = apply_stickiness(&self.sticky, capability, &chain.chain);

        for id in ordered {
            let Some(prov) = providers.get(&id).cloned() else {
                reasons.push(format!("{id}: not registered"));
                continue;
            };
            if !prov.is_local() {
                if !chain.allow_cloud || !allow_cloud_global {
                    reasons.push(format!("{id}: cloud disabled"));
                    continue;
                }
                if !chain.allow_network {
                    reasons.push(format!("{id}: network disabled"));
                    continue;
                }
            }
            let to = effective_timeout(chain.timeout_ms, &input, prov.is_local());
            let res = timeout(to, prov.run(input.clone())).await;
            match res {
                Ok(Ok(out)) => {
                    self.remember_sticky(capability, &id, chain.sticky_session_ms);
                    return Ok(TaskResult {
                        task: format!("{capability:?}").to_lowercase(),
                        output: out,
                        // The instance that ran it: a model switched
                        // during the request is not the one that answered.
                        used_model: prov.model_label().map(str::to_string),
                        used_provider: id,
                        via_cloud: !prov.is_local(),
                        latency_ms: started.elapsed().as_millis() as u64,
                        fallback_reasons: reasons,
                    });
                }
                Ok(Err(ProviderError::NotInstalled(what))) => {
                    reasons.push(format!("{id}: not installed ({what})"));
                    not_installed.push(what);
                }
                Ok(Err(e)) => {
                    if !should_fallback(&chain.fallback_on, &e) {
                        return Err(e);
                    }
                    reasons.push(format!("{id}: {e}"));
                }
                Err(_) => {
                    if !chain
                        .fallback_on
                        .iter()
                        .any(|c| matches!(c, FallbackCondition::Timeout))
                    {
                        return Err(ProviderError::Timeout(to.as_millis() as u32));
                    }
                    reasons.push(format!("{id}: timeout"));
                }
            }
        }
        // Nothing ran because nothing is installed: say so, so the UI can
        // point at the download instead of showing a generic failure.
        if !not_installed.is_empty() && not_installed.len() == reasons.len() {
            return Err(ProviderError::NotInstalled(not_installed.join(", ")));
        }
        if chain.chain.is_empty() {
            return Err(ProviderError::Other(format!(
                "no provider configured for {capability:?}"
            )));
        }
        Err(ProviderError::Other(format!(
            "all providers failed: {}",
            reasons.join("; ")
        )))
    }

    fn remember_sticky(&self, cap: Capability, id: &str, ms: u32) {
        if ms == 0 {
            return;
        }
        let key = format!("{cap:?}");
        self.sticky.write().insert(
            key,
            (
                id.to_string(),
                Instant::now() + Duration::from_millis(ms as u64),
            ),
        );
    }

    /// High-level capture flow: given a region-of-interest PNG, classify
    /// content, run the appropriate providers, and return a user-ready
    /// result bundle. Equivalent to [`Self::analyze_capture`] followed by
    /// [`Self::translate_capture`].
    pub async fn run_capture_flow(
        &self,
        image_png: Vec<u8>,
    ) -> Result<CaptureFlowResult, ProviderError> {
        let mut bundle = self.analyze_capture(image_png).await?;
        if bundle.needs_translation() {
            self.translate_capture(&mut bundle).await?;
        }
        Ok(bundle)
    }

    /// First half of the capture flow: QR decode, OCR and layout. For text
    /// captures the returned bundle has positioned `blocks` without
    /// translations, so the UI can mask the source text and show progress
    /// while [`Self::translate_capture`] runs.
    pub async fn analyze_capture(
        &self,
        image_png: Vec<u8>,
    ) -> Result<CaptureFlowResult, ProviderError> {
        self.analyze_capture_in(image_png, None).await
    }

    /// [`Self::analyze_capture`] of a capture taken wider than the
    /// translation window that shows it (see [`crate::scan_margin`]):
    /// only rows the window shows are kept, and blocks come back in
    /// window pixels, cut to the window.
    pub async fn analyze_capture_in(
        &self,
        image_png: Vec<u8>,
        visible: Option<Visible>,
    ) -> Result<CaptureFlowResult, ProviderError> {
        Ok(self.analyze_capture_lines(image_png, visible).await?.0)
    }

    /// [`Self::analyze_capture_in`], with every OCR line of the capture
    /// (in capture pixels, the margin included; empty for a QR code).
    /// A caller that follows a region keeps them: after a scroll it
    /// reads only the rows that came into view ([`Self::read_lines`])
    /// and lays out old and new lines together ([`Self::lay_out`]).
    pub async fn analyze_capture_lines(
        &self,
        image_png: Vec<u8>,
        visible: Option<Visible>,
    ) -> Result<(CaptureFlowResult, Vec<OcrLine>), ProviderError> {
        let img =
            image::load_from_memory(&image_png).map_err(|e| ProviderError::Other(e.to_string()))?;

        // 1) Try QR — decoding is almost free and short-circuits the rest.
        //    Only inside the window: a code in the scan margin belongs
        //    to whatever lies next to it.
        let qr_png = match visible.map(|v| v.crop(&img)) {
            Some(Some(inside)) => crate::capture::png_bytes(&inside)
                .map_err(|e| ProviderError::Other(e.to_string()))?,
            _ => image_png.clone(),
        };
        let image_size = visible.map_or([img.width(), img.height()], |v| [v.w, v.h]);
        if let Some(bundle) = self.qr_bundle(qr_png, image_size).await {
            return Ok((bundle, vec![]));
        }

        // 2) OCR → layout → translate. Always attempted for text-like or
        //    unknown regions.
        let started = Instant::now();
        let lines = self.read_lines(image_png).await?;
        let mut bundle = match visible {
            Some(v) => self.blocks_of(&img, &v.keep_lines(lines.clone()), visible, false),
            None => self.blocks_of(&img, &lines, None, false),
        };
        bundle.timing.ocr_ms = step_timing::ms(started.elapsed());
        Ok((bundle, lines))
    }

    /// [`Self::analyze_capture_lines`] of a capture where part of the
    /// text is known without OCR (`known`, capture pixels: text the
    /// applications under the window report, see [`crate::screen_text`]).
    /// OCR reads only the rest: the known lines are painted over first,
    /// and what it still finds on them is dropped. Without known lines
    /// it is [`Self::analyze_capture_lines`]. Without an OCR engine the
    /// known lines are the reading; an OCR failure is returned.
    pub async fn analyze_capture_known(
        &self,
        image_png: Vec<u8>,
        visible: Option<Visible>,
        known: &[OcrLine],
    ) -> Result<(CaptureFlowResult, Vec<OcrLine>), ProviderError> {
        if known.is_empty() {
            return self.analyze_capture_lines(image_png, visible).await;
        }
        let img =
            image::load_from_memory(&image_png).map_err(|e| ProviderError::Other(e.to_string()))?;
        // A code in the window is the reading, as without known text.
        if let Some(bundle) = self.decode_qr(&img, visible).await? {
            return Ok((bundle, vec![]));
        }
        let started = Instant::now();
        let masked = crate::capture::png_bytes(&crate::screen_text::mask(&img, known))
            .map_err(|e| ProviderError::Other(e.to_string()))?;
        let mut ocr = match self.read_lines(masked).await {
            Ok(lines) => crate::screen_text::outside(lines, known),
            // No OCR engine at all: the known text is all there is to
            // read, now and later.
            Err(ProviderError::NotInstalled(_)) => Vec::new(),
            // A failure the next reading may not have: reported, so the
            // caller reads again instead of keeping a partial reading.
            Err(e) => return Err(e),
        };
        // OCR corrections apply to OCR lines only: known text is exact.
        let rgba = img.to_rgba8();
        ocr_cleanup::drop_uncertain_on_picture(&rgba, &mut ocr);
        for line in &mut ocr {
            ocr_cleanup::restore_word_gaps(&rgba, line);
        }
        tracing::info!(
            "known text: {} lines, {} more by OCR",
            known.len(),
            ocr.len()
        );
        let lines = crate::screen_text::merge(known, ocr);
        let shown = match visible {
            Some(v) => v.keep_lines(lines.clone()),
            None => lines.clone(),
        };
        let mut bundle = self.blocks_of_with(&img, &shown, visible, false, false);
        bundle.timing.ocr_ms = step_timing::ms(started.elapsed());
        Ok((bundle, lines))
    }

    /// The QR code in `img`, as the bundle of a capture that shows one
    /// (see [`Self::analyze_capture_in`]). For a caller that reads a
    /// capture in parts.
    pub async fn decode_qr(
        &self,
        img: &image::DynamicImage,
        visible: Option<Visible>,
    ) -> Result<Option<CaptureFlowResult>, ProviderError> {
        let inside = visible.and_then(|v| v.crop(img));
        let image_png = crate::capture::png_bytes(inside.as_ref().unwrap_or(img))
            .map_err(|e| ProviderError::Other(e.to_string()))?;
        let image_size = visible.map_or([img.width(), img.height()], |v| [v.w, v.h]);
        Ok(self.qr_bundle(image_png, image_size).await)
    }

    async fn qr_bundle(
        &self,
        image_png: Vec<u8>,
        image_size: [u32; 2],
    ) -> Option<CaptureFlowResult> {
        let res = self
            .run(
                Capability::QrHandler,
                TaskInput::IntentClassifier { image_png },
            )
            .await
            .ok()?;
        let TaskOutput::Text(payload) = &res.output else {
            return None;
        };
        let timing = StepTiming {
            decode_ms: Some(res.latency_ms),
            ..Default::default()
        };
        self.record_history(
            history_kind::QR,
            None,
            Some(payload),
            Some(&res.used_provider),
            res.used_model.as_deref(),
            res.via_cloud,
            Some(&timing),
        );
        Some(CaptureFlowResult {
            intent: Intent::Qr,
            source_text: None,
            result: res,
            source_rect: None,
            blocks: vec![],
            image_size: Some(image_size),
            source_language: None,
            target_language: None,
            app: None,
            earlier: Vec::new(),
            on_screen: Vec::new(),
            timing: StepTiming::default(),
        })
    }

    /// Text recognition alone: the lines of a picture, positioned in its
    /// pixels. Empty when every engine ran and found no text.
    pub async fn read_lines(&self, image_png: Vec<u8>) -> Result<Vec<OcrLine>, ProviderError> {
        let ocr_res = self
            .run(
                Capability::Ocr,
                TaskInput::Ocr {
                    image_png,
                    languages: vec![],
                },
            )
            .await;
        match ocr_res {
            Ok(TaskResult {
                output: TaskOutput::Ocr { lines },
                used_provider,
                latency_ms,
                fallback_reasons,
                ..
            }) => {
                tracing::info!(
                    "OCR: {} lines via {used_provider} in {latency_ms} ms (fallbacks {fallback_reasons:?})",
                    lines.len()
                );
                Ok(lines)
            }
            Ok(other) => {
                tracing::warn!("OCR returned unexpected output: {:?}", other.output);
                Ok(vec![])
            }
            // No OCR engine at all: "no text found" would be a lie.
            Err(e @ ProviderError::NotInstalled(_)) => Err(e),
            // Every engine ran and found nothing: a real "no text".
            Err(e) if ocr_found_nothing(&e) => {
                tracing::info!("OCR found no text: {e}");
                Ok(vec![])
            }
            // Timeout or engine failure: report it instead of claiming
            // the picture has no text.
            Err(e) => {
                tracing::warn!("OCR failed: {e}");
                Err(e)
            }
        }
    }

    /// Paragraph blocks of OCR `lines` positioned in `img`, without
    /// translations. `lines` are the ones to show (of a capture wider
    /// than its window: [`Visible::keep_lines`]). They may lie outside
    /// the window or the picture (rows a scroll took out of view, kept
    /// so their paragraph stays whole): a paragraph with no row left in
    /// view is dropped. With `visible`, blocks come back in window
    /// pixels.
    pub fn lay_out(
        &self,
        img: &image::DynamicImage,
        lines: &[OcrLine],
        visible: Option<Visible>,
    ) -> CaptureFlowResult {
        self.blocks_of(img, lines, visible, true)
    }

    /// [`Self::lay_out`] for lines of [`Self::analyze_capture_known`]
    /// (OCR lines already cleaned up, known text exact).
    pub fn lay_out_known(
        &self,
        img: &image::DynamicImage,
        lines: &[OcrLine],
        visible: Option<Visible>,
    ) -> CaptureFlowResult {
        self.blocks_of_with(img, lines, visible, true, false)
    }

    /// [`Self::lay_out`]. `in_view_only`: drop paragraphs with no row
    /// in view (lines of one reading all are).
    /// Blocks of a document page whose text is known without OCR (the
    /// text layer of a PDF page): `lines` are positioned in `img` pixels
    /// and kept as they are (no OCR clean-up), then laid out as an OCR
    /// reading of `img` would be.
    pub fn analyze_known_lines(
        &self,
        img: &image::DynamicImage,
        lines: &[OcrLine],
    ) -> CaptureFlowResult {
        self.blocks_of_with(img, lines, None, false, false)
    }

    fn blocks_of(
        &self,
        img: &image::DynamicImage,
        lines: &[OcrLine],
        visible: Option<Visible>,
        in_view_only: bool,
    ) -> CaptureFlowResult {
        self.blocks_of_with(img, lines, visible, in_view_only, true)
    }

    fn blocks_of_with(
        &self,
        img: &image::DynamicImage,
        lines: &[OcrLine],
        visible: Option<Visible>,
        in_view_only: bool,
        ocr_cleanup: bool,
    ) -> CaptureFlowResult {
        // Cheap heuristic classifier. A plugin-provided classifier can
        // override through the `intent_classifier` chain in future work.
        let stats = intent::image_stats(img);
        let intent = stats.map_or(Intent::Unknown, intent::classify_stats);
        tracing::info!(
            "capture {}x{}: luma mean {:.1} std {:.1}, intent {intent:?}",
            img.width(),
            img.height(),
            stats.map_or(0.0, |s| s.mean),
            stats.map_or(0.0, |s| s.std),
        );
        // Game screens: texture read as text, letter-spaced words run
        // together (see `ocr_cleanup`).
        let rgba = img.to_rgba8();
        let mut lines = lines.to_vec();
        if ocr_cleanup {
            ocr_cleanup::drop_uncertain_on_picture(&rgba, &mut lines);
            for line in &mut lines {
                ocr_cleanup::restore_word_gaps(&rgba, line);
            }
        }
        // 表の罫線：罫線越しの段落の連結の禁止・セルへの訳文の収容。
        let rules =
            crate::table_rules::Rules::of_pixels(rgba.width(), rgba.height(), rgba.as_raw(), 4);
        // 各行の文字サイズ（墨の高さ基準）：中央揃えの題名と著者名等、枠の高さは
        // 同程度でも文字の大きさが異なる行の連結を防止。
        let sizes: Vec<(layout::BBox, f32)> = lines
            .iter()
            .filter(|l| l.text.trim().chars().count() >= 4 && l.bbox[2] > l.bbox[3])
            .filter_map(|l| {
                let c = layout::estimate_colors(&rgba, l.bbox);
                let m = text_style::measure(&rgba, l.bbox, c)?;
                Some((l.bbox, text_style::estimate(&m, &l.text, &[l.bbox]).font_px))
            })
            .collect();
        let mut text_blocks = layout::group_lines_sized(&lines, &rules, &sizes);
        let height = img.height() as f32;
        let (view_top, view_bottom) =
            visible.map_or((0.0, height), |v| (v.y as f32, v.y as f32 + v.h as f32));
        text_blocks.retain(|b| {
            !in_view_only
                || b.lines
                    .iter()
                    .chain(std::iter::once(&b.bbox).filter(|_| b.lines.is_empty()))
                    .any(|r| r[1] + r[3] / 2.0 >= view_top && r[1] + r[3] / 2.0 <= view_bottom)
        });
        let ocr_text = layout::join_blocks(&text_blocks);
        let image_size = Some(visible.map_or([img.width(), img.height()], |v| [v.w, v.h]));

        if ocr_text.trim().is_empty() {
            // Nothing text-like detected. Return the intent so the UI can
            // offer actions (reverse image search, explain, ...).
            return CaptureFlowResult {
                intent,
                source_text: None,
                source_rect: None,
                blocks: vec![],
                image_size,
                source_language: None,
                target_language: None,
                app: None,
                earlier: Vec::new(),
                on_screen: Vec::new(),
                timing: StepTiming::default(),
                result: TaskResult {
                    task: "capture".into(),
                    output: TaskOutput::Intent(intent),
                    used_provider: BUILTIN_INTENT_ID.into(),
                    used_model: None,
                    via_cloud: false,
                    latency_ms: 0,
                    fallback_reasons: vec![],
                },
            };
        }

        let developer = self.settings.snapshot().developer.clone();
        let readings = ocr_boxes_of(&lines, &text_blocks);
        let decorative = decorative_blocks(&text_blocks, &readings);
        let mut ocr_boxes = match developer.enabled && developer.ocr_boxes {
            true => readings,
            false => Vec::new(),
        }
        .into_iter();
        let erase_time = std::cell::Cell::new(Duration::ZERO);
        let cells = table_cells(&rules, &text_blocks);
        let mut blocks: Vec<LensBlock> = text_blocks
            .iter()
            .zip(cells)
            .zip(decorative)
            .map(|((b, cell), decorative)| {
                // Colours and stroke weight are read from one row: the
                // box of a paragraph may also hold a picture beside it.
                // Of the rows in the picture: a scroll may have taken
                // the others out of view.
                let in_picture = layout::TextBlock {
                    lines: b
                        .lines
                        .iter()
                        .filter(|r| r[1] >= 0.0 && r[1] + r[3] <= height)
                        .copied()
                        .collect(),
                    ..b.clone()
                };
                let sample = match in_picture.lines.is_empty() {
                    true => b.bbox,
                    false => layout::sample_row(&in_picture),
                };
                let colors = (b.bbox[2] > 0.0)
                    .then(|| layout::estimate_colors_in(&rgba, sample, cell.map(|(c, _)| c)));
                // Against the sampled row's own height: the font-size hint
                // of a block may come from its neighbours (see
                // `layout::group_lines`).
                let row_height = match (in_picture.lines.is_empty(), b.vertical) {
                    (true, _) => b.line_height,
                    (false, false) => sample[3],
                    (false, true) => sample[2],
                };
                let bold = colors.is_some_and(|c| {
                    layout::looks_bold(&b.text, layout::stroke_ratio(&rgba, sample, c, row_height))
                });
                // 原文の書式（文字サイズ・ウェイト・字幅・斜体）。縦書きは対象外。
                let metrics = colors
                    .filter(|_| !b.vertical && !in_picture.lines.is_empty())
                    .and_then(|c| text_style::measure(&rgba, sample, c));
                let style = metrics.map(|m| text_style::estimate(&m, &b.text, &in_picture.lines));
                // 行の枠の外側へ続く墨（OCR の枠が切ったディセンダ等）：見本の行と段落の枠を
                // 墨の範囲まで拡張（訳文の表示範囲・原文の消去範囲が文字の一部を欠く現象の防止）。
                let b = &match metrics.map(|m| m.outside) {
                    Some([up, down]) if up > 0.0 || down > 0.0 => grow_row(b, sample, up, down),
                    _ => b.clone(),
                };
                let row_limits = colors
                    .map(|c| layout::row_limits(&rgba, b, c.background))
                    .unwrap_or_default();
                // Text on a picture or gradient: repaint the text pixels
                // only (see `erase`). `None` on a plain background.
                let rows: &[layout::BBox] = if b.lines.is_empty() {
                    std::slice::from_ref(&b.bbox)
                } else {
                    &b.lines
                };
                // セルを満たす段落：罫線・透かしを残し、原文の文字の画素のみ消去。
                let plain_cell = cell.is_some_and(|(_, alone)| alone);
                let started = Instant::now();
                let erase = colors.and_then(|c| {
                    erase::patch(
                        &rgba,
                        &erase::Target {
                            rows,
                            limits: &row_limits,
                            line_height: b.line_height,
                            foreground: c.foreground,
                            bounds: cell.filter(|(_, alone)| *alone).map(|(c, _)| c),
                            plain_too: plain_cell,
                        },
                    )
                });
                erase_time.set(erase_time.get() + started.elapsed());
                // On a picture the erase reads the text colour better.
                // 無地のセル：コントラスト基準の色（消去の色は透かし等の淡色を誤検出）。
                let colors = colors.map(|c| layout::BlockColors {
                    foreground: erase
                        .as_ref()
                        .filter(|_| !plain_cell)
                        .map_or(c.foreground, |e| e.foreground),
                    ..c
                });
                LensBlock {
                    // セル内の唯一の段落：セルの全体を訳文の範囲へ（罫線の内側で改行・縮小）。
                    bbox: match cell {
                        Some((c, true)) => c,
                        _ => b.bbox,
                    },
                    cell: cell.map(|(c, _)| c),
                    fills_cell: cell.is_some_and(|(_, alone)| alone),
                    line_height: b.line_height,
                    source: b.text.clone(),
                    translation: None,
                    colors,
                    same_language: false,
                    from_cache: false,
                    align: b.align,
                    bold,
                    style,
                    decorative,
                    lines: b.lines.clone(),
                    row_limits,
                    erase,
                    size_group: b.size_group,
                    vertical: b.vertical,
                    ocr: ocr_boxes.next().unwrap_or_default(),
                }
            })
            .collect();
        tracing::debug!(
            "text-only erase: {} of {} blocks, {:.1} ms",
            blocks.iter().filter(|b| b.erase.is_some()).count(),
            blocks.len(),
            erase_time.get().as_secs_f64() * 1e3
        );
        table_size_groups(&mut blocks);
        center_titles(&mut blocks, img.width() as f32);
        if let Some(v) = visible {
            v.to_window(&mut blocks);
        }

        let mut bundle = CaptureFlowResult {
            intent: Intent::Text,
            source_language: lang::dominant(blocks.iter().map(|b| b.source.as_str()))
                .map(str::to_string),
            source_text: Some(ocr_text),
            source_rect: None,
            blocks,
            image_size,
            target_language: None,
            app: None,
            earlier: Vec::new(),
            on_screen: Vec::new(),
            timing: StepTiming::default(),
            result: TaskResult {
                task: "ocr".into(),
                output: TaskOutput::Empty,
                used_provider: String::new(),
                used_model: None,
                via_cloud: false,
                latency_ms: 0,
                fallback_reasons: vec![],
            },
        };
        let target = self.settings.snapshot().subtitle.target_language.clone();
        self.prepare_translation(&mut bundle, &target);
        bundle
    }

    /// Set the target language on an analysed bundle, flag the blocks
    /// that are already in it, and clear any previous translation so the
    /// bundle can be (re)translated with [`Self::translate_capture_to`].
    pub fn mark_same_language(bundle: &mut CaptureFlowResult, target: &str) {
        bundle.target_language = Some(target.to_string());
        for b in &mut bundle.blocks {
            // 表のセルの型番・記号・数値（`CAL2_L`・`rw`・`0D`）は原文のまま。
            b.same_language = lang::already_in(&b.source, target)
                || b.decorative
                || (b.cell.is_some() && lang::looks_like_code(&b.source));
            b.translation = b.same_language.then(|| b.source.clone());
            b.from_cache = false;
        }
    }

    /// [`Self::mark_same_language`] plus filling blocks whose translation
    /// into `target` is cached. Call before showing the analysed bundle so
    /// cached paragraphs appear immediately; only the remaining blocks
    /// (see [`LensBlock::needs_request`]) go to the translator.
    pub fn prepare_translation(&self, bundle: &mut CaptureFlowResult, target: &str) {
        Self::mark_same_language(bundle, target);
        let scope = bundle.app.clone().unwrap_or_default();
        let stamp = self.cache_stamp(bundle);
        let CaptureFlowResult {
            blocks, on_screen, ..
        } = bundle;
        for b in blocks {
            if b.same_language {
                continue;
            }
            // Still on screen from the reading before: the same
            // occurrence keeps its translation, whatever was read since.
            // Not while the cache is bypassed: every paragraph is
            // translated anew.
            if let Some((_, kept)) = on_screen
                .iter()
                .filter(|_| !self.cache.bypassed())
                .find(|(s, _)| s.trim() == b.source.trim())
            {
                b.translation = Some(kept.clone());
                b.from_cache = true;
                continue;
            }
            let fingerprint = stamp.fingerprint(&b.source, target);
            if let Some(hit) = self.cache.get(Lookup {
                scope: &scope,
                target,
                source: &b.source,
                context: &stamp.context,
                fingerprint: &fingerprint,
                persist: stamp.persist,
            }) {
                b.translation = Some(hit.text);
                b.from_cache = true;
            }
        }
    }

    /// Second half of the capture flow: translate the analysed blocks in
    /// one request (keeping cross-paragraph context), map the result back
    /// onto each block, and record history.
    pub async fn translate_capture(
        &self,
        bundle: &mut CaptureFlowResult,
    ) -> Result<(), ProviderError> {
        let target = self.settings.snapshot().subtitle.target_language.clone();
        self.translate_capture_to(bundle, &target).await
    }

    /// [`Self::translate_capture`], recording history under `kind`.
    pub async fn translate_capture_recorded_as(
        &self,
        bundle: &mut CaptureFlowResult,
        kind: &str,
    ) -> Result<(), ProviderError> {
        let target = self.settings.snapshot().subtitle.target_language.clone();
        self.translate_capture_as(bundle, &target, None, kind).await
    }

    /// [`Self::translate_capture`] into an explicit target language (the
    /// selector's language switch). Blocks already in `target` are passed
    /// through untouched and left out of the request.
    pub async fn translate_capture_to(
        &self,
        bundle: &mut CaptureFlowResult,
        target_language: &str,
    ) -> Result<(), ProviderError> {
        self.translate_capture_with_progress(bundle, target_language, None)
            .await
    }

    /// [`Self::translate_capture_to`], calling `progress` before every
    /// translation request with the blocks translated so far and the
    /// blocks the request will stream into.
    ///
    /// With a translator that reads [`TranslateContext`] (the built-in
    /// PLaMo engine), a long capture is translated in parts: a small
    /// first part so the first translation appears quickly, then larger
    /// parts, each with the earlier parts and their translations as
    /// history, so nothing is translated with less context than in one
    /// request. Other translators get the whole capture in one request
    /// as before.
    pub async fn translate_capture_with_progress(
        &self,
        bundle: &mut CaptureFlowResult,
        target_language: &str,
        progress: Option<&ProgressSink<'_>>,
    ) -> Result<(), ProviderError> {
        self.translate_capture_as(bundle, target_language, progress, history_kind::CAPTURE)
            .await
    }

    /// [`Self::translate_capture_with_progress`], recording the result in
    /// history under `kind` (see [`history_kind`]) so the history page can
    /// tell region captures, Lens windows and live translation apart.
    pub async fn translate_capture_as(
        &self,
        bundle: &mut CaptureFlowResult,
        target_language: &str,
        progress: Option<&ProgressSink<'_>>,
        kind: &str,
    ) -> Result<(), ProviderError> {
        let s = self.settings.snapshot();
        self.prepare_translation(bundle, target_language);
        let pending: Vec<usize> = (0..bundle.blocks.len())
            .filter(|&i| bundle.blocks[i].needs_request())
            .collect();
        let target_language = target_language.to_string();
        let scope = bundle.app.clone().unwrap_or_default();
        let app = bundle.app.clone();
        let chosen = pick_chain(&s, Capability::Translate)
            .chain
            .into_iter()
            .next();
        let stamp = self.cache_stamp(bundle);

        if pending.is_empty() {
            // Everything is already readable or cached: no round-trip.
            let cached: Vec<CachedTranslation> = bundle
                .blocks
                .iter()
                .filter(|b| b.from_cache)
                .filter_map(|b| {
                    let fingerprint = stamp.fingerprint(&b.source, &target_language);
                    self.cache.get(Lookup {
                        scope: &scope,
                        target: &target_language,
                        source: &b.source,
                        context: &stamp.context,
                        fingerprint: &fingerprint,
                        persist: stamp.persist,
                    })
                })
                .collect();
            let text = bundle
                .blocks
                .iter()
                .filter_map(|b| b.translation.clone())
                .collect::<Vec<_>>()
                .join(layout::BLOCK_SEPARATOR);
            bundle.result = TaskResult {
                task: "translate".into(),
                output: TaskOutput::Text(text),
                // The cache key holds the engine configuration: an entry
                // comes from the model its provider runs now.
                used_model: cached.first().and_then(|c| {
                    let providers = self.providers.read();
                    let label = providers.get(&c.provider)?.model_label();
                    label.map(str::to_string)
                }),
                used_provider: cached
                    .first()
                    .map(|c| c.provider.clone())
                    .unwrap_or_else(|| "builtin.passthrough".into()),
                via_cloud: cached.iter().any(|c| c.via_cloud),
                latency_ms: 0,
                fallback_reasons: vec![],
            };
            return Ok(());
        }

        let sources: Vec<String> = pending
            .iter()
            .map(|&i| bundle.blocks[i].source.clone())
            .collect();
        let in_parts = self.translator_takes_context();
        let parts = if in_parts {
            let costs: Vec<usize> = sources.iter().map(|t| translate_plan::cost(t)).collect();
            translate_plan::plan(
                &costs,
                translate_plan::FIRST_PART,
                translate_plan::LATER_PART,
            )
        } else {
            std::iter::once(0..sources.len()).collect()
        };
        // The first part is read with the text after it as reference, so
        // a heading or a row of short labels is not translated blind. The
        // same reference stays in every later prompt so the prefix cache
        // still matches.
        let reference = if parts.len() > 1 {
            translate_plan::take_reference(
                sources[parts[1].start..].iter().map(String::as_str),
                layout::BLOCK_SEPARATOR,
                translate_plan::REFERENCE,
            )
        } else {
            None
        };

        let started = Instant::now();
        let mut history: Vec<(String, String)> = if in_parts {
            bundle.earlier.clone()
        } else {
            Vec::new()
        };
        let mut first: Option<TaskResult> = None;
        let mut reasons: Vec<String> = Vec::new();
        let mut outputs: Vec<String> = Vec::new();
        for range in parts {
            let idx = &pending[range.clone()];
            notify(progress, bundle, idx);
            let request_text = sources[range.clone()].join(layout::BLOCK_SEPARATOR);
            let context = TranslateContext {
                history: history.clone(),
                reference: reference.clone(),
                app: bundle.app.clone(),
            };
            let translate = match self
                .run(
                    Capability::Translate,
                    TaskInput::Translate {
                        text: request_text.clone(),
                        source_language: "auto".into(),
                        target_language: target_language.clone(),
                        context: context.clone(),
                    },
                )
                .await
            {
                Ok(t) => t,
                Err(e) if first.is_none() => return Err(e),
                Err(e) => {
                    // Earlier parts are already on screen; keep them and
                    // leave the rest untranslated.
                    tracing::warn!("translating the rest of the capture failed: {e}");
                    reasons.push(e.to_string());
                    break;
                }
            };

            let whole = match &translate.output {
                TaskOutput::Text(t) => t.clone(),
                _ => String::new(),
            };
            let (translations, joined): (Vec<Option<Answer>>, String) =
                match layout::split_translation(&whole, idx.len()) {
                    Some(parts) => (
                        parts
                            .into_iter()
                            .map(|text| {
                                Some(Answer {
                                    text,
                                    provider: translate.used_provider.clone(),
                                    via_cloud: translate.via_cloud,
                                })
                            })
                            .collect(),
                        whole.clone(),
                    ),
                    None if in_parts => {
                        // The translator merged or split paragraphs, so
                        // the per-block mapping is ambiguous. Translate
                        // each block on its own, still with the capture's
                        // context, so short labels keep their meaning.
                        let mut ctx = context;
                        let mut out = Vec::with_capacity(idx.len());
                        for (k, &bi) in idx.iter().enumerate() {
                            notify(progress, bundle, &[bi]);
                            let src = &sources[range.start + k];
                            let t = self
                                .translate_one(TaskInput::Translate {
                                    text: src.clone(),
                                    source_language: "auto".into(),
                                    target_language: target_language.clone(),
                                    context: ctx.clone(),
                                })
                                .await;
                            if let Some(t) = &t {
                                ctx.history.push((src.clone(), t.text.clone()));
                                bundle.blocks[bi].translation = Some(t.text.clone());
                            }
                            out.push(t);
                        }
                        let joined = out
                            .iter()
                            .flatten()
                            .map(|t| t.text.clone())
                            .collect::<Vec<_>>()
                            .join(layout::BLOCK_SEPARATOR);
                        (out, joined)
                    }
                    None => {
                        // Same, for translators without context: one
                        // request per block, concurrently.
                        let max = s.performance.max_concurrent_tasks.max(1) as usize;
                        let inputs: Vec<TaskInput> = sources[range.clone()]
                            .iter()
                            .map(|text| TaskInput::Translate {
                                text: text.clone(),
                                source_language: "auto".into(),
                                target_language: target_language.clone(),
                                context: TranslateContext::of_app(app.as_deref()),
                            })
                            .collect();
                        let out: Vec<Option<Answer>> = futures::stream::iter(inputs)
                            .map(|input| self.translate_one(input))
                            .buffered(max)
                            .collect()
                            .await;
                        (out, whole.clone())
                    }
                };
            for (&i, t) in idx.iter().zip(translations) {
                if let Some(answer) = &t {
                    let source = &bundle.blocks[i].source;
                    let fingerprint = stamp.fingerprint(source, &target_language);
                    self.cache.put(
                        Lookup {
                            scope: &scope,
                            target: &target_language,
                            source,
                            context: &stamp.context,
                            fingerprint: &fingerprint,
                            persist: stamp.persist,
                        },
                        CachedTranslation {
                            text: answer.text.clone(),
                            provider: answer.provider.clone(),
                            via_cloud: answer.via_cloud,
                        },
                        // A stand-in engine's answer is not kept past
                        // the session: the chosen engine translates the
                        // text once it works again. Judged per paragraph:
                        // a retry of one block can be served by another
                        // engine than the batch was.
                        chosen.as_deref() == Some(answer.provider.as_str()),
                    );
                }
                bundle.blocks[i].translation = t.map(|a| a.text);
            }
            if !joined.trim().is_empty() {
                outputs.push(joined.clone());
                history.push((request_text, joined));
                translate_plan::trim_history(&mut history, translate_plan::HISTORY);
            }
            reasons.extend(translate.fallback_reasons.iter().cloned());
            first.get_or_insert(translate);
        }
        let Some(first) = first else {
            return Ok(());
        };
        let whole = outputs.join(layout::BLOCK_SEPARATOR);
        bundle.timing.translate_ms = step_timing::ms(started.elapsed());
        self.record_history(
            kind,
            Some(&sources.join(layout::BLOCK_SEPARATOR)),
            Some(whole.as_str()).filter(|t| !t.is_empty()),
            Some(&first.used_provider),
            first.used_model.as_deref(),
            first.via_cloud,
            Some(&bundle.timing),
        );
        // The capture's text in reading order, including blocks served
        // from the cache or already in the target language: `whole` only
        // holds what this run requested, so a partly cached capture would
        // copy and show only some of its paragraphs. When a requested
        // block has no translation of its own (the batch reply could not
        // be split and the per-block retries failed), keep the batch
        // reply instead so no received text is lost.
        let text = if pending
            .iter()
            .all(|&i| bundle.blocks[i].translation.is_some())
        {
            bundle
                .blocks
                .iter()
                .filter_map(|b| b.translation.clone())
                .collect::<Vec<_>>()
                .join(layout::BLOCK_SEPARATOR)
        } else {
            whole
        };
        let latency_ms = started.elapsed().as_millis() as u64;
        tracing::info!(
            "translation: {} blocks ({} chars) via {} in {latency_ms} ms",
            pending.len(),
            sources.iter().map(|t| t.chars().count()).sum::<usize>(),
            first.used_provider,
        );
        bundle.result = TaskResult {
            output: TaskOutput::Text(text),
            latency_ms,
            fallback_reasons: reasons,
            ..first
        };
        Ok(())
    }

    /// Whether the translator that will most likely take the next request
    /// reads [`TranslateContext`]: the first provider in the (sticky)
    /// translate chain that is registered, allowed and installed.
    fn translator_takes_context(&self) -> bool {
        let s = self.settings.snapshot();
        let chain = pick_chain(&s, Capability::Translate);
        let providers = self.providers.read();
        for id in apply_stickiness(&self.sticky, Capability::Translate, &chain.chain) {
            let Some(p) = providers.get(&id) else {
                continue;
            };
            if !p.is_local()
                && (!chain.allow_cloud || !s.privacy.allow_cloud_globally || !chain.allow_network)
            {
                continue;
            }
            if let Some(takes) = p.takes_translation_context() {
                return takes;
            }
        }
        false
    }

    async fn translate_one(&self, input: TaskInput) -> Option<Answer> {
        match self.run(Capability::Translate, input).await {
            Ok(TaskResult {
                output: TaskOutput::Text(t),
                used_provider,
                via_cloud,
                ..
            }) => Some(Answer {
                text: t.trim().to_string(),
                provider: used_provider,
                via_cloud,
            }),
            _ => None,
        }
    }

    /// Append one row to history unless the user turned history off,
    /// then apply the retention settings. `timing`: the time its steps
    /// took (see [`StepTiming`]).
    #[allow(clippy::too_many_arguments)]
    pub fn record_history(
        &self,
        kind: &str,
        source_text: Option<&str>,
        result_text: Option<&str>,
        provider: Option<&str>,
        model: Option<&str>,
        via_cloud: bool,
        timing: Option<&StepTiming>,
    ) {
        self.record_history_of(
            kind,
            source_text,
            result_text,
            provider,
            model,
            via_cloud,
            None,
            timing,
        );
    }

    /// [`Self::record_history`] naming the file the row was translated
    /// from (`image_path`). Returns the new row's id.
    #[allow(clippy::too_many_arguments)]
    pub fn record_history_of(
        &self,
        kind: &str,
        source_text: Option<&str>,
        result_text: Option<&str>,
        provider: Option<&str>,
        model: Option<&str>,
        via_cloud: bool,
        path: Option<&str>,
        timing: Option<&StepTiming>,
    ) -> Option<i64> {
        let s = self.settings.snapshot();
        if !s.storage.keep_history || kind == history_kind::UNRECORDED {
            return None;
        }
        let id = match self.storage.append_with_model(
            kind,
            source_text,
            result_text,
            provider,
            model,
            via_cloud,
            path,
            timing.filter(|t| !t.is_empty()),
        ) {
            Ok(id) => Some(id),
            Err(e) => {
                tracing::warn!("history append failed: {e}");
                None
            }
        };
        // Settings → 履歴: retention period and entry cap.
        if let Err(e) = self
            .storage
            .apply_retention(s.storage.retention_days, s.storage.max_entries)
        {
            tracing::warn!("history retention failed: {e}");
        }
        id
    }
}

/// `kind` values of history rows written by the pipeline. Rows from
/// before these existed use `"translate"`.
pub mod history_kind {
    /// Region / full-screen capture (selector).
    pub const CAPTURE: &str = "capture";
    /// Lens window.
    pub const LENS: &str = "lens";
    /// Live translation (pinned region).
    pub const LIVE: &str = "live";
    /// Text translation page.
    pub const TEXT: &str = "text";
    /// Image translation page (an image file).
    pub const IMAGE: &str = "image";
    /// Decoded QR code.
    pub const QR: &str = "qr";
    /// One live-subtitle run (音声翻訳), with its timed lines.
    pub const SUBTITLE: &str = "subtitle";
    /// Subtitles of a video / audio file (ファイル翻訳), with timed lines.
    pub const FILE_SUBTITLE: &str = "file_subtitle";
    /// A document (PDF) of ファイル翻訳: one row per file and target
    /// language, its paragraphs as record lines (`start_ms` = page).
    pub const DOCUMENT: &str = "document";
    /// Not recorded: the caller records the result itself (a document
    /// page goes into its file's [`DOCUMENT`] row).
    pub const UNRECORDED: &str = "";
}

/// One streamed piece of a translation (`moonlens://translate-chunk`).
#[derive(Debug, Clone, Serialize)]
pub struct TranslateChunk {
    pub delta: String,
    pub done: bool,
}

/// Output of [`Pipeline::run_capture_flow`]. The frontend renders `result`
/// directly; `source_text` is shown above translations for context.
#[derive(Debug, Clone, Serialize)]
pub struct CaptureFlowResult {
    pub intent: Intent,
    pub source_text: Option<String>,
    pub result: TaskResult,
    /// The rect that produced this capture, in monitor-local pixel
    /// coordinates. The overlay uses this to pin the region watcher
    /// onto the same area the user just captured.
    pub source_rect: Option<CaptureFlowRect>,
    /// Paragraph blocks with their position in the captured image and
    /// per-block translation. Drives the in-place (Lens-style) overlay.
    /// Empty for QR / non-text captures.
    #[serde(default)]
    pub blocks: Vec<LensBlock>,
    /// `[width, height]` of the captured image, the coordinate space of
    /// every `blocks[].bbox`.
    pub image_size: Option<[u32; 2]>,
    /// Best guess at the source language (`ja`, `en`, …), if any.
    #[serde(default)]
    pub source_language: Option<String>,
    /// Language the blocks were (or will be) translated into.
    #[serde(default)]
    pub target_language: Option<String>,
    /// Key of the app the capture was read from (a translation window
    /// that follows an app's window), when there is one. Cached
    /// translations are kept per app: the same label can mean different
    /// things in two apps.
    #[serde(skip)]
    pub app: Option<String>,
    /// Source and translation of the captures this one continues (the
    /// subtitles before this one), oldest first. A translator that takes
    /// a [`TranslateContext`] gets them as history of every request, and
    /// a cached translation is used only when it was made after the same
    /// lines: the same words after other lines can mean something else.
    /// Empty: the capture stands alone.
    #[serde(skip)]
    pub earlier: Vec<(String, String)>,
    /// Source and translation of blocks that were on screen, translated,
    /// in the reading before this one. A block that is still there keeps
    /// that translation instead of being translated again in the context
    /// of what was read since.
    #[serde(skip)]
    pub on_screen: Vec<(String, String)>,
    /// Time the steps that made this result took, kept with its history
    /// row. Set by whoever ran each step.
    #[serde(skip)]
    pub timing: StepTiming,
}

/// One paragraph of recognised text, positioned in the captured image.
#[derive(Debug, Clone, Serialize)]
pub struct LensBlock {
    /// `[x, y, w, h]` in captured-image pixels.
    pub bbox: [f32; 4],
    /// Median source line height in pixels (initial font-size hint).
    pub line_height: f32,
    pub source: String,
    /// `None` when translation failed for this block.
    pub translation: Option<String>,
    /// Background / text colour sampled from the capture, used to erase
    /// the original text and paint the translation over it.
    pub colors: Option<layout::BlockColors>,
    /// True when the block is already in the target language (or has no
    /// letters), so it was not sent to the translator and `translation`
    /// is the source text. The overlay leaves such blocks uncovered.
    #[serde(default)]
    pub same_language: bool,
    /// True when `translation` came from the translation cache rather
    /// than this request.
    #[serde(default)]
    pub from_cache: bool,
    /// Horizontal alignment of the source text.
    #[serde(default)]
    pub align: layout::Align,
    /// The source text looks bold (headings, buttons); the translation
    /// is drawn bold too.
    #[serde(default)]
    pub bold: bool,
    /// Rects of the source text rows (`[x, y, w, h]`, captured-image
    /// pixels), top to bottom. The overlay lays the translation over them.
    #[serde(default)]
    pub lines: Vec<[f32; 4]>,
    /// Right edge (captured-image px) the text of each row may reach.
    /// Set only when a picture stands beside some rows of the block, so
    /// the overlay keeps the translation and its mask off the picture.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub row_limits: Vec<f32>,
    /// Set when the text stands on a picture or gradient: the text
    /// pixels repainted from their surroundings. The overlay draws it
    /// instead of the one-colour box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub erase: Option<erase::ErasePatch>,
    /// Labels set in one font share an id (see
    /// [`layout::TextBlock::size_group`]): the renderer draws their
    /// translations in one size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_group: Option<u32>,
    /// Vertical writing (縦書き): `lines` are the source columns, right
    /// to left, and `line_height` is the column width.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vertical: bool,
    /// 段落を囲む表のセル（罫線の内側、`[x, y, w, h]`）。訳文・塗りつぶしはセル外へ不伸長。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<[f32; 4]>,
    /// セル内の唯一の段落：`bbox` はセル（[`Self::cell`]）と同一。塗りつぶしは罫線の手前まで。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fills_cell: bool,
    /// 原文の書式の推定値（`None`：推定不可）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<text_style::TextStyle>,
    /// ロゴ等の装飾文字（大型かつ低信頼度の読取り）：訳文で上書きせず原文のまま。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub decorative: bool,
    /// The OCR readings the block was made of, before rows were merged.
    /// Filled only while `developer.enabled` and `developer.ocr_boxes`, which
    /// draws them over the window.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ocr: Vec<OcrBox>,
}

/// 各ブロックを囲むセル（罫線の内側、横書きのみ）と、セル内の唯一のブロックか否か。
fn table_cells(
    rules: &crate::table_rules::Rules,
    blocks: &[layout::TextBlock],
) -> Vec<Option<(layout::BBox, bool)>> {
    if rules.vertical.is_empty() || rules.horizontal.is_empty() {
        return vec![None; blocks.len()];
    }
    let cells: Vec<Option<layout::BBox>> = blocks
        .iter()
        .map(|b| {
            (!b.vertical && b.bbox[2] > 0.0)
                .then(|| rules.cell_of(b.bbox))
                .flatten()
        })
        .collect();
    let inside = |c: &layout::BBox, b: &layout::BBox| {
        let (x, y) = (b[0] + b[2] / 2.0, b[1] + b[3] / 2.0);
        x >= c[0] && x <= c[0] + c[2] && y >= c[1] && y <= c[1] + c[3]
    };
    cells
        .iter()
        .enumerate()
        .map(|(i, c)| {
            c.map(|c| {
                let alone = blocks
                    .iter()
                    .enumerate()
                    .all(|(j, o)| j == i || !inside(&c, &o.bbox));
                (c, alone)
            })
        })
        .collect()
}

/// 表の文字サイズの統一：同一の列・行のセル（罫線の位置の一致）の段落を 1 組へ。
/// 文字サイズの近い段落（行の高さの比 1.3 倍以内）のみ連結。組の行の高さは中央値。
fn table_size_groups(blocks: &mut [LensBlock]) {
    /// 他の組（[`layout::TextBlock::size_group`]）と重複しない組番号の起点。
    const FIRST_ID: u32 = 1 << 24;
    let cells: Vec<usize> = (0..blocks.len())
        .filter(|&i| blocks[i].fills_cell)
        .collect();
    if cells.len() < 2 {
        return;
    }
    let mut parent: Vec<usize> = (0..cells.len()).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let near = |a: f32, b: f32| (a - b).abs() <= 3.0;
    for a in 0..cells.len() {
        for b in a + 1..cells.len() {
            let (x, y) = (&blocks[cells[a]], &blocks[cells[b]]);
            let [ax, ay, aw, ah] = x.bbox;
            let [bx, by, bw, bh] = y.bbox;
            let column = near(ax, bx) && near(ax + aw, bx + bw);
            let row = near(ay, by) && near(ay + ah, by + bh);
            let ratio =
                x.line_height.max(y.line_height) / x.line_height.min(y.line_height).max(1.0);
            if (column || row) && ratio <= 1.3 {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[ra] = rb;
            }
        }
    }
    let mut groups: std::collections::HashMap<usize, Vec<usize>> = Default::default();
    for (k, &block) in cells.iter().enumerate() {
        let r = root(&mut parent, k);
        groups.entry(r).or_default().push(block);
    }
    for (r, members) in groups {
        if members.len() < 2 {
            continue;
        }
        let mut heights: Vec<f32> = members.iter().map(|&i| blocks[i].line_height).collect();
        heights.sort_by(f32::total_cmp);
        let median = heights[heights.len() / 2];
        for i in members {
            blocks[i].size_group = Some(FIRST_ID + r as u32);
            blocks[i].line_height = median;
        }
    }
}

/// One OCR reading of a [`LensBlock`] (see [`LensBlock::ocr`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct OcrBox {
    /// `[x, y, w, h]`, the same pixels as the block's `bbox`.
    pub bbox: [f32; 4],
    pub confidence: f32,
}

/// 本文の行の高さ：段落の行の高さの下側の中央値（大型の文字が多い画面
/// （ゲームのタイトル）でも本文の高さを基準へ）。
fn body_height(blocks: &[layout::TextBlock]) -> f32 {
    let mut heights: Vec<f32> = blocks.iter().map(|b| b.line_height).collect();
    heights.sort_unstable_by(f32::total_cmp);
    heights
        .get(heights.len().saturating_sub(1) / 2)
        .copied()
        .unwrap_or(0.0)
}

/// 段落 `b` の行 `row` を上へ `up`・下へ `down` 拡張し、段落の枠も追従。
fn grow_row(b: &layout::TextBlock, row: layout::BBox, up: f32, down: f32) -> layout::TextBlock {
    let mut b = b.clone();
    for r in b.lines.iter_mut().filter(|r| **r == row) {
        *r = [r[0], r[1] - up, r[2], r[3] + up + down];
    }
    let top = b.bbox[1].min(row[1] - up);
    let bottom = (b.bbox[1] + b.bbox[3]).max(row[1] + row[3] + down);
    b.bbox = [b.bbox[0], top, b.bbox[2], bottom - top];
    b
}

/// 中央揃えの 1 行（論文・文書・ゲームの題名、著者名等）：原文の行が紙面（全段落の
/// 文字の範囲）の中央に位置し、左端が紙面の左端から明確に離れている。訳文を原文の
/// 中央へ揃え、左右へ同じ幅まで伸長可能な枠へ拡大（訳文の長短に関わらず中央を維持）。
/// 紙面の左端から始まる見出し・ラベルは開始位置へ準拠（対象外）。
fn center_titles(blocks: &mut [LensBlock], image_width: f32) {
    let shown = || blocks.iter().filter(|b| b.bbox[2] > 0.0 && !b.vertical);
    let page_left = shown().map(|b| b.bbox[0]).fold(f32::INFINITY, f32::min);
    let page_right = shown()
        .map(|b| b.bbox[0] + b.bbox[2])
        .fold(f32::NEG_INFINITY, f32::max);
    let page = page_right - page_left;
    if blocks.len() < 2 || page <= 0.0 {
        return;
    }
    let centre = page_left + page / 2.0;
    let titles: Vec<usize> = (0..blocks.len())
        .filter(|&i| {
            let b = &blocks[i];
            let [x, _, w, h] = b.bbox;
            b.lines.len() == 1
                && !b.vertical
                && !b.decorative
                && b.cell.is_none()
                && w <= page * 0.8
                // 中央：紙面の幅の 2 %（または文字の高さの半分）以内。
                && (x + w / 2.0 - centre).abs() <= (page * 0.02).max(h * 0.5)
                // 紙面の左端からの字下げ：文字 1 字分かつ紙面の幅の 1 割以上。
                && x - page_left >= h.max(page * 0.1)
        })
        .collect();
    for i in titles {
        let [x, y, w, h] = blocks[i].bbox;
        let margin = h * 0.3;
        // 同一の行の高さの範囲に重なる他の段落の手前まで。
        let (mut left, mut right) = (margin, image_width - margin);
        for (j, o) in blocks.iter().enumerate() {
            let [ox, oy, ow, oh] = o.bbox;
            if j == i || ow <= 0.0 || oy >= y + h || oy + oh <= y {
                continue;
            }
            if ox + ow <= x {
                left = left.max(ox + ow + margin);
            } else if ox >= x + w {
                right = right.min(ox - margin);
            }
        }
        let room = (x - left).min(right - (x + w)).clamp(0.0, w * 0.5);
        let b = &mut blocks[i];
        b.bbox = [x - room, y, w + room * 2.0, h];
        b.lines[0] = [
            b.lines[0][0] - room,
            b.lines[0][1],
            b.lines[0][2] + room * 2.0,
            b.lines[0][3],
        ];
        b.row_limits.clear();
        b.align = layout::Align::Center;
    }
}

/// ロゴ等の装飾文字の段落：1 行、読取りの信頼度 0.8 未満、かつ文字の高さが
/// 画面内の段落の行の高さの中央値の 2 倍以上。装飾書体の誤読（`PeKMoN`）を
/// 訳文で上書きすると判読性を損なうため、原文のまま表示。
fn decorative_blocks(blocks: &[layout::TextBlock], readings: &[Vec<OcrBox>]) -> Vec<bool> {
    let median = body_height(blocks);
    blocks
        .iter()
        .zip(readings)
        .map(|(b, r)| {
            let confidence = r.iter().map(|o| o.confidence).fold(1.0, f32::min);
            blocks.len() > 1
                && b.line_count == 1
                && !b.vertical
                && confidence < 0.8
                && b.line_height >= median * 2.0
        })
        .collect()
}

/// The OCR readings of each block: a reading belongs to the first block
/// one of whose rows (merged from the readings) holds its centre.
fn ocr_boxes_of(lines: &[OcrLine], blocks: &[layout::TextBlock]) -> Vec<Vec<OcrBox>> {
    let inside = |r: &layout::BBox, x: f32, y: f32| {
        x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]
    };
    let mut out = vec![Vec::new(); blocks.len()];
    for l in lines.iter().filter(|l| !l.text.trim().is_empty()) {
        let (x, y) = (l.bbox[0] + l.bbox[2] / 2.0, l.bbox[1] + l.bbox[3] / 2.0);
        let owner = blocks.iter().position(|b| {
            let rows = if b.lines.is_empty() {
                std::slice::from_ref(&b.bbox)
            } else {
                &b.lines[..]
            };
            rows.iter().any(|r| inside(r, x, y))
        });
        if let Some(i) = owner {
            out[i].push(OcrBox {
                bbox: l.bbox,
                confidence: l.confidence,
            });
        }
    }
    out
}

impl LensBlock {
    /// Whether this block still has to be sent to the translator.
    pub fn needs_request(&self) -> bool {
        !self.same_language && !self.from_cache
    }
}

impl CaptureFlowResult {
    /// True when [`Pipeline::analyze_capture`] found text that still has
    /// to go through [`Pipeline::translate_capture`].
    pub fn needs_translation(&self) -> bool {
        matches!(self.intent, Intent::Text)
            && !self.blocks.is_empty()
            && matches!(self.result.output, TaskOutput::Empty)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CaptureFlowRect {
    pub monitor_index: usize,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// Construct a built-in provider by id. Returns `None` for ids that are
/// not built in (plugins, typos, `builtin.heuristic`).
fn builtin_provider(
    id: &str,
    cfg: &serde_json::Value,
    sink: Option<&ChunkSink>,
    use_gpu: bool,
    opts: &Arc<TranslateOptions>,
) -> Option<ProviderHandle> {
    Some(match id {
        LOCAL_LLM_ID | LOCAL_ASSIST_ID => {
            let mut p = LlamaTranslator::new(id, cfg, use_gpu).with_options(opts.clone());
            if let Some(sink) = sink {
                p = p.with_chunk_sink(sink.clone());
            }
            Arc::new(p)
        }
        id if id.starts_with("ollama.") => {
            let mut p = OllamaTranslator::new(id, cfg).with_options(opts.clone());
            if let Some(sink) = sink {
                p = p.with_chunk_sink(sink.clone());
            }
            Arc::new(p)
        }
        "deepl" => Arc::new(DeepLTranslator::new(id, cfg)),
        "gemini" => Arc::new(GeminiProvider::new(id, cfg)),
        crate::providers::asr_local::LOCAL_ASR_ID => Arc::new(
            crate::providers::asr_local::LocalWhisperProvider::new(id, cfg, use_gpu),
        ),
        id if id.starts_with("whisper_cpp.") => Arc::new(WhisperCppProvider::new(id, cfg)),
        "ocrs" => Arc::new(OcrsProvider::new(id, cfg)),
        "ppocr" => {
            Arc::new(crate::providers::ocr_ppocr::PpOcrProvider::new(id, cfg).with_gpu(use_gpu))
        }
        #[cfg(windows)]
        "windows" => Arc::new(crate::providers::ocr_windows::WindowsOcrProvider::new(
            id, cfg,
        )),
        "rqrr" => Arc::new(RqrrProvider::new(id, cfg)),
        id if id.starts_with("browser.") => Arc::new(BrowserSearchProvider::new(id, cfg)),
        _ => return None,
    })
}

/// OCR chain shipped before PP-OCR existed. Config files are seeded with
/// the defaults on first run, so existing users still carry it; treat it
/// as the current default so they get multilingual OCR too.
const LEGACY_DEFAULT_OCR_CHAIN: [&str; 2] = ["ocrs", "paddle"];
const DEFAULT_OCR_CHAIN: [&str; 2] = ["ppocr", "ocrs"];

fn upgrade_ocr_chain(mut chain: TaskChain) -> TaskChain {
    if chain.chain == LEGACY_DEFAULT_OCR_CHAIN {
        chain.chain = DEFAULT_OCR_CHAIN.iter().map(|s| s.to_string()).collect();
    }
    // Windows: the OS's own OCR engine backs up PP-OCR before the
    // Latin-only ocrs, for configs still on the default chain.
    if cfg!(windows) && chain.chain == DEFAULT_OCR_CHAIN {
        chain.chain = ["ppocr", "windows", "ocrs"]
            .iter()
            .map(|s| s.to_string())
            .collect();
    }
    chain
}

/// Built-in llama.cpp provider running the translation model
/// (PLaMo 3 Translate by default).
pub const LOCAL_LLM_ID: &str = "llamacpp";
/// Intent classifier built into the pipeline (no provider object).
pub const BUILTIN_INTENT_ID: &str = "builtin.heuristic";
/// Built-in llama.cpp provider running the general model used for
/// explain / summarize (Gemma 4 by default).
pub const LOCAL_ASSIST_ID: &str = "llamacpp.assistant";

/// Before the built-in engine existed, LLM chains started with the
/// Ollama provider and fell back to cloud services. Config files seeded
/// with those defaults move to the fully local built-in engine (Ollama
/// and the cloud providers stay usable for anyone who lists them in a
/// chain of their own).
const LEGACY_LLM_CHAINS: [&[&str]; 2] = [
    &["ollama.gemma4", "deepl", "gemini"],
    &["ollama.gemma4", "gemini"],
];

fn upgrade_llm_chain(mut chain: TaskChain, local_id: &str) -> TaskChain {
    if LEGACY_LLM_CHAINS.iter().any(|c| chain.chain == *c) {
        chain.chain = vec![local_id.to_string()];
    }
    chain
}

/// The built-in translation model (file and provider config) when the
/// translate chain uses it.
fn local_llm(
    s: &crate::settings::schema::Settings,
) -> Option<(std::path::PathBuf, serde_json::Value)> {
    if !pick_chain(s, Capability::Translate)
        .chain
        .iter()
        .any(|id| id == LOCAL_LLM_ID)
    {
        return None;
    }
    let cfg = s
        .providers
        .configs
        .get(LOCAL_LLM_ID)
        .cloned()
        .unwrap_or_else(|| serde_json::Value::Object(Default::default()));
    let path = LlamaTranslator::new(LOCAL_LLM_ID, &cfg, s.performance.use_gpu_if_available)
        .model_path()
        .to_path_buf();
    Some((path, cfg))
}

/// One paragraph's translation and the engine that made it.
struct Answer {
    text: String,
    provider: String,
    via_cloud: bool,
}

/// Everything that shapes a translation under one settings snapshot. A
/// cached translation is used only while its fingerprint is unchanged,
/// so a new model, prompt or glossary term is never masked by old
/// output.
struct CacheStamp {
    engine: String,
    options: TranslateOptions,
    /// Digest of [`CaptureFlowResult::earlier`] as the translator sees
    /// it; empty for a capture that stands alone.
    context: String,
    /// Settings → storage.keep_translation_cache.
    persist: bool,
}

impl CacheStamp {
    /// Digest for translating `source` into `target`: the engine setup,
    /// the style and the glossary terms that occur in `source`. Editing
    /// a term therefore re-translates only the paragraphs that hold it.
    fn fingerprint(&self, source: &str, target: &str) -> String {
        let signature = self.options.signature_for(source, target);
        translation_cache::fingerprint(
            std::iter::once(self.engine.as_str()).chain(signature.iter().map(String::as_str)),
        )
    }
}

/// Digest of the translation engine setup: this build (prompts and
/// default models change between versions) and the translate chain with
/// the config of every engine in it. `plugins`: id and version of the
/// enabled plugins, for the engines that come from one.
fn engine_fingerprint(
    s: &crate::settings::schema::Settings,
    plugins: &[(String, String)],
) -> String {
    let chain = pick_chain(s, Capability::Translate).chain;
    let engines: Vec<String> = chain
        .iter()
        .flat_map(|id| {
            let config = s
                .providers
                .configs
                .get(id)
                .map(|cfg| cfg.to_string())
                .unwrap_or_default();
            // Chain ids of plugin engines are `plugin.<id>.<capability>`.
            // Plugin ids may hold dots, a capability does not: the id is
            // everything before the last one.
            let owner = id
                .strip_prefix("plugin.")
                .and_then(|rest| rest.rsplit_once('.'))
                .map(|(plugin, _)| plugin);
            let version = plugins
                .iter()
                .find(|(plugin, _)| owner == Some(plugin.as_str()))
                .map(|(_, version)| version.clone())
                .unwrap_or_default();
            [id.clone(), config, version]
        })
        .collect();
    translation_cache::fingerprint(
        std::iter::once(env!("CARGO_PKG_VERSION")).chain(engines.iter().map(String::as_str)),
    )
}

fn pick_chain(s: &crate::settings::schema::Settings, cap: Capability) -> TaskChain {
    match cap {
        Capability::Translate => upgrade_llm_chain(s.providers.translate.clone(), LOCAL_LLM_ID),
        Capability::Ocr => upgrade_ocr_chain(s.providers.ocr.clone()),
        Capability::Asr => s.providers.asr.clone(),
        Capability::Explain => upgrade_llm_chain(s.providers.explain.clone(), LOCAL_ASSIST_ID),
        Capability::Summarize => upgrade_llm_chain(s.providers.summarize.clone(), LOCAL_ASSIST_ID),
        Capability::ReverseImageSearch => s.providers.reverse_image_search.clone(),
        Capability::QrHandler => s.providers.qr_handler.clone(),
        Capability::IntentClassifier => s.providers.intent_classifier.clone(),
    }
}

#[cfg(test)]
pub fn upgrade_ocr_chain_for_test(chain: Vec<String>) -> Vec<String> {
    upgrade_ocr_chain(TaskChain {
        chain,
        ..TaskChain::default()
    })
    .chain
}

#[cfg(test)]
pub fn upgrade_llm_chain_for_test(chain: Vec<String>, local_id: &str) -> Vec<String> {
    upgrade_llm_chain(
        TaskChain {
            chain,
            ..TaskChain::default()
        },
        local_id,
    )
    .chain
}

/// Test-friendly alias for [`should_fallback`]. Kept minimal on purpose.
#[cfg(test)]
pub fn should_fallback_for_test(conds: &[FallbackCondition], e: &ProviderError) -> bool {
    should_fallback(conds, e)
}

/// Test-friendly alias for [`apply_stickiness`] that avoids building an
/// `RwLock`; tests pass an owned `HashMap` instead.
#[cfg(test)]
pub fn apply_stickiness_for_test(
    key: &str,
    map: &HashMap<String, (String, Instant)>,
    chain: &[String],
) -> Vec<String> {
    if let Some((preferred, deadline)) = map.get(key) {
        if Instant::now() < *deadline {
            let mut ordered = Vec::with_capacity(chain.len());
            ordered.push(preferred.clone());
            for id in chain {
                if id != preferred {
                    ordered.push(id.clone());
                }
            }
            return ordered;
        }
    }
    chain.to_vec()
}

fn should_fallback(conds: &[FallbackCondition], e: &ProviderError) -> bool {
    conds.iter().any(|c| {
        matches!(
            (c, e),
            (FallbackCondition::Timeout, ProviderError::Timeout(_))
                | (FallbackCondition::Error, ProviderError::Other(_))
                | (FallbackCondition::RateLimit, ProviderError::RateLimit)
                | (FallbackCondition::Offline, ProviderError::Offline)
                | (
                    FallbackCondition::UnsupportedLanguage,
                    ProviderError::UnsupportedLanguage(_, _)
                )
                | (
                    FallbackCondition::LowConfidence,
                    ProviderError::LowConfidence
                )
        )
    })
}

fn apply_stickiness(
    sticky: &RwLock<HashMap<String, (String, Instant)>>,
    cap: Capability,
    chain: &[String],
) -> Vec<String> {
    let key = format!("{cap:?}");
    let guard = sticky.read();
    if let Some((preferred, deadline)) = guard.get(&key) {
        if Instant::now() < *deadline {
            let mut ordered = Vec::with_capacity(chain.len());
            ordered.push(preferred.clone());
            for id in chain {
                if id != preferred {
                    ordered.push(id.clone());
                }
            }
            return ordered;
        }
    }
    chain.to_vec()
}

#[cfg(test)]
mod cache_stamp_tests {
    use super::*;

    #[test]
    fn a_plugin_update_changes_the_engine_fingerprint() {
        let mut s = crate::settings::schema::Settings::default();
        s.providers.translate.chain = vec!["plugin.acme.translate".into()];
        let at = |version: &str| engine_fingerprint(&s, &[("acme".into(), version.into())]);
        assert_ne!(at("1.0.0"), at("1.0.1"));
        assert_eq!(at("1.0.0"), at("1.0.0"));
        // A plugin that is not in the chain does not matter.
        let other = engine_fingerprint(
            &s,
            &[
                ("acme".into(), "1.0.0".into()),
                ("acme2".into(), "9".into()),
            ],
        );
        assert_eq!(other, at("1.0.0"));
    }

    #[test]
    fn a_plugin_whose_id_starts_with_another_id_has_its_own_version() {
        let mut s = crate::settings::schema::Settings::default();
        s.providers.translate.chain = vec!["plugin.com.acme.tool.extra.translate".into()];
        let at = |tool: &str, extra: &str| {
            engine_fingerprint(
                &s,
                &[
                    ("com.acme.tool".into(), tool.into()),
                    ("com.acme.tool.extra".into(), extra.into()),
                ],
            )
        };
        assert_ne!(at("1", "1"), at("1", "2"));
        assert_eq!(at("1", "1"), at("2", "1"));
    }
}

#[cfg(test)]
mod ocr_box_tests {
    use super::*;

    fn line(text: &str, bbox: [f32; 4], confidence: f32) -> OcrLine {
        OcrLine {
            text: text.into(),
            bbox,
            confidence,
        }
    }

    #[test]
    fn each_reading_goes_to_the_paragraph_that_holds_it() {
        // A heading apart from a paragraph of two rows, and a reading
        // beside the paragraph that makes a block of its own.
        let lines = vec![
            line("Heading", [10.0, 0.0, 200.0, 30.0], 0.99),
            line("The quick", [10.0, 60.0, 90.0, 20.0], 0.95),
            line("brown fox", [104.0, 60.0, 90.0, 20.0], 0.62),
            line("jumps over", [10.0, 84.0, 100.0, 20.0], 0.91),
            line("   ", [300.0, 300.0, 10.0, 10.0], 0.1),
        ];
        let blocks = layout::group_lines(&lines);
        let boxes = ocr_boxes_of(&lines, &blocks);
        assert_eq!(boxes.len(), blocks.len());
        let of = |text: &str| {
            let i = blocks.iter().position(|b| b.text.contains(text)).unwrap();
            boxes[i].iter().map(|o| o.confidence).collect::<Vec<_>>()
        };
        assert_eq!(of("Heading"), vec![0.99]);
        assert_eq!(of("quick"), vec![0.95, 0.91]);
        assert_eq!(of("brown"), vec![0.62]);
        // A reading without text makes no paragraph and no frame.
        assert_eq!(boxes.iter().map(Vec::len).sum::<usize>(), 4);
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;
    use crate::table_rules::{Rule, Rules};

    fn cell_block(bbox: [f32; 4], line_height: f32) -> LensBlock {
        LensBlock {
            ocr: Vec::new(),
            bbox,
            line_height,
            source: String::new(),
            translation: None,
            colors: None,
            same_language: false,
            from_cache: false,
            align: Default::default(),
            bold: false,
            lines: vec![],
            row_limits: vec![],
            erase: None,
            size_group: None,
            vertical: false,
            cell: Some(bbox),
            fills_cell: true,
            style: None,
            decorative: false,
        }
    }

    #[test]
    fn cells_of_a_column_and_a_row_share_one_size() {
        let mut blocks = vec![
            cell_block([0.0, 0.0, 100.0, 20.0], 14.0),
            cell_block([0.0, 22.0, 100.0, 20.0], 15.0),
            cell_block([102.0, 22.0, 80.0, 20.0], 16.0),
            // 見出しの大きな文字：別の組。
            cell_block([0.0, 44.0, 100.0, 40.0], 30.0),
            LensBlock {
                fills_cell: false,
                ..cell_block([300.0, 0.0, 100.0, 20.0], 14.0)
            },
        ];
        table_size_groups(&mut blocks);
        let g = blocks[0].size_group;
        assert!(g.is_some());
        assert!(blocks[1..3]
            .iter()
            .all(|b| b.size_group == g && b.line_height == 15.0));
        assert_eq!(blocks[3].size_group, None);
        assert_eq!(blocks[4].size_group, None);
    }

    #[test]
    fn only_the_single_block_of_a_cell_takes_the_cell() {
        let h = |pos: f32| Rule {
            pos,
            start: 0.0,
            end: 200.0,
            thick: 1.0,
        };
        let v = |pos: f32| Rule {
            pos,
            start: 0.0,
            end: 100.0,
            thick: 1.0,
        };
        let rules = Rules {
            horizontal: vec![h(0.0), h(50.0), h(100.0)],
            vertical: vec![v(0.0), v(200.0)],
        };
        let tb = |bbox: [f32; 4]| layout::TextBlock {
            text: "x".into(),
            bbox,
            line_height: 14.0,
            line_count: 1,
            align: Default::default(),
            lines: vec![bbox],
            size_group: None,
            vertical: false,
        };
        let cells = table_cells(
            &rules,
            &[
                tb([10.0, 10.0, 50.0, 14.0]),
                tb([10.0, 60.0, 50.0, 14.0]),
                tb([10.0, 80.0, 50.0, 14.0]),
            ],
        );
        assert_eq!(cells[0], Some(([1.5, 1.5, 197.0, 47.0], true)));
        // 2 段落のセル：セルは保持、セルの全体への拡張は対象外。
        assert_eq!(cells[1], Some(([1.5, 51.5, 197.0, 47.0], false)));
        assert_eq!(cells[2], Some(([1.5, 51.5, 197.0, 47.0], false)));
    }
}

#[cfg(test)]
mod decorative_tests {
    use super::*;

    fn row(text: &str, h: f32) -> layout::TextBlock {
        layout::TextBlock {
            text: text.into(),
            bbox: [0.0, 0.0, h * 4.0, h],
            line_height: h,
            line_count: 1,
            align: layout::Align::Left,
            lines: vec![[0.0, 0.0, h * 4.0, h]],
            size_group: None,
            vertical: false,
        }
    }

    fn read(confidence: f32) -> Vec<OcrBox> {
        vec![OcrBox {
            bbox: [0.0; 4],
            confidence,
        }]
    }

    #[test]
    fn a_large_misread_logo_keeps_its_source() {
        // ゲームのタイトル画面：ロゴ（誤読・大型）、題名（大型・正読）、本文。
        let blocks = [
            row("PeKMoN", 126.0),
            row("THE LAST FIRE RED", 86.0),
            row("PRESS START", 25.0),
            row("© 2021", 25.0),
        ];
        let readings = [read(0.66), read(0.96), read(1.0), read(0.98)];
        assert_eq!(
            decorative_blocks(&blocks, &readings),
            [true, false, false, false]
        );
        // 本文と同程度の大きさの誤読は対象外（訳文で上書き）。
        let small = [row("Setfings", 25.0), row("PRESS START", 25.0)];
        assert_eq!(
            decorative_blocks(&small, &[read(0.6), read(1.0)]),
            [false, false]
        );
    }
}

#[cfg(test)]
mod title_tests {
    use super::*;

    fn block(bbox: [f32; 4], on_picture: bool) -> LensBlock {
        LensBlock {
            bbox,
            cell: None,
            fills_cell: false,
            style: None,
            decorative: false,
            line_height: bbox[3],
            source: "x".into(),
            translation: None,
            colors: None,
            same_language: false,
            from_cache: false,
            align: layout::Align::Left,
            bold: false,
            lines: vec![bbox],
            row_limits: Vec::new(),
            erase: on_picture.then(|| erase::ErasePatch {
                rect: bbox.map(|v| v as i32),
                image: String::new(),
                foreground: [255, 255, 255],
                outline: true,
            }),
            size_group: None,
            vertical: false,
            ocr: Vec::new(),
        }
    }

    #[test]
    fn a_centred_title_is_centred_on_its_source() {
        // ゲームのタイトル画面：中央の題名、左右のラベル。紙面 30〜660、中央 345。
        let mut blocks = [
            block([145.0, 300.0, 400.0, 80.0], true),
            block([30.0, 470.0, 200.0, 25.0], false),
            block([500.0, 470.0, 160.0, 25.0], false),
        ];
        center_titles(&mut blocks, 700.0);
        let t = &blocks[0];
        assert_eq!(t.align, layout::Align::Center);
        // 左右の同じ幅（右の余地 700 − 24 − 545 = 131、左 145 − 24 = 121 の小さい側）
        // だけ拡大、中央は不変。
        assert_eq!(t.bbox, [24.0, 300.0, 642.0, 80.0]);
        assert_eq!(t.lines[0], t.bbox);
        assert_eq!(blocks[2].align, layout::Align::Left);
    }

    #[test]
    fn a_paper_title_on_a_plain_page_is_centred_too() {
        // 論文：中央の題名（無地の背景）、本文。
        let mut blocks = [
            block([200.0, 10.0, 300.0, 30.0], false),
            block([50.0, 60.0, 600.0, 14.0], false),
        ];
        center_titles(&mut blocks, 700.0);
        assert_eq!(blocks[0].align, layout::Align::Center);
        assert_eq!(blocks[1].align, layout::Align::Left);
    }

    #[test]
    fn a_heading_at_the_left_margin_keeps_its_start() {
        let mut blocks = [
            block([50.0, 10.0, 300.0, 30.0], false),
            block([50.0, 60.0, 600.0, 14.0], false),
        ];
        center_titles(&mut blocks, 700.0);
        assert_eq!(blocks[0].align, layout::Align::Left);
        assert_eq!(blocks[0].bbox, [50.0, 10.0, 300.0, 30.0]);
    }
}

#[cfg(test)]
mod grow_row_tests {
    use super::*;

    #[test]
    fn ink_below_the_row_box_grows_the_row_and_the_block() {
        let rows = [[10.0, 0.0, 200.0, 20.0], [10.0, 30.0, 180.0, 20.0]];
        let b = layout::TextBlock {
            text: "x".into(),
            bbox: [10.0, 0.0, 200.0, 50.0],
            line_height: 20.0,
            line_count: 2,
            align: layout::Align::Left,
            lines: rows.to_vec(),
            size_group: None,
            vertical: false,
        };
        let g = grow_row(&b, rows[1], 0.0, 6.0);
        assert_eq!(g.lines, vec![rows[0], [10.0, 30.0, 180.0, 26.0]]);
        assert_eq!(g.bbox, [10.0, 0.0, 200.0, 56.0]);
    }
}
