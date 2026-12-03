//! Tauri command handlers exposed to the Svelte frontend.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::tr;
use crate::{
    app::AppState,
    capture::{self, CaptureRect},
    clipboard, hotkey, intent,
    lens::{self, geometry::LensInsets, LensDescriptor},
    lens_fit, lens_text,
    pipeline::{CaptureFlowResult, TaskResult, LOCAL_ASSIST_ID, LOCAL_LLM_ID},
    plugins::PluginDescriptor,
    providers::{
        asr_local::LOCAL_ASR_ID, llm_models, model_store, ocr_ocrs, whisper_models, Capability,
        TaskInput,
    },
    region_watcher::ReadMode,
    settings::schema::Settings,
    user_error,
};

// Individual Tauri commands. App wiring registers them via
// `tauri::generate_handler![...]`; keep that list in sync when adding a
// new command below.

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    Ok((*state.settings.snapshot()).clone())
}

#[tauri::command]
pub async fn set_settings(
    new: Settings,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.settings.save(new).map_err(|e| e.to_string())?;
    state.pipeline.rebuild_providers();
    // Hotkey bindings might have changed; re-register atomically.
    hotkey::reapply(&app).map_err(|e| e.to_string())?;
    // Windows learn about the change from the settings subscriber in app.rs
    // (moonlens://settings-changed).
    Ok(())
}

/// The bundled defaults (what "初期値に復元" restores).
#[tauri::command]
pub async fn get_default_settings() -> Result<Settings, String> {
    Ok(crate::settings::store::defaults())
}

#[tauri::command]
pub async fn get_settings_schema() -> Result<serde_json::Value, String> {
    Ok(crate::settings::SettingsStore::json_schema())
}

#[tauri::command]
pub async fn list_plugins(state: State<'_, AppState>) -> Result<Vec<PluginDescriptor>, String> {
    Ok(state.plugins.list())
}

#[tauri::command]
pub async fn set_plugin_enabled(
    id: String,
    enabled: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state
        .plugins
        .set_enabled(&id, enabled)
        .map_err(|e| e.to_string())?;
    state.pipeline.rebuild_providers();
    Ok(())
}

#[derive(Deserialize)]
pub struct TranslateArgs {
    pub text: String,
    pub source_language: String,
    pub target_language: String,
    /// Earlier `(source, translation)` pairs of the same document (the
    /// text translation page sends the lines already translated), read
    /// by translators that take [`crate::providers::TranslateContext`].
    #[serde(default)]
    pub history: Vec<(String, String)>,
}

#[tauri::command]
pub async fn run_translate(
    args: TranslateArgs,
    state: State<'_, AppState>,
) -> Result<TaskResult, String> {
    state
        .pipeline
        .run(
            Capability::Translate,
            TaskInput::Translate {
                text: args.text,
                source_language: args.source_language,
                target_language: args.target_language,
                context: translate_context(args.history),
            },
        )
        .await
        .map_err(|e| user_error::provider(&e, Capability::Translate))
}

/// History for one request, cut to the same budget the capture flow uses
/// so a long document cannot overflow the model's context window.
fn translate_context(mut history: Vec<(String, String)>) -> crate::providers::TranslateContext {
    crate::translate_plan::trim_history(&mut history, crate::translate_plan::HISTORY);
    crate::providers::TranslateContext {
        history,
        reference: None,
        app: None,
    }
}

#[derive(Deserialize)]
pub struct RecordTranslationArgs {
    pub source_text: String,
    pub result_text: String,
    pub provider: Option<String>,
    /// `TaskResult.used_model` of the translation.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub via_cloud: bool,
    /// Time the translation took, as the page measured it.
    #[serde(default)]
    pub translate_ms: Option<u64>,
}

/// Save one text-translation page result to history (honours the
/// keep-history switch and retention settings).
#[tauri::command]
pub async fn record_translation(
    args: RecordTranslationArgs,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let source = args.source_text.trim();
    let result = args.result_text.trim();
    if source.is_empty() || result.is_empty() {
        return Ok(());
    }
    state.pipeline.record_history(
        crate::pipeline::history_kind::TEXT,
        Some(source),
        Some(result),
        args.provider.as_deref(),
        args.model.as_deref(),
        args.via_cloud,
        Some(&crate::step_timing::StepTiming {
            translate_ms: args.translate_ms,
            ..Default::default()
        }),
    );
    Ok(())
}

#[tauri::command]
pub async fn run_ocr(
    image_png: Vec<u8>,
    languages: Vec<String>,
    state: State<'_, AppState>,
) -> Result<TaskResult, String> {
    state
        .pipeline
        .run(
            Capability::Ocr,
            TaskInput::Ocr {
                image_png,
                languages,
            },
        )
        .await
        .map_err(|e| user_error::provider(&e, Capability::Ocr))
}

#[tauri::command]
pub async fn run_intent(image_png: Vec<u8>) -> Result<String, String> {
    let img = image::load_from_memory(&image_png).map_err(|e| e.to_string())?;
    Ok(format!("{:?}", intent::classify(&img)))
}

#[tauri::command]
pub async fn run_qr(image_png: Vec<u8>, state: State<'_, AppState>) -> Result<TaskResult, String> {
    state
        .pipeline
        .run(
            Capability::QrHandler,
            TaskInput::IntentClassifier { image_png },
        )
        .await
        .map_err(|e| e.to_string())
}

#[derive(Deserialize)]
pub struct ExplainArgs {
    pub prompt: String,
    pub image_png: Option<Vec<u8>>,
}

#[tauri::command]
pub async fn run_explain(
    args: ExplainArgs,
    state: State<'_, AppState>,
) -> Result<TaskResult, String> {
    state
        .pipeline
        .run(
            Capability::Explain,
            TaskInput::Explain {
                prompt: args.prompt,
                image_png: args.image_png,
            },
        )
        .await
        .map_err(|e| user_error::provider(&e, Capability::Explain))
}

#[tauri::command]
pub async fn run_reverse_image_search(
    image_url: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<TaskResult, String> {
    let result = state
        .pipeline
        .run(
            Capability::ReverseImageSearch,
            TaskInput::ReverseImageSearch { image_url },
        )
        .await
        .map_err(|e| e.to_string())?;
    // The provider returns the URL that should be visited — actually
    // open it in the default browser so the user sees results instead
    // of just a raw string.
    if let crate::providers::TaskOutput::OpenedExternalUrl(url) = &result.output {
        tauri_plugin_opener::OpenerExt::opener(&app)
            .open_url(url, None::<&str>)
            .map_err(|e| e.to_string())?;
    }
    Ok(result)
}

#[derive(Deserialize, Clone)]
pub struct RegionArgs {
    pub monitor_index: usize,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Serialize)]
pub struct CapturedRegion {
    pub image_png: Vec<u8>,
}

#[tauri::command]
pub async fn capture_region_cmd(
    args: RegionArgs,
    _app: AppHandle,
) -> Result<CapturedRegion, String> {
    let img = tokio::task::spawn_blocking(move || {
        capture::capture_rect(CaptureRect {
            monitor_index: args.monitor_index,
            x: args.x,
            y: args.y,
            w: args.w,
            h: args.h,
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let image_png = capture::png_bytes(&img).map_err(|e| e.to_string())?;
    Ok(CapturedRegion { image_png })
}

/// Events of one "translate an image file" run, sent to the window that
/// asked (`moonlens://image-analysis` / `moonlens://image-progress`).
/// `run` echoes the caller's id so a page can drop events of a run it
/// has abandoned.
#[derive(serde::Serialize, Clone)]
struct ImageRunEvent<T: serde::Serialize> {
    run: u32,
    #[serde(flatten)]
    payload: T,
}

/// Translate an image file (PNG / JPEG / WebP) the user opened, pasted
/// or dropped on the image translation page. The raw file bytes are the
/// request body; headers carry `run` (caller's id, echoed in events)
/// and optionally `target` (target language, default: settings).
///
/// Emits the positioned, untranslated blocks right after OCR and a
/// progress event before each translation request,
/// then returns the final bundle. Nothing is copied to the clipboard.
#[tauri::command]
pub async fn translate_image(
    request: tauri::ipc::Request<'_>,
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<CaptureFlowResult, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err(user_error::coded("error", tr!("ipc:no_image_data")));
    };
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let run: u32 = header("run").and_then(|v| v.parse().ok()).unwrap_or(0);
    let target = header("target")
        .unwrap_or_else(|| state.settings.snapshot().subtitle.target_language.clone());
    if bytes.len() > capture::MAX_IMAGE_FILE_BYTES {
        return Err(user_error::coded("error", image_too_large()));
    }
    let bytes = bytes.clone();
    let png = tokio::task::spawn_blocking(move || capture::image_file_png(&bytes))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| user_error::coded("error", tr!("ipc:could_not_read_the_image_png_jpeg")))?;
    let bundle = state
        .pipeline
        .analyze_capture(png)
        .await
        .map_err(|e| user_error::provider(&e, Capability::Ocr))?;
    // ファイルの画像：パス・翻訳結果を履歴へ保存（履歴からの再表示用）
    let file = header("path").and_then(|v| crate::history_file::decode_header(&v));
    let turn: i64 = header("turn").and_then(|v| v.parse().ok()).unwrap_or(0);
    let kind = match file {
        Some(_) => crate::pipeline::history_kind::UNRECORDED,
        None => crate::pipeline::history_kind::IMAGE,
    };
    let result = translate_streamed(&webview, &state, bundle, run, &target, kind).await?;
    if let Some(path) = file {
        record_image_file(&state, &path, turn, &result);
    }
    Ok(result)
}

/// ファイルの画像の翻訳結果を履歴へ記録（パス・ページの結果を含む）。原文なしは省略。
fn record_image_file(state: &AppState, path: &str, turn: i64, result: &CaptureFlowResult) {
    let Some((source, translated)) = crate::history_file::image_texts(result) else {
        return;
    };
    let id = state.pipeline.record_history_of(
        crate::pipeline::history_kind::IMAGE,
        Some(&source),
        Some(&translated),
        Some(&result.result.used_provider),
        result.result.used_model.as_deref(),
        result.result.via_cloud,
        Some(path),
        Some(&result.timing),
    );
    if let Some(id) = id {
        crate::history_file::keep_page(
            &state.storage,
            id,
            std::path::Path::new(path),
            0,
            turn,
            result,
            state.read_stamps.of(path).as_deref(),
        );
    }
}

/// ファイル翻訳の画像・文書ページの翻訳：配置済みの未翻訳ブロックの通知、
/// 各翻訳要求の直前の進行通知、最終結果の返却。
async fn translate_streamed(
    webview: &tauri::Webview,
    state: &AppState,
    mut bundle: CaptureFlowResult,
    run: u32,
    target: &str,
    kind: &str,
) -> Result<CaptureFlowResult, String> {
    if bundle.needs_translation() {
        let label = webview.label().to_string();
        state.pipeline.prepare_translation(&mut bundle, target);
        webview
            .emit_to(
                label.as_str(),
                "moonlens://image-analysis",
                ImageRunEvent {
                    run,
                    payload: &bundle,
                },
            )
            .ok();
        let emitter = webview.clone();
        let progress = move |p: &crate::pipeline::TranslationProgress| {
            emitter
                .emit_to(
                    label.as_str(),
                    "moonlens://image-progress",
                    ImageRunEvent { run, payload: p },
                )
                .ok();
        };
        state
            .pipeline
            .translate_capture_as(&mut bundle, target, Some(&progress), kind)
            .await
            .map_err(|e| user_error::provider(&e, Capability::Translate))?;
    }
    Ok(bundle)
}

/// ファイル翻訳の PDF の 1 ページを翻訳。本文の書式は
/// [`crate::document_page::parse_request`]（画面側で描画したページ画像と
/// テキスト層の行）。テキスト層の行が有る場合は OCR を省略し、その行を配置。
/// 行が無い（スキャン画像等）場合は画像翻訳と同一の OCR。
/// ヘッダー・通知は [`translate_image`] と同一。
#[tauri::command]
pub async fn translate_document_page(
    request: tauri::ipc::Request<'_>,
    webview: tauri::Webview,
    state: State<'_, AppState>,
) -> Result<CaptureFlowResult, String> {
    let tauri::ipc::InvokeBody::Raw(raw) = request.body() else {
        return Err(user_error::coded("error", tr!("ipc:no_image_data")));
    };
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let run: u32 = header("run").and_then(|v| v.parse().ok()).unwrap_or(0);
    let target = header("target")
        .unwrap_or_else(|| state.settings.snapshot().subtitle.target_language.clone());
    let page = crate::document_page::parse_request(raw)
        .map_err(|_| user_error::coded("error", tr!("ipc:no_image_data")))?;
    if page.image.len() > capture::MAX_IMAGE_FILE_BYTES {
        return Err(user_error::coded("error", image_too_large()));
    }
    let image = page.image.to_vec();
    let meta = page.meta;
    let (png, img) = tokio::task::spawn_blocking(move || {
        let png = capture::image_file_png(&image)?;
        let img = image::load_from_memory(&png)?;
        anyhow::Ok((png, img))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|_| user_error::coded("error", tr!("file:could_not_read_the_pdf_page")))?;
    let rgba = img.to_rgba8();
    let rules = crate::table_rules::Rules::of_pixels(rgba.width(), rgba.height(), rgba.as_raw(), 4);
    let lines = crate::document_page::ocr_lines(&meta.lines, img.width(), img.height(), &rules);
    let mut bundle = if lines.is_empty() {
        state
            .pipeline
            .analyze_capture(png)
            .await
            .map_err(|e| user_error::provider(&e, Capability::Ocr))?
    } else {
        state.pipeline.analyze_known_lines(&img, &lines)
    };
    bundle.earlier = meta.earlier;
    // 文書のページ：ファイル単位の履歴へ記録（ページ単位の画像の履歴は省略）
    let kind = match meta.document {
        Some(_) => crate::pipeline::history_kind::UNRECORDED,
        None => crate::pipeline::history_kind::IMAGE,
    };
    let result = translate_streamed(&webview, &state, bundle, run, &target, kind).await?;
    if let Some(doc) = meta.document {
        state.documents.record(
            &state.storage,
            &state.settings.snapshot().storage,
            &doc,
            &target,
            &result,
            state.read_stamps.of(&doc.path).as_deref(),
        );
    }
    Ok(result)
}

/// ファイル翻訳の PDF ファイルの内容（画面側で解析・描画）。
#[tauri::command]
pub async fn read_pdf_file(
    path: String,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let p = std::path::PathBuf::from(&path);
    if !is_pdf_path(&p) {
        return Err(user_error::coded("error", tr!("file:not_a_pdf_file")));
    }
    let len = std::fs::metadata(&p)
        .map_err(|e| user_error::coded("error", tr!("ipc:could_not_read_the_file_e", e = e)))?
        .len();
    if len as usize > crate::document_page::MAX_PDF_FILE_BYTES {
        return Err(user_error::coded(
            "error",
            tr!("file:pdf_too_large_limit_200_mb"),
        ));
    }
    state.read_stamps.remember(&path);
    let bytes = tokio::fs::read(&p)
        .await
        .map_err(|e| user_error::coded("error", tr!("ipc:could_not_read_the_file_e", e = e)))?;
    Ok(tauri::ipc::Response::new(bytes))
}

fn is_pdf_path(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Raw bytes of an image file dropped on the image translation page
/// (the webview gets only its path). Limited to image extensions and
/// [`capture::MAX_IMAGE_FILE_BYTES`].
#[tauri::command]
pub async fn read_image_file(
    path: String,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let p = std::path::PathBuf::from(&path);
    if !is_image_path(&p) {
        return Err(user_error::coded(
            "error",
            tr!("common:unsupported_format_png_jpeg_and_webp_only"),
        ));
    }
    let len = std::fs::metadata(&p)
        .map_err(|e| user_error::coded("error", tr!("ipc:could_not_read_the_file_e", e = e)))?
        .len();
    if len as usize > capture::MAX_IMAGE_FILE_BYTES {
        return Err(user_error::coded("error", image_too_large()));
    }
    state.read_stamps.remember(&path);
    let bytes = tokio::fs::read(&p)
        .await
        .map_err(|e| user_error::coded("error", tr!("ipc:could_not_read_the_file_e", e = e)))?;
    Ok(tauri::ipc::Response::new(bytes))
}

fn is_image_path(p: &std::path::Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp"
            )
        })
        .unwrap_or(false)
}

#[derive(serde::Serialize, Clone)]
pub struct ModelProgress {
    pub filename: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    /// 0.0..=1.0 when the server advertised Content-Length, else null.
    /// Pre-computed so the UI does not have to guard against division
    /// by zero in a template.
    pub fraction: Option<f32>,
}

/// Reports download progress as `moonlens://ocr-model-progress`.
fn ocr_progress(app: &AppHandle) -> Box<ocr_ocrs::ProgressCb> {
    let app_for_cb = app.clone();
    Box::new(move |filename, downloaded, total| {
        let fraction = total.and_then(|t| {
            if t == 0 {
                None
            } else {
                Some((downloaded as f32 / t as f32).clamp(0.0, 1.0))
            }
        });
        let payload = ModelProgress {
            filename: filename.to_string(),
            downloaded,
            total,
            fraction,
        };
        let _ = app_for_cb.emit("moonlens://ocr-model-progress", payload);
    })
}

/// Hold off a move of the models folder while a download writes into it.
fn begin_download() -> Result<crate::providers::model_store::DownloadGuard, String> {
    crate::providers::model_store::begin_download().ok_or_else(|| tr!("models-dir:moving"))
}

#[tauri::command]
pub async fn install_ocr_models(app: AppHandle) -> Result<String, String> {
    let _writing = begin_download()?;
    let dir = ocr_ocrs::default_models_dir().ok_or("no data dir")?;
    let cb = ocr_progress(&app);
    // PP-OCR (Japanese / Chinese / English) first: it is the default
    // OCR engine; ocrs stays as the Latin-only fallback.
    #[cfg(feature = "ocrs-engine")]
    crate::providers::ocr_ppocr::install_models_with_progress(&dir, Some(&*cb))
        .await
        .map_err(|e| user_error::download(&e))?;
    ocr_ocrs::install_models_with_progress(&dir, Some(&*cb))
        .await
        .map_err(|e| user_error::download(&e))?;
    // Last: OCR already works without the faster runtime, so a failure
    // here leaves a working install that reports what is missing.
    #[cfg(feature = "ocr-onnx")]
    crate::providers::ocr_onnx::install(&dir, Some(&*cb))
        .await
        .map_err(|e| user_error::download(&e))?;
    Ok(dir.display().to_string())
}

/// Whether the OCR models are on disk, for the setup / settings screens.
#[derive(serde::Serialize)]
pub struct OcrModelsStatus {
    /// PP-OCR (Japanese / Chinese / English), the default engine.
    pub ppocr: bool,
    /// The PP-OCR models are the generation this version installs
    /// (false: an earlier version's, which read less well).
    pub current: bool,
    /// ocrs (Latin only), the fallback engine.
    pub ocrs: bool,
    /// The faster runtime for PP-OCR (ONNX Runtime) is installed, or
    /// this platform has none to install.
    pub fast: bool,
    pub dir: String,
}

#[tauri::command]
pub async fn ocr_models_status() -> Result<OcrModelsStatus, String> {
    let dir = ocr_ocrs::default_models_dir().ok_or("no data dir")?;
    Ok(OcrModelsStatus {
        ppocr: crate::providers::ocr_ppocr::models_installed(&dir),
        current: crate::providers::ocr_ppocr::models_current(&dir),
        ocrs: ocr_ocrs::model_paths(&dir).is_some(),
        fast: !crate::providers::ocr_onnx::supported()
            || crate::providers::ocr_onnx::installed(&dir),
        dir: dir.display().to_string(),
    })
}

/// A writing system with a recognition model of its own
/// (`providers::ocr_scripts`), for the model settings.
#[derive(serde::Serialize)]
pub struct OcrScriptStatus {
    pub id: &'static str,
    /// Download size in bytes.
    pub size: u64,
    pub installed: bool,
}

#[tauri::command]
pub async fn ocr_scripts_status() -> Result<Vec<OcrScriptStatus>, String> {
    use crate::providers::ocr_scripts;
    let dir = ocr_ocrs::default_models_dir().ok_or("no data dir")?;
    Ok(ocr_scripts::SCRIPTS
        .iter()
        .map(|s| OcrScriptStatus {
            id: s.id,
            size: s.bytes,
            installed: s.model.present(&dir),
        })
        .collect())
}

/// Download the recognition model of one script. Progress arrives as
/// `moonlens://ocr-model-progress` with the model's file name.
#[tauri::command]
pub async fn install_ocr_script(app: AppHandle, id: String) -> Result<(), String> {
    use crate::providers::ocr_scripts;
    let _writing = begin_download()?;
    let dir = ocr_ocrs::default_models_dir().ok_or("no data dir")?;
    let script = ocr_scripts::by_id(&id).ok_or_else(|| format!("unknown script {id}"))?;
    let cb = ocr_progress(&app);
    script
        .model
        .install(&dir, Some(&*cb))
        .await
        .map_err(|e| user_error::download(&e))
}

#[tauri::command]
pub async fn delete_ocr_script(id: String) -> Result<(), String> {
    use crate::providers::ocr_scripts;
    let dir = ocr_ocrs::default_models_dir().ok_or("no data dir")?;
    let script = ocr_scripts::by_id(&id).ok_or_else(|| format!("unknown script {id}"))?;
    ocr_scripts::remove(&dir, script).map_err(|e| e.to_string())
}

/// Local LLM models the app can download, with install state, plus the
/// one currently selected for the built-in engine.
#[derive(serde::Serialize)]
pub struct LlmModels {
    /// Model used for translation.
    pub selected: String,
    /// Model used for explain / summarize.
    pub assistant: String,
    pub dir: String,
    pub models: Vec<llm_models::ModelStatus>,
    /// Licence ids the user already accepted (see `CatalogModel::consent`).
    pub accepted_licenses: Vec<String>,
}

fn llm_dir() -> Result<PathBuf, String> {
    llm_models::default_models_dir().ok_or_else(|| "no data dir".to_string())
}

fn selected_llm(settings: &Settings, provider_id: &str) -> String {
    settings
        .providers
        .configs
        .get(provider_id)
        .and_then(|c| c.get("model"))
        .and_then(|v| v.as_str())
        .filter(|id| llm_models::find(id).is_some())
        .unwrap_or(crate::providers::translate_llama::default_model_for(
            provider_id,
        ))
        .to_string()
}

#[tauri::command]
pub async fn list_llm_models(state: State<'_, AppState>) -> Result<LlmModels, String> {
    let dir = llm_dir()?;
    let s = state.settings.snapshot();
    Ok(LlmModels {
        selected: selected_llm(&s, LOCAL_LLM_ID),
        assistant: selected_llm(&s, LOCAL_ASSIST_ID),
        dir: dir.display().to_string(),
        models: llm_models::status(&dir),
        accepted_licenses: s.onboarding.accepted_licenses.clone(),
    })
}

/// Record that the user accepted licence `id` (a `CatalogModel::consent`
/// id). Idempotent; persisted so the prompt never repeats.
#[tauri::command]
pub async fn accept_license(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let mut s = (*state.settings.snapshot()).clone();
    if llm_models::accept_license(&mut s.onboarding.accepted_licenses, &id)? {
        state.settings.save(s).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Store the share of the left side of file translation for one file
/// kind (dragging the border). Only that value changes, so a concurrent
/// edit of other settings is never overwritten.
#[tauri::command]
pub async fn set_file_split(
    kind: crate::settings::schema::FileSplitKind,
    ratio: f32,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut s = (*state.settings.snapshot()).clone();
    if s.appearance.file_split.set(kind, ratio) {
        state.settings.save(s).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(serde::Serialize, Clone)]
pub struct LlmProgress {
    pub id: String,
    pub downloaded: u64,
    pub total: u64,
    pub fraction: f32,
}

/// Download (or resume) a catalog model. Progress is emitted as
/// `moonlens://llm-model-progress`. Loads it in the background when it
/// is the selected model.
#[tauri::command]
pub async fn install_llm_model(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    if let Some(m) = llm_models::find(&id) {
        let accepted = state
            .settings
            .snapshot()
            .onboarding
            .accepted_licenses
            .clone();
        if llm_models::require_consent(m, &accepted).is_err() {
            return Err(user_error::coded(
                "license_consent",
                crate::tr!("ipc:you_need_to_agree_to_the_licence"),
            ));
        }
    }
    let dir = llm_dir()?;
    let app_for_cb = app.clone();
    let cb: Box<llm_models::ProgressCb> = Box::new(move |id, downloaded, total| {
        let fraction = if total == 0 {
            0.0
        } else {
            (downloaded as f32 / total as f32).clamp(0.0, 1.0)
        };
        let _ = app_for_cb.emit(
            "moonlens://llm-model-progress",
            LlmProgress {
                id: id.to_string(),
                downloaded,
                total,
                fraction,
            },
        );
    });
    if let Some(m) = llm_models::find(&id) {
        let need = llm_models::bytes_still_needed(&dir, m);
        if let Some(free) = llm_models::free_space(&dir) {
            // Keep a margin so the download does not fill the disk to
            // the last byte.
            if free < need + llm_models::FREE_SPACE_MARGIN {
                return Err(user_error::coded(
                    "disk_full",
                    not_enough_space(need + llm_models::FREE_SPACE_MARGIN, free),
                ));
            }
        }
    }
    let path = llm_models::install(&dir, &id, Some(&*cb))
        .await
        .map_err(|e| {
            if e.to_string() == "cancelled" {
                "cancelled".to_string()
            } else {
                user_error::download(&e)
            }
        })?;
    if selected_llm(&state.settings.snapshot(), LOCAL_LLM_ID) == id {
        state.pipeline.preload_local_llm();
    }
    Ok(path.display().to_string())
}

#[tauri::command]
pub async fn cancel_llm_download(id: String) -> Result<bool, String> {
    Ok(llm_models::cancel(&id))
}

#[tauri::command]
pub async fn delete_llm_model(id: String) -> Result<(), String> {
    let dir = llm_dir()?;
    tokio::task::spawn_blocking(move || llm_models::remove(&dir, &id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Use catalog model `id` for `role` ("translate", the default, or
/// "assistant" for explain / summarize). Persisted to config.toml.
#[tauri::command]
pub async fn select_llm_model(
    id: String,
    role: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let m = llm_models::find(&id).ok_or_else(|| format!("unknown model {id}"))?;
    let provider_id = match role.as_deref() {
        None | Some("translate") => LOCAL_LLM_ID,
        Some("assistant") => {
            if !m.style.is_general() {
                return Err(format!("{} can only translate", m.label));
            }
            LOCAL_ASSIST_ID
        }
        Some(other) => return Err(format!("unknown role {other}")),
    };
    let mut next = (*state.settings.snapshot()).clone();
    let cfg = next
        .providers
        .configs
        .entry(provider_id.to_string())
        .or_insert_with(|| serde_json::json!({}));
    if !cfg.is_object() {
        *cfg = serde_json::json!({});
    }
    cfg["model"] = serde_json::Value::String(id);
    if let Some(o) = cfg.as_object_mut() {
        // A catalog choice replaces a hand-set custom file.
        o.remove("model_path");
    }
    state.settings.save(next).map_err(|e| e.to_string())?;
    state.pipeline.rebuild_providers();
    state.pipeline.preload_local_llm();
    Ok(())
}

/// Speech recognition models for live subtitles, with install state,
/// plus the one the built-in engine uses.
#[derive(serde::Serialize)]
pub struct AsrModels {
    pub selected: String,
    pub dir: String,
    pub models: Vec<whisper_models::AsrModelStatus>,
}

fn asr_dir() -> Result<PathBuf, String> {
    whisper_models::default_models_dir().ok_or_else(|| "no data dir".to_string())
}

fn asr_config(settings: &Settings) -> serde_json::Value {
    settings
        .providers
        .configs
        .get(LOCAL_ASR_ID)
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}))
}

#[tauri::command]
pub async fn list_asr_models(state: State<'_, AppState>) -> Result<AsrModels, String> {
    let dir = asr_dir()?;
    let s = state.settings.snapshot();
    Ok(AsrModels {
        selected: whisper_models::selected(&asr_config(&s)).id.to_string(),
        dir: dir.display().to_string(),
        models: whisper_models::status(&dir),
    })
}

/// Download (or resume) a speech model. Progress is emitted as
/// `moonlens://asr-model-progress`.
#[tauri::command]
pub async fn install_asr_model(id: String, app: AppHandle) -> Result<String, String> {
    let dir = asr_dir()?;
    let m = whisper_models::find(&id).ok_or_else(|| format!("unknown model {id}"))?;
    let need = model_store::bytes_still_needed(&dir, &m.pinned());
    if let Some(free) = model_store::free_space(&dir) {
        if free < need + model_store::FREE_SPACE_MARGIN {
            return Err(user_error::coded(
                "disk_full",
                not_enough_space(need + model_store::FREE_SPACE_MARGIN, free),
            ));
        }
    }
    let cb: Box<model_store::ProgressCb> = Box::new(move |id, downloaded, total| {
        let fraction = if total == 0 {
            0.0
        } else {
            (downloaded as f32 / total as f32).clamp(0.0, 1.0)
        };
        let _ = app.emit(
            "moonlens://asr-model-progress",
            LlmProgress {
                id: id.to_string(),
                downloaded,
                total,
                fraction,
            },
        );
    });
    let path = whisper_models::install(&dir, &id, Some(&*cb))
        .await
        .map_err(|e| {
            if e.to_string() == "cancelled" {
                "cancelled".to_string()
            } else {
                user_error::download(&e)
            }
        })?;
    Ok(path.display().to_string())
}

#[tauri::command]
pub async fn cancel_asr_download(id: String) -> Result<bool, String> {
    Ok(model_store::cancel(&id))
}

#[tauri::command]
pub async fn delete_asr_model(id: String) -> Result<(), String> {
    let dir = asr_dir()?;
    tokio::task::spawn_blocking(move || whisper_models::remove(&dir, &id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Use speech model `id` for live subtitles. Persisted to config.toml;
/// takes effect from the next chunk.
#[tauri::command]
pub async fn select_asr_model(id: String, state: State<'_, AppState>) -> Result<(), String> {
    whisper_models::find(&id).ok_or_else(|| format!("unknown model {id}"))?;
    let mut next = (*state.settings.snapshot()).clone();
    let cfg = next
        .providers
        .configs
        .entry(LOCAL_ASR_ID.to_string())
        .or_insert_with(|| serde_json::json!({}));
    if !cfg.is_object() {
        *cfg = serde_json::json!({});
    }
    cfg["model"] = serde_json::Value::String(id);
    state.settings.save(next).map_err(|e| e.to_string())?;
    state.pipeline.rebuild_providers();
    Ok(())
}

/// The phrase-alignment model (optional download), for the settings.
#[derive(serde::Serialize)]
pub struct AlignModelStatus {
    pub id: &'static str,
    pub label: &'static str,
    pub size: u64,
    pub license: &'static str,
    pub license_url: &'static str,
    /// Whether this build and platform can run it.
    pub supported: bool,
    pub installed: bool,
    pub downloading: bool,
    pub partial_bytes: u64,
}

/// Windows drop their cached alignments when the model comes or goes.
const ALIGN_MODEL_EVENT: &str = "moonlens://align-model";

fn models_dir() -> Result<PathBuf, String> {
    ocr_ocrs::default_models_dir().ok_or_else(|| "no data dir".to_string())
}

#[tauri::command]
pub async fn align_model_status() -> Result<AlignModelStatus, String> {
    use crate::align::{self, model};
    let dir = models_dir()?;
    Ok(AlignModelStatus {
        id: model::ID,
        label: model::LABEL,
        size: model::total_size(),
        license: model::LICENSE,
        license_url: model::LICENSE_URL,
        supported: align::supported(),
        installed: model::installed(&dir) && crate::providers::ocr_onnx::installed(&dir),
        downloading: ALIGN_INSTALL.running.load(Ordering::SeqCst)
            || model_store::is_downloading(model::ID),
        partial_bytes: model::partial_bytes(&dir),
    })
}

/// Download (or resume) the phrase-alignment model, plus ONNX Runtime
/// when it is missing. Progress: `moonlens://align-model-progress`.
/// `moonlens://align-model` follows on every outcome (done, failed,
/// cancelled), so a settings view mounted mid-download can refresh.
#[tauri::command]
pub async fn install_align_model(app: AppHandle) -> Result<(), String> {
    if ALIGN_INSTALL.running.swap(true, Ordering::SeqCst) {
        return Err("already downloading".to_string());
    }
    ALIGN_INSTALL.cancelled.store(false, Ordering::SeqCst);
    let result = install_align_files(&app).await;
    ALIGN_INSTALL.running.store(false, Ordering::SeqCst);
    let _ = app.emit(ALIGN_MODEL_EVENT, ());
    result
}

/// The whole installation (ONNX Runtime + model files): running, and a
/// cancel request that holds across its stages.
struct AlignInstall {
    running: AtomicBool,
    cancelled: AtomicBool,
}

static ALIGN_INSTALL: AlignInstall = AlignInstall {
    running: AtomicBool::new(false),
    cancelled: AtomicBool::new(false),
};

fn align_cancelled() -> Result<(), String> {
    if ALIGN_INSTALL.cancelled.load(Ordering::SeqCst) {
        Err("cancelled".to_string())
    } else {
        Ok(())
    }
}

async fn install_align_files(app: &AppHandle) -> Result<(), String> {
    use crate::align::model;
    // Held across every stage (ONNX Runtime included) so the models
    // folder cannot move mid-installation.
    let _writing = begin_download()?;
    let dir = models_dir()?;
    let need: u64 = model::FILES
        .iter()
        .map(|f| model_store::bytes_still_needed(&model::dir(&dir), f))
        .sum();
    if let Some(free) = model_store::free_space(&dir) {
        if free < need + model_store::FREE_SPACE_MARGIN {
            return Err(user_error::coded(
                "disk_full",
                not_enough_space(need + model_store::FREE_SPACE_MARGIN, free),
            ));
        }
    }
    crate::providers::ocr_onnx::install(&dir, None)
        .await
        .map_err(|e| user_error::download(&e))?;
    align_cancelled()?;
    let total = model::total_size();
    let mut done = 0u64;
    for f in model::FILES {
        align_cancelled()?;
        let base = done;
        let app = app.clone();
        let cb: Box<model_store::ProgressCb> = Box::new(move |id, downloaded, _| {
            let downloaded = base + downloaded;
            let _ = app.emit(
                "moonlens://align-model-progress",
                LlmProgress {
                    id: id.to_string(),
                    downloaded,
                    total,
                    fraction: (downloaded as f32 / total.max(1) as f32).clamp(0.0, 1.0),
                },
            );
        });
        model_store::install(&model::dir(&dir), &f, Some(&*cb))
            .await
            .map_err(|e| {
                if e.to_string() == "cancelled" {
                    "cancelled".to_string()
                } else {
                    user_error::download(&e)
                }
            })?;
        done += f.size;
    }
    Ok(())
}

#[tauri::command]
pub async fn cancel_align_download() -> Result<bool, String> {
    let running = ALIGN_INSTALL.running.load(Ordering::SeqCst);
    if running {
        ALIGN_INSTALL.cancelled.store(true, Ordering::SeqCst);
    }
    Ok(model_store::cancel(crate::align::model::ID) || running)
}

#[tauri::command]
pub async fn delete_align_model(app: AppHandle) -> Result<(), String> {
    let dir = models_dir()?;
    crate::align::unload();
    tokio::task::spawn_blocking(move || crate::align::model::remove(&dir))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let _ = app.emit(ALIGN_MODEL_EVENT, ());
    Ok(())
}

/// Links between the phrases of `source` and `target` as
/// `[source start, source end, target start, target end]` in UTF-16
/// units; `None` without the model. With `history_id`, links are kept
/// with that history row and read back instead of computed again.
#[tauri::command]
pub async fn align_texts(
    source: String,
    target: String,
    history_id: Option<i64>,
    state: State<'_, AppState>,
) -> Result<Option<Vec<[u32; 4]>>, String> {
    use sha2::{Digest, Sha256};
    let pair = history_id.map(|_| {
        let mut h = Sha256::new();
        h.update(source.as_bytes());
        h.update([0]);
        h.update(target.as_bytes());
        format!("{:x}", h.finalize())
    });
    if let (Some(id), Some(pair)) = (history_id, &pair) {
        if let Ok(Some(json)) = state.storage.phrase_links(id, pair, crate::align::VERSION) {
            if let Ok(links) = serde_json::from_str::<Vec<[u32; 4]>>(&json) {
                return Ok(Some(links));
            }
        }
    }
    let dir = models_dir()?;
    let links = tokio::task::spawn_blocking(move || {
        crate::align::align(&dir, &source, &target)
            .map(|links| links.map(|l| crate::align::utf16_ranges(&source, &l, &target)))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    if let (Some(id), Some(pair), Some(l)) = (history_id, &pair, &links) {
        if let Ok(json) = serde_json::to_string(l) {
            if let Err(e) = state
                .storage
                .set_phrase_links(id, pair, crate::align::VERSION, &json)
            {
                tracing::warn!("phrase links not stored: {e}");
            }
        }
    }
    Ok(links)
}

/// Pick a `.moonlens-plugin` archive (or a plugin directory) with the
/// platform's native file picker and install it. Returns the new plugin
/// root on success; returns Ok(None) when the user cancels the dialog.
/// Query each plugin's `update_url` concurrently and return the subset
/// that advertises a newer version than installed.
#[tauri::command]
pub async fn check_plugin_updates(
    state: State<'_, AppState>,
) -> Result<Vec<crate::plugins::updates::UpdateAvailable>, String> {
    let manifests = state.plugins.manifests();
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let futures = manifests.iter().filter_map(|m| {
        m.plugin.update_url.as_ref().map(|_| {
            let m = m.clone();
            let http = http.clone();
            async move { crate::plugins::updates::check_one(&http, &m).await }
        })
    });
    let results = futures::future::join_all(futures).await;
    let mut updates = Vec::new();
    for res in results {
        match res {
            Ok(Some(u)) => updates.push(u),
            Ok(None) => {}
            Err(e) => tracing::warn!("update check failed: {e}"),
        }
    }
    Ok(updates)
}

#[tauri::command]
pub async fn pick_and_install_plugin(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    if !state.plugins.is_available() {
        return Err("plugins are not available in this build".into());
    }
    use tauri_plugin_dialog::DialogExt;
    let dialog = app.dialog().clone();
    let chosen = tokio::task::spawn_blocking(move || {
        dialog
            .file()
            .add_filter("MoonLens Plugin", &["moonlens-plugin", "zip"])
            .blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(file) = chosen else { return Ok(None) };
    let path = file
        .into_path()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .to_string();
    let installed = install_plugin_from_path(path, app, state).await?;
    Ok(Some(installed))
}

#[tauri::command]
pub async fn install_plugin_from_path(
    archive_path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    if !state.plugins.is_available() {
        return Err("plugins are not available in this build".into());
    }
    let dest = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("plugins");
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let src = PathBuf::from(&archive_path);
    let target = if src.is_dir() {
        let name = src
            .file_name()
            .ok_or("invalid archive path")?
            .to_string_lossy()
            .to_string();
        let target = dest.join(&name);
        copy_dir(&src, &target).map_err(|e| e.to_string())?;
        target
    } else if src.is_file() {
        crate::plugins::installer::extract_zip(&src, &dest).map_err(|e| e.to_string())?
    } else {
        return Err("archive_path is neither a file nor a directory".into());
    };
    state.plugins.rescan().map_err(|e| e.to_string())?;
    state.pipeline.rebuild_providers();
    Ok(target.display().to_string())
}

fn copy_dir(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

/// The calling window's page is built and styled: the window can show
/// (the main window: [`crate::startup`], the others: [`crate::window_ready`]).
#[tauri::command]
pub fn window_ready(app: AppHandle, window: tauri::WebviewWindow) {
    if window.label() == "main" {
        crate::startup::main_ready(&app);
    } else {
        crate::window_ready::ready(&app, window.label());
    }
}

/// A spare lens window's page: wait until a lens takes the window
/// (at once for any other window).
#[tauri::command]
pub async fn lens_spare_wait(window: tauri::WebviewWindow) {
    crate::lens::spare::wait(window.label()).await;
}

#[tauri::command]
pub async fn show_main(app: AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("main") {
        w.show().map_err(|e| e.to_string())?;
        w.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub async fn list_history(
    limit: Option<usize>,
    query: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<crate::storage::HistoryEntry>, String> {
    let cap = limit.unwrap_or(200);
    // 一覧は各行の先頭のみ（長大な記録でも軽量）。全文は `get_history_entry`。
    // 検索は全文・全履歴が対象（直近 `cap` 件に限定しない）。
    match query.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => state.storage.recent_previews(cap, HISTORY_PREVIEW_CHARS),
        Some(q) => state.storage.search_previews(q, cap, HISTORY_PREVIEW_CHARS),
    }
    .map_err(|e| e.to_string())
}

/// 履歴一覧の各行の本文の上限（文字数）。一覧の表示（2 行）に十分な長さ。
const HISTORY_PREVIEW_CHARS: usize = 400;

/// 履歴の 1 行（全文）。該当なしは `None`。
#[tauri::command]
pub async fn get_history_entry(
    id: i64,
    state: State<'_, AppState>,
) -> Result<Option<crate::storage::HistoryEntry>, String> {
    state.storage.entry(id).map_err(|e| e.to_string())
}

/// 個別削除の結果。`record` は音声翻訳の記録（削除時点の全行）：取消時に
/// `restore_history_entry` へ引渡し。
#[derive(Serialize)]
pub struct DeletedHistoryEntry {
    /// 削除行数（0：該当 id なし）。
    pub deleted: usize,
    /// 削除前の行（全文）。一覧の項目は先頭のみのため、取消時はこの行を復元。
    pub entry: Option<crate::storage::HistoryEntry>,
    pub record: Option<crate::storage::SubtitleRecord>,
    /// ファイル翻訳のページの結果（取消時に復元）。
    pub pages: Vec<crate::storage::HistoryPage>,
}

#[tauri::command]
pub async fn delete_history_entry(
    id: i64,
    state: State<'_, AppState>,
) -> Result<DeletedHistoryEntry, String> {
    let entry = state.storage.entry(id).map_err(|e| e.to_string())?;
    let pages = state.storage.history_pages(id).map_err(|e| e.to_string())?;
    let (deleted, record) = state
        .storage
        .delete_keeping_record(id)
        .map_err(|e| e.to_string())?;
    Ok(DeletedHistoryEntry {
        deleted,
        entry,
        record,
        pages,
    })
}

/// 個別削除の取消：削除済みの行を元の id・日時で復元。
#[tauri::command]
pub async fn restore_history_entry(
    entry: crate::storage::HistoryEntry,
    record: Option<crate::storage::SubtitleRecord>,
    pages: Option<Vec<crate::storage::HistoryPage>>,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let n = state
        .storage
        .restore_with_record(&entry, record.as_ref())
        .map_err(|e| e.to_string())?;
    if n > 0 {
        for page in pages.unwrap_or_default() {
            state
                .storage
                .put_history_page(entry.id, &page)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(n)
}

/// 履歴からファイル翻訳で開く対象のページ（画像・文書）。
#[derive(serde::Serialize)]
pub struct HistoryFilePage {
    pub page: i64,
    pub turn: i64,
    pub result: serde_json::Value,
}

/// 履歴からファイル翻訳で開く対象：画像・文書（保存済みのページの結果）、
/// 音声・動画（字幕生成の一覧へ追加した終了済みのファイルの通番）。
#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HistoryFile {
    Sheet {
        path: String,
        pages: Vec<HistoryFilePage>,
    },
    Media {
        file: u64,
        status: crate::file_subtitle::Status,
    },
}

/// 履歴の行をファイル翻訳で開く（再翻訳なし）。対象外の行（パス・結果なし、
/// ファイルの移動・削除・変更）は理由のエラー。
#[tauri::command]
pub async fn open_history_file(id: i64, state: State<'_, AppState>) -> Result<HistoryFile, String> {
    match crate::history_file::reopen(&state.storage, id)
        .map_err(|e| user_error::coded("error", e))?
    {
        crate::history_file::Reopen::Sheet { path, pages } => {
            let pages = pages
                .into_iter()
                .filter_map(|p| {
                    Some(HistoryFilePage {
                        page: p.page,
                        turn: p.turn,
                        result: serde_json::from_str(&p.result).ok()?,
                    })
                })
                .collect();
            Ok(HistoryFile::Sheet { path, pages })
        }
        crate::history_file::Reopen::Media { path, record } => {
            let path = std::path::PathBuf::from(path);
            let (file, status) = state.file_subtitle.open_record(id, &path, &record);
            Ok(HistoryFile::Media { file, status })
        }
    }
}

/// 音声翻訳の履歴（時刻付き行）。記録なしの行は null。
#[tauri::command]
pub async fn get_subtitle_record(
    id: i64,
    state: State<'_, AppState>,
) -> Result<Option<crate::storage::SubtitleRecord>, String> {
    state.storage.subtitle_record(id).map_err(|e| e.to_string())
}

/// 履歴をテキスト（音声の記録は SRT も）で保存。保存先ダイアログの取消は `None`。
/// 複数件（一覧の複数選択）はテキストのみ：指定順で 1 ファイルへ連結（空行区切り）。
#[tauri::command]
pub async fn export_history_entries(
    ids: Vec<i64>,
    format: crate::subtitle_record::ExportFormat,
    content: crate::subtitle_record::ExportContent,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    use crate::subtitle_record::{self as rec, ExportFormat};
    use tauri_plugin_dialog::DialogExt;
    if ids.is_empty() {
        return Err(crate::tr!("ipc:history_entry_not_found"));
    }
    // SRT は時刻の基準が記録単位のため 1 件のみ
    if ids.len() > 1 && matches!(format, ExportFormat::Srt) {
        return Err(crate::tr!("ipc:srt_needs_one_entry"));
    }
    let mut pieces = Vec::with_capacity(ids.len());
    let mut name = None;
    for &id in &ids {
        let entry = state
            .storage
            .entry(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| crate::tr!("ipc:history_entry_not_found"))?;
        let record = state
            .storage
            .subtitle_record(id)
            .map_err(|e| e.to_string())?;
        let document = entry.kind == crate::pipeline::history_kind::DOCUMENT;
        let (text, file) = match (&record, format) {
            // 文書：ページ単位の見出し付きテキスト（時刻の無い記録のため SRT は対象外）
            (Some(_), ExportFormat::Srt) if document => {
                return Err(crate::tr!("ipc:subtitle_record_not_found"))
            }
            (Some(r), ExportFormat::Txt) if document => (
                crate::document_record::render(r, content),
                rec::entry_file_name(entry.created_at),
            ),
            (Some(r), _) => (
                rec::render(r, format, content),
                rec::export_file_name(entry.created_at, format),
            ),
            // SRT needs timed lines.
            (None, ExportFormat::Srt) => return Err(crate::tr!("ipc:subtitle_record_not_found")),
            (None, ExportFormat::Txt) => (
                rec::render_entry(
                    entry.source_text.as_deref(),
                    entry.result_text.as_deref(),
                    content,
                ),
                rec::entry_file_name(entry.created_at),
            ),
        };
        pieces.push(text);
        // 複数件は記録の有無に依らず履歴の名称（先頭項目の日時）
        name.get_or_insert(if ids.len() > 1 {
            rec::entry_file_name(entry.created_at)
        } else {
            file
        });
    }
    let text = rec::join_exports(&pieces);
    let name = name.unwrap_or_default();
    let label = match format {
        ExportFormat::Srt => crate::tr!("ipc:srt_subtitles"),
        ExportFormat::Txt => crate::tr!("common:text"),
    };
    let dialog = app.dialog().clone();
    let chosen = tokio::task::spawn_blocking(move || {
        dialog
            .file()
            .set_file_name(name)
            .add_filter(label, &[format.extension()])
            .blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(file) = chosen else { return Ok(None) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// Extensions offered by the file dialog of file translation: images
/// (image translation) first, then video and audio (file subtitles).
/// Other files can still be dropped: a non-image goes to the subtitle
/// decoder, where the content decides, not the name.
const INPUT_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "pdf", "mp4", "m4v", "mov", "mkv", "webm", "mp3", "m4a", "aac",
    "wav", "flac", "ogg", "oga", "aiff", "aif", "caf",
];

/// ファイル翻訳の対象ファイル（画像・PDF・動画・音声）を選択（複数可）。取消は空。
#[tauri::command]
pub async fn pick_input_files(app: AppHandle) -> Result<Vec<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let dialog = app.dialog().clone();
    let label = crate::tr!("file:supported_files");
    let chosen = tokio::task::spawn_blocking(move || {
        dialog
            .file()
            .add_filter(label, INPUT_EXTENSIONS)
            .blocking_pick_files()
    })
    .await
    .map_err(|e| e.to_string())?;
    chosen
        .unwrap_or_default()
        .into_iter()
        .map(|file| {
            file.into_path()
                .map(|p| p.to_string_lossy().to_string())
                .map_err(|e| e.to_string())
        })
        .collect()
}

/// ファイルの字幕生成を開始（複数は順次、生成中は待機列へ追加）。
/// 進行は `moonlens://file-subtitle` で通知。
#[tauri::command]
pub async fn start_file_subtitle(
    paths: Vec<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<crate::file_subtitle::Status, String> {
    state.subtitle.preflight().await?;
    let on_update = app.clone();
    let notify = std::sync::Arc::new(move |update: crate::file_subtitle::Update| {
        let app = &on_update;
        // The batch ended: the next file of a batch is already running
        // when its predecessor's end is heard.
        if update.status.phase != crate::file_subtitle::Phase::Running {
            release_speech_model(app);
        }
        let _ = app.emit(crate::file_subtitle::EVENT, update);
    });
    let started = state.file_subtitle.start(
        &paths
            .iter()
            .map(std::path::PathBuf::from)
            .collect::<Vec<_>>(),
        notify,
    );
    // A file that cannot be used ends no job: the model the preflight
    // loaded goes here, unless a job that was already running holds it.
    if started.is_err()
        && state.file_subtitle.status().phase != crate::file_subtitle::Phase::Running
    {
        release_speech_model(&app);
    }
    started
}

/// The file job ended: give back the ~1 GB the speech model holds,
/// unless live subtitles are recognizing with it. Off this thread: it
/// waits for an aborted decode to wind down.
fn release_speech_model(app: &AppHandle) {
    if !app.state::<AppState>().subtitle.is_running() {
        std::thread::spawn(crate::providers::asr_local::release);
    }
}

/// ファイルの字幕生成の中止（`file` 指定：当該ファイルのみ、待機中の後続は継続。
/// 未指定：処理中・待機中の全ファイル）。
#[tauri::command]
pub async fn cancel_file_subtitle(
    file: Option<u64>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<crate::file_subtitle::Status, String> {
    let status = match file {
        Some(n) => state.file_subtitle.cancel_file(n),
        None => state.file_subtitle.cancel(),
    };
    if status.phase != crate::file_subtitle::Phase::Running {
        release_speech_model(&app);
    }
    Ok(status)
}

/// 中止・失敗のファイルの字幕生成の再開（先頭から、`file` 未指定：全件）。
#[tauri::command]
pub async fn resume_file_subtitle(
    file: Option<u64>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<crate::file_subtitle::Status, String> {
    state.subtitle.preflight().await?;
    let status = state.file_subtitle.resume(file);
    if status.phase != crate::file_subtitle::Phase::Running {
        release_speech_model(&app);
    }
    Ok(status)
}

/// ファイルの一覧からの除外（処理中は中止後に除外、待機中の後続は継続）。
#[tauri::command]
pub async fn remove_file_subtitle(
    file: u64,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<crate::file_subtitle::Status, String> {
    let status = state.file_subtitle.remove(file);
    if status.phase != crate::file_subtitle::Phase::Running {
        release_speech_model(&app);
    }
    Ok(status)
}

#[tauri::command]
pub async fn file_subtitle_status(
    state: State<'_, AppState>,
) -> Result<crate::file_subtitle::Status, String> {
    Ok(state.file_subtitle.status())
}

/// 生成済みの字幕の全件（再生画面の同期表示用）。`file`：ファイルの通番（省略時は処理対象）。
#[tauri::command]
pub async fn file_subtitle_cues(
    file: Option<u64>,
    state: State<'_, AppState>,
) -> Result<Vec<crate::file_subtitle::Cue>, String> {
    Ok(state.file_subtitle.cues(file))
}

/// 終了済みのファイルを一覧から消去（処理中・待機中は維持）。
#[tauri::command]
pub async fn clear_file_subtitle(
    state: State<'_, AppState>,
) -> Result<crate::file_subtitle::Status, String> {
    Ok(state.file_subtitle.clear())
}

/// 字幕生成の対象ファイル（再生画面用）。当該ファイルのみ asset
/// プロトコルでの読込を許可。`file`：ファイルの通番（省略時は処理対象）。
/// ファイル未選択・一覧外は `None`。
#[tauri::command]
pub async fn file_subtitle_media(
    file: Option<u64>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let Some(path) = state.file_subtitle.media(file) else {
        return Ok(None);
    };
    app.asset_protocol_scope()
        .allow_file(&path)
        .map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// 生成済みの字幕を SRT・テキストで保存（中止・失敗時は途中まで）。
/// `file`：ファイルの通番（省略時は処理対象）。保存先ダイアログの取消は `None`。
#[tauri::command]
pub async fn export_file_subtitle(
    file: Option<u64>,
    format: crate::subtitle_record::ExportFormat,
    content: crate::subtitle_record::ExportContent,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let export = state.file_subtitle.export(file, format, content);
    let label = match format {
        crate::subtitle_record::ExportFormat::Srt => crate::tr!("ipc:srt_subtitles"),
        crate::subtitle_record::ExportFormat::Txt => crate::tr!("common:text"),
    };
    let dialog = app.dialog().clone();
    let chosen = tokio::task::spawn_blocking(move || {
        let mut dialog = dialog
            .file()
            .set_file_name(export.name)
            .add_filter(label, &[format.extension()]);
        if let Some(folder) = export.folder {
            dialog = dialog.set_directory(folder);
        }
        dialog.blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(file) = chosen else { return Ok(None) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, export.text).map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// ファイル翻訳の一括翻訳の書出し先（保存ダイアログ）。`name`：画面側の提案の名称、
/// `source`：先頭の入力ファイル（ダイアログの初期フォルダー）。取消は `None`。
async fn choose_document_path(
    app: &AppHandle,
    name: String,
    source: Option<String>,
    label: String,
    extension: &'static str,
) -> Result<Option<std::path::PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;
    let folder = source
        .as_deref()
        .and_then(|p| std::path::Path::new(p).parent())
        .filter(|p| p.is_dir())
        .map(std::path::Path::to_path_buf);
    // 名称は画面側の提案：区切り文字を除外（保存先は利用者がダイアログで確定）
    let name: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let dialog = app.dialog().clone();
    let chosen = tokio::task::spawn_blocking(move || {
        let mut dialog = dialog
            .file()
            .set_file_name(name)
            .add_filter(label, &[extension]);
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        dialog.blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(file) = chosen else { return Ok(None) };
    file.into_path().map(Some).map_err(|e| e.to_string())
}

/// ファイル翻訳の一括翻訳の訳文・原文をテキストで保存（内容は画面側で作成）。
/// `source`：先頭の入力ファイル（保存先ダイアログの初期フォルダー）。取消は `None`。
#[tauri::command]
pub async fn export_document_text(
    name: String,
    source: Option<String>,
    text: String,
    app: AppHandle,
) -> Result<Option<String>, String> {
    let label = crate::tr!("common:text");
    let Some(path) = choose_document_path(&app, name, source, label, "txt").await? else {
        return Ok(None);
    };
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// 翻訳済み PDF の書出しの名称・初期フォルダー（本文の先頭の JSON）。
#[derive(serde::Deserialize)]
struct DocumentPdfMeta {
    name: String,
    source: Option<String>,
}

/// ファイル翻訳の翻訳済み PDF を保存（PDF は画面側で作成）。本文：u32 LE の JSON 長＋
/// JSON（`name`・`source`）＋PDF。取消は `None`。
#[tauri::command]
pub async fn export_document_pdf(
    request: tauri::ipc::Request<'_>,
    app: AppHandle,
) -> Result<Option<String>, String> {
    let tauri::ipc::InvokeBody::Raw(raw) = request.body() else {
        return Err(user_error::coded("error", tr!("ipc:no_image_data")));
    };
    let (meta, pdf) = split_document_pdf(raw).map_err(|e| e.to_string())?;
    let label = crate::tr!("common:pdf");
    let Some(path) = choose_document_path(&app, meta.name, meta.source, label, "pdf").await? else {
        return Ok(None);
    };
    std::fs::write(&path, pdf).map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().to_string()))
}

fn split_document_pdf(raw: &[u8]) -> anyhow::Result<(DocumentPdfMeta, &[u8])> {
    let len = raw
        .get(..4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .ok_or_else(|| anyhow::anyhow!("short body"))?;
    let json = raw
        .get(4..4 + len)
        .ok_or_else(|| anyhow::anyhow!("short body"))?;
    let pdf = &raw[4 + len..];
    anyhow::ensure!(pdf.starts_with(b"%PDF-"), "not a PDF");
    Ok((serde_json::from_slice(json)?, pdf))
}

/// 字幕合成用の ffmpeg の状態（利用者が配置、MoonLens は同梱・取得しない）。
#[derive(serde::Serialize)]
pub struct FfmpegStatus {
    /// 検出した ffmpeg。未検出は `None`。
    pub path: Option<String>,
    /// 検出した ffmpeg の判定。未検出は `None`。
    pub check: Option<crate::subtitle_burn::FfmpegCheck>,
}

fn ffmpeg_status_of(configured: &str) -> FfmpegStatus {
    let path = crate::subtitle_burn::locate_ffmpeg(configured);
    FfmpegStatus {
        check: path.as_deref().map(crate::subtitle_burn::check_ffmpeg),
        path: path.map(|p| p.to_string_lossy().to_string()),
    }
}

/// 設定値（空は自動検出）で ffmpeg を検出・判定。
#[tauri::command]
pub async fn ffmpeg_status(
    configured: Option<String>,
    state: State<'_, AppState>,
) -> Result<FfmpegStatus, String> {
    let configured =
        configured.unwrap_or_else(|| state.settings.snapshot().subtitle.ffmpeg_path.clone());
    tokio::task::spawn_blocking(move || ffmpeg_status_of(&configured))
        .await
        .map_err(|e| e.to_string())
}

/// ffmpeg の実行ファイルを選択・判定（保存は呼出し側）。取消は `None`。
#[tauri::command]
pub async fn pick_ffmpeg(app: AppHandle) -> Result<Option<FfmpegStatus>, String> {
    use tauri_plugin_dialog::DialogExt;
    let dialog = app.dialog().clone();
    let chosen = tokio::task::spawn_blocking(move || {
        let mut dialog = dialog.file().set_title(crate::tr!("file-burn:pick_ffmpeg"));
        if cfg!(windows) {
            dialog = dialog.add_filter("ffmpeg", &["exe"]);
        }
        dialog.blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(file) = chosen else { return Ok(None) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let status = tokio::task::spawn_blocking(move || {
        let check = crate::subtitle_burn::check_ffmpeg(&path);
        FfmpegStatus {
            path: Some(path.to_string_lossy().to_string()),
            check: Some(check),
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(Some(status))
}

/// ffmpeg の場所を設定へ保存（空は自動検出）。
#[tauri::command]
pub async fn set_ffmpeg_path(path: String, state: State<'_, AppState>) -> Result<(), String> {
    let mut next = (*state.settings.snapshot()).clone();
    next.subtitle.ffmpeg_path = path;
    state.settings.save(next).map_err(|e| e.to_string())
}

/// 生成済みの字幕を動画へ合成し、新規ファイルとして保存。
/// 保存先ダイアログの取消は `None`。進行は `moonlens://file-burn` で通知。
#[tauri::command]
pub async fn burn_file_subtitle(
    file: Option<u64>,
    content: crate::subtitle_record::ExportContent,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let configured = state.settings.snapshot().subtitle.ffmpeg_path.clone();
    let status = tokio::task::spawn_blocking(move || ffmpeg_status_of(&configured))
        .await
        .map_err(|e| e.to_string())?;
    let ffmpeg = match (status.path, status.check) {
        (Some(path), Some(crate::subtitle_burn::FfmpegCheck::Ok)) => std::path::PathBuf::from(path),
        (Some(_), Some(crate::subtitle_burn::FfmpegCheck::NoLibass)) => {
            return Err(crate::tr!("file-burn:no_libass"))
        }
        _ => return Err(crate::tr!("file-burn:no_ffmpeg")),
    };
    let (folder, name) = state.file_subtitle.burn_target(file);
    let ext = std::path::Path::new(&name)
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_default();
    let dialog = app.dialog().clone();
    let chosen = tokio::task::spawn_blocking(move || {
        let mut dialog = dialog
            .file()
            .set_file_name(name)
            .add_filter(crate::tr!("file-burn:video_file"), &[ext.as_str()]);
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        dialog.blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(chosen) = chosen else {
        return Ok(None);
    };
    let path = chosen.into_path().map_err(|e| e.to_string())?;
    state
        .file_subtitle
        .start_burn(file, ffmpeg, path.clone(), content, move |update| {
            let _ = app.emit(crate::file_subtitle::BURN_EVENT, update);
        })?;
    Ok(Some(path.to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn cancel_burn_file_subtitle(state: State<'_, AppState>) -> Result<(), String> {
    state.file_subtitle.cancel_burn();
    Ok(())
}

#[tauri::command]
pub async fn clear_history(state: State<'_, AppState>) -> Result<usize, String> {
    state.storage.clear_all().map_err(|e| e.to_string())
}

/// One reading of this app's CPU / memory / GPU usage for the
/// performance overlay (`perf.rs`). Called only while it is shown.
#[tauri::command]
pub async fn perf_sample() -> Result<crate::perf::Sample, String> {
    tokio::task::spawn_blocking(crate::perf::sample)
        .await
        .map_err(|e| e.to_string())
}

/// 診断情報の zip を書出し（設定 › 開発者）。保存先は利用者がダイアログで指定。
/// 取消は `None`、保存時は保存先のパス。
#[tauri::command]
pub async fn export_diagnostics(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let name = crate::diagnostics::file_name(chrono::Local::now());
    let folder = app.path().download_dir().ok().filter(|p| p.is_dir());
    let dialog = app.dialog().clone();
    let chosen = tokio::task::spawn_blocking(move || {
        let mut dialog = dialog
            .file()
            .set_file_name(name)
            .add_filter("ZIP", &["zip"]);
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        dialog.blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(file) = chosen else { return Ok(None) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let settings = state.settings.snapshot();
    let config_path = state.settings.config_path().to_path_buf();
    let models = models_now(&state);
    let target = path.clone();
    tokio::task::spawn_blocking(move || {
        crate::diagnostics::export(&target, &settings, &config_path, models)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("{e:#}"))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// What open screens wait for, so their models count as in use.
fn waiting_for_models(state: &AppState) -> crate::loaded_models::Waiting {
    crate::loaded_models::Waiting {
        windows: !state.lenses.list().is_empty(),
        subtitles: state.subtitle.is_running(),
        translation_model: state.pipeline.local_llm_path(),
    }
}

/// The models in memory now, as settings › developer lists them (also
/// the diagnostics export).
fn models_now(state: &AppState) -> Vec<crate::loaded_models::Loaded> {
    let waiting = waiting_for_models(state);
    let limit = crate::model_idle::limit(
        state
            .settings
            .snapshot()
            .performance
            .model_idle_unload_minutes,
    );
    crate::loaded_models::list(&crate::loaded_models::holders(), &waiting, limit)
}

/// The models in memory now (settings › developer). Polled only while
/// the list is shown.
#[tauri::command]
pub async fn loaded_models(
    state: State<'_, AppState>,
) -> Result<Vec<crate::loaded_models::Loaded>, String> {
    Ok(models_now(&state))
}

/// Free the loaded models `ids`, or all of them without ids. Returns
/// at once; a model running a job goes when the job ends.
#[tauri::command]
pub async fn release_models(ids: Option<Vec<u64>>) -> Result<(), String> {
    crate::loaded_models::release(&crate::loaded_models::holders(), ids.as_deref());
    Ok(())
}

/// Size of the translation cache on disk, in total and per app.
#[tauri::command]
pub async fn translation_cache_usage(
    state: State<'_, AppState>,
) -> Result<crate::translation_cache::Usage, String> {
    let pipeline = state.pipeline.clone();
    tokio::task::spawn_blocking(move || pipeline.translation_cache_usage())
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Delete cached translations: those of one app (`""` = text that
/// belongs to no app), or all of them when `app` is absent. Returns the
/// number of entries removed.
#[tauri::command]
pub async fn clear_translation_cache(
    app: Option<String>,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let pipeline = state.pipeline.clone();
    tokio::task::spawn_blocking(move || pipeline.clear_translation_cache(app.as_deref()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Developer setting: translate without the translation cache. Lives
/// until the app quits (not in config.toml).
#[tauri::command]
pub fn translation_cache_bypassed(state: State<'_, AppState>) -> bool {
    state.pipeline.translation_cache_bypassed()
}

#[tauri::command]
pub fn set_translation_cache_bypassed(on: bool, state: State<'_, AppState>) {
    state.pipeline.set_translation_cache_bypassed(on);
}

#[tauri::command]
pub async fn toggle_subtitle(app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    if state.subtitle.has_windows() {
        state.subtitle.stop(&app);
        return Ok(false);
    }
    start_subtitle(app, state).await.map(|_| true)
}

#[tauri::command]
pub async fn subtitle_state(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.subtitle.is_running())
}

/// Block `phrase` in live subtitles from now on: the user approved a
/// suggestion in the subtitle window. Persisted to config.toml
/// (`subtitle.blocked_phrases`); takes effect from the next chunk.
#[tauri::command]
pub async fn block_subtitle_phrase(
    phrase: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mut next = (*state.settings.snapshot()).clone();
    if crate::subtitle_filter::add_phrase(&mut next.subtitle.blocked_phrases, &phrase) {
        state.settings.save(next).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Stop and close every subtitle window.
#[tauri::command]
pub async fn stop_subtitle(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.subtitle.stop(&app);
    Ok(())
}

#[tauri::command]
pub async fn start_subtitle(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    // The speech recognition engine is checked before a subtitle window
    // opens, instead of failing every few seconds once it is open.
    state.subtitle.start(&app).await?;
    crate::notices::clear("subtitle_unavailable");
    Ok(())
}

/// Start a face-to-face conversation (microphone, translated in both
/// directions) in a window of its own.
#[tauri::command]
pub async fn start_conversation(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (subtitle, handle) = (state.subtitle.clone(), app.clone());
    // Opening the microphone may wait for the device; off the IPC thread.
    tauri::async_runtime::spawn(async move { subtitle.start_conversation(&handle).await })
        .await
        .map_err(|e| e.to_string())?
}

fn subtitle_failure(e: anyhow::Error) -> String {
    user_error::coded(
        "error",
        tr!(
            "common:could_not_start_audio_capture_e",
            e = format!("{:#}", e)
        ),
    )
}

/// One more subtitle window, opened from the window `window` (its ＋
/// button) and placed next to it. Returns the new window's label.
#[tauri::command]
pub async fn open_subtitle_window(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    source: Option<crate::audio::AudioSource>,
) -> Result<String, String> {
    state.subtitle.preflight().await?;
    let beside = crate::subtitle::is_window(window.label()).then(|| window.label());
    state
        .subtitle
        .open(&app, source.unwrap_or_default(), beside)
        .map_err(subtitle_failure)
}

/// Stop and close the calling subtitle window.
#[tauri::command]
pub async fn close_subtitle_window(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.subtitle.close(&app, window.label());
    Ok(())
}

/// Switch the calling subtitle window to another audio source, or
/// restart its current one after it stopped.
#[tauri::command]
pub async fn set_subtitle_source(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    source: crate::audio::AudioSource,
) -> Result<(), String> {
    state.subtitle.preflight().await?;
    let (subtitle, label) = (state.subtitle.clone(), window.label().to_string());
    // Opening a source waits for the capture thread: off the async
    // runtime.
    tauri::async_runtime::spawn_blocking(move || subtitle.set_source(&app, &label, source))
        .await
        .map_err(|e| e.to_string())?
        .map_err(subtitle_failure)
}

/// Source and state of the calling subtitle window.
#[tauri::command]
pub async fn subtitle_session(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Option<crate::subtitle::SessionInfo>, String> {
    Ok(state.subtitle.session(window.label()))
}

/// Target language of the calling subtitle window from the next chunk
/// on; `None` (or empty): the configured one.
#[tauri::command]
pub async fn set_subtitle_language(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    target_language: Option<String>,
) -> Result<(), String> {
    if state
        .subtitle
        .set_target(window.label(), clean_language(target_language))
    {
        Ok(())
    } else {
        Err(tr!(
            "subtitle:audio_translation_window_not_found_label",
            label = window.label()
        ))
    }
}

/// Mouse handling of the calling subtitle window: operate mode as the
/// user set it, and whether its popups cover the body (see
/// [`crate::subtitle_mouse`]).
#[tauri::command]
pub async fn set_subtitle_mouse(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    operate: bool,
    interactive: bool,
) -> Result<(), String> {
    state.subtitle_mouse.set(
        window.label(),
        crate::subtitle_mouse::Mouse {
            operate,
            interactive,
        },
    );
    Ok(())
}

/// The applications a subtitle window can listen to.
#[tauri::command]
pub async fn list_audio_apps() -> Result<crate::audio_apps::AudioApps, String> {
    tauri::async_runtime::spawn_blocking(crate::audio_apps::list)
        .await
        .map_err(|e| e.to_string())
}

/// Recording devices for the microphone source (settings).
#[tauri::command]
pub async fn list_microphones() -> Result<Vec<crate::audio::Microphone>, String> {
    tauri::async_runtime::spawn_blocking(crate::audio::backend::list_microphones)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{e:#}"))
}

/// Describes which first-run guidance the UI should show. Exposed as a
/// single struct so the frontend can decide in one round-trip.
#[derive(serde::Serialize)]
pub struct OnboardingStatus {
    pub platform: &'static str,
    pub needs_macos_permissions_review: bool,
    /// First run: show the setup wizard (hardware check, recommended
    /// models, bulk download).
    pub needs_setup: bool,
    /// Live per-permission snapshot. The modal renders each status as
    /// a badge next to its System Settings link.
    pub macos_permissions: crate::macos_permissions::PermissionReport,
}

#[tauri::command]
pub async fn get_onboarding_status(state: State<'_, AppState>) -> Result<OnboardingStatus, String> {
    let snapshot = state.settings.snapshot();
    let platform = std::env::consts::OS;
    let perms = crate::macos_permissions::snapshot();
    // Surface the modal only when we are on macOS AND the user has
    // not dismissed it AND at least one detectable permission is
    // still denied. Fully-granted sessions skip onboarding entirely.
    let needs_macos_permissions_review = cfg!(target_os = "macos")
        && !snapshot.onboarding.macos_permissions_reviewed
        && (matches!(
            perms.screen_capture,
            crate::macos_permissions::PermissionStatus::Denied
        ) || matches!(
            perms.accessibility,
            crate::macos_permissions::PermissionStatus::Denied
        ));
    // Decided at start-up (see `setup::pending`).
    let needs_setup = crate::setup::pending();
    Ok(OnboardingStatus {
        platform: platform_label(platform),
        needs_macos_permissions_review,
        needs_setup,
        macos_permissions: perms,
    })
}

/// First run: no setup finished and no translation / OCR model on disk.
/// Users who already prepared the models (before the wizard existed) are
/// not sent through it.
pub(crate) fn needs_setup(settings: &Settings) -> bool {
    !settings.onboarding.setup_completed && !core_models_ready(settings)
}

/// Translation model and PP-OCR on disk: MoonLens can translate.
fn core_models_ready(settings: &Settings) -> bool {
    // Resolve the path the engine would load (honours a custom
    // `model_path` / `models_dir`), not only the default catalog folder.
    let cfg = settings
        .providers
        .configs
        .get(LOCAL_LLM_ID)
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let llm = crate::providers::translate_llama::LlamaTranslator::new(LOCAL_LLM_ID, &cfg, false)
        .model_path()
        .is_file();
    let ocr = ocr_ocrs::default_models_dir()
        .is_some_and(|d| crate::providers::ocr_ppocr::models_installed(&d));
    llm && ocr
}

/// The PC's hardware and the model each feature should use on it, for
/// the setup wizard and the recommended marks in the model settings.
#[derive(serde::Serialize)]
pub struct SystemReport {
    pub profile: crate::setup::SystemProfile,
    /// The GPU inference runs on (None: CPU).
    pub accelerator: Option<crate::gpu::GpuDevice>,
    pub recommended: crate::setup::Recommendation,
}

#[tauri::command]
pub async fn get_system_profile(state: State<'_, AppState>) -> Result<SystemReport, String> {
    let use_gpu = state.settings.snapshot().performance.use_gpu_if_available;
    // GPU enumeration starts the Vulkan / Metal driver: keep it off the
    // async runtime.
    let profile = tokio::task::spawn_blocking(move || crate::setup::SystemProfile::detect(use_gpu))
        .await
        .map_err(|e| e.to_string())?;
    let recommended = crate::setup::recommend(&profile);
    Ok(SystemReport {
        accelerator: profile.accelerator().cloned(),
        profile,
        recommended,
    })
}

/// The setup wizard was finished or skipped: do not show it again.
#[tauri::command]
pub async fn complete_setup(state: State<'_, AppState>) -> Result<(), String> {
    let mut s = (*state.settings.snapshot()).clone();
    s.onboarding.setup_completed = true;
    state.settings.save(s).map_err(|e| e.to_string())?;
    crate::setup::set_pending(false);
    Ok(())
}

/// Re-query the live permission snapshot. The onboarding UI calls this
/// after the user visits a System Settings pane so the badges flip
/// green without requiring an app restart.
#[tauri::command]
pub async fn macos_permissions_snapshot(
) -> Result<crate::macos_permissions::PermissionReport, String> {
    Ok(crate::macos_permissions::snapshot())
}

/// Trigger the macOS "Allow MoonLens to record your screen?" prompt.
/// No-op on non-macOS targets; returns the post-prompt status.
#[tauri::command]
pub async fn macos_request_screen_capture(
) -> Result<crate::macos_permissions::PermissionStatus, String> {
    Ok(crate::macos_permissions::request_screen_capture())
}

#[tauri::command]
pub async fn mark_macos_permissions_reviewed(state: State<'_, AppState>) -> Result<(), String> {
    let mut s = (*state.settings.snapshot()).clone();
    s.onboarding.macos_permissions_reviewed = true;
    state.settings.save(s).map_err(|e| e.to_string())
}

/// Open a specific macOS privacy pane via the `x-apple.systempreferences`
/// URL scheme. No-op on other platforms (returns Ok).
#[tauri::command]
pub async fn open_macos_privacy_pane(app: AppHandle, pane: String) -> Result<(), String> {
    let url = match pane.as_str() {
        "screen_capture" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
        }
        "accessibility" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        }
        "microphone" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
        }
        "input_monitoring" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
        }
        other => return Err(format!("unknown pane: {other}")),
    };
    tauri_plugin_opener::OpenerExt::opener(&app)
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

fn platform_label(os: &str) -> &'static str {
    match os {
        "macos" => "macos",
        "windows" => "windows",
        "linux" => "linux",
        _ => "other",
    }
}

/// Open a window-translation window. With `rect` (monitor-relative
/// physical pixels) its body covers that range; without, it opens
/// under the mouse pointer. `target_language` defaults to the
/// configured target. `beside` (a window id, without `rect`): next to
/// that window, with its size, language and reading mode. `read_mode`
/// applies with `rect` (default: subtitles).
#[tauri::command]
pub async fn open_lens(
    rect: Option<RegionArgs>,
    target_language: Option<String>,
    read_mode: Option<ReadMode>,
    beside: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let placement = rect.map(|r| lens::Placement {
        rect: CaptureRect {
            monitor_index: r.monitor_index,
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
        },
        target_language: clean_language(target_language.clone()),
        read_mode: read_mode.unwrap_or_default(),
    });
    // Window creation must not run on the IPC worker on Windows (it
    // deadlocks with the event loop); hand it to the main thread.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let lenses = state.lenses.clone();
    let app_main = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(lens::create(
            &app_main,
            &lenses,
            placement,
            beside.as_deref(),
        ));
    })
    .map_err(|e| e.to_string())?;
    rx.await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Change the language a lens window translates into (`None` / empty:
/// the configured target). A continuous lens translates again at once.
#[tauri::command]
pub async fn set_lens_language(
    id: String,
    target_language: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state
        .lenses
        .set_target_language(&id, clean_language(target_language));
    state.lenses.kick(&id);
    Ok(())
}

/// Change how a lens window reads its range (see [`ReadMode`]). Applies
/// from the next reading; what is shown stays.
#[tauri::command]
pub async fn set_lens_read_mode(
    id: String,
    mode: ReadMode,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.lenses.set_read_mode(&id, mode);
    Ok(())
}

/// A lens window's operate mode as the user set it (for the operate
/// hotkey, which flips all windows).
#[tauri::command]
pub async fn set_lens_operate(
    id: String,
    on: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.lenses.set_operate(&id, on);
    Ok(())
}

/// Send (`on`) or stop sending the pointer position over a lens window
/// to its renderer (`lens::POINTER_EVENT`, display mode `balloon`).
#[tauri::command]
pub async fn set_lens_pointer(
    id: String,
    on: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.lenses.set_pointer_feed(&id, on);
    Ok(())
}

/// Whether a lens window's body takes the mouse (operate mode or the
/// text view) instead of letting it through, and whether its title bar
/// and frame stay shown (`hold`: open menus; see [`crate::auto_hide`]).
#[tauri::command]
pub async fn set_lens_interactive(
    id: String,
    on: bool,
    hold: Option<bool>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.lenses.set_interactive(&id, on, hold.unwrap_or(false));
    Ok(())
}

/// Show a lens window's text view outside of it, docked at `dock`
/// (`top` / `bottom` / `left` / `right`) or placed freely (`free`);
/// `None` closes the outside view (the text is shown inside the window).
#[tauri::command]
pub async fn set_lens_text_dock(
    id: String,
    dock: Option<lens_text::Dock>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    // Window creation must run on the main thread (see `open_lens`).
    let (tx, rx) = tokio::sync::oneshot::channel();
    let lenses = state.lenses.clone();
    let app_main = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(lens_text::set_dock(&app_main, &lenses, &id, dock));
    })
    .map_err(|e| e.to_string())?;
    rx.await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

fn clean_language(lang: Option<String>) -> Option<String> {
    lang.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

#[tauri::command]
pub async fn close_lens_window(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    lens::close(&app, &state.lenses, &id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_lens_windows(state: State<'_, AppState>) -> Result<Vec<LensDescriptor>, String> {
    Ok(state.lenses.list())
}

#[tauri::command]
pub async fn set_lens_insets(
    id: String,
    top: u32,
    bottom: u32,
    left: u32,
    right: u32,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.lenses.set_insets(
        &id,
        LensInsets {
            top,
            bottom,
            left,
            right,
        },
    );
    Ok(())
}

/// Switch continuous reading of a lens window on or off. While on, the
/// lens window gets `moonlens://lens-live` events (see `lens::start_watch`).
#[tauri::command]
pub async fn set_lens_continuous(
    id: String,
    on: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    lens::set_continuous(
        &app,
        &state.lenses,
        state.pipeline.clone(),
        state.settings.clone(),
        &id,
        on,
    );
    Ok(())
}

/// Pause every lens window, or let them read again. Returns whether
/// they are paused afterwards (false without a window).
#[tauri::command]
pub async fn toggle_lens_pause(app: AppHandle, state: State<'_, AppState>) -> Result<bool, String> {
    Ok(lens::toggle_pause(&app, &state.lenses))
}

/// Whether extra triggers (mouse buttons, double press, gamepad) work on
/// this platform.
#[tauri::command]
pub async fn trigger_supported() -> Result<bool, String> {
    Ok(crate::trigger_watch::SUPPORTED)
}

/// Wait for the user to perform a trigger and return its text form
/// (settings screen). `None`: nothing in time, or cancelled.
#[tauri::command]
pub async fn capture_trigger(app: AppHandle) -> Result<Option<String>, String> {
    Ok(crate::trigger_watch::capture(&app)
        .await
        .map(|t| t.to_string()))
}

#[tauri::command]
pub async fn cancel_trigger_capture(app: AppHandle) -> Result<(), String> {
    crate::trigger_watch::cancel_capture(&app);
    Ok(())
}

/// State of the all-window controls, asked by a window as it opens.
#[derive(Debug, Serialize)]
pub struct LensControls {
    pub paused: bool,
    /// The show-original hotkey is held.
    pub original: bool,
}

#[tauri::command]
pub async fn lens_controls(state: State<'_, AppState>) -> Result<LensControls, String> {
    Ok(LensControls {
        paused: state.lenses.paused(),
        original: state.lenses.original_held(),
    })
}

/// Read a continuously reading lens now, even when nothing changed.
/// Returns false when the lens is not reading continuously (the caller
/// then uses `capture_lens_now`).
#[tauri::command]
pub async fn refresh_lens(id: String, state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.lenses.kick(&id))
}

/// Shrink a lens window to `band`, a rect inside the range it observes
/// (`[x, y, w, h]`, physical pixels from the range's top-left corner).
/// Returns where the window was, for `restore_lens`.
#[tauri::command]
pub async fn fit_lens(
    id: String,
    band: [i32; 4],
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<lens_fit::Before, String> {
    lens_fit::fit(&app, &state.lenses, &id, band).map_err(|e| e.to_string())
}

/// Put a lens window back where it was before `fit_lens`.
#[tauri::command]
pub async fn restore_lens(
    id: String,
    before: lens_fit::Before,
    app: AppHandle,
) -> Result<(), String> {
    lens_fit::restore(&app, &id, before).map_err(|e| e.to_string())
}

/// Capture the observed rect of a lens window and run the full pipeline.
#[tauri::command]
pub async fn capture_lens_now(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CaptureFlowResult, String> {
    let lenses = state.lenses.clone();
    let pipeline = state.pipeline.clone();
    let app_clone = app.clone();
    let id_clone = id.clone();
    let options = lens::GrabOptions::of(&state.settings.snapshot()).once();
    let started = std::time::Instant::now();
    let (png, visible, known) = tokio::task::spawn_blocking(move || {
        lens::capture_lens(&app_clone, &lenses, &id_clone, options)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    let capture = started.elapsed();
    let (mut bundle, _) = pipeline
        .analyze_capture_known(png, Some(visible), &known)
        .await
        .map_err(|e| user_error::provider(&e, Capability::Ocr))?;
    // Kept with the history row next to the OCR and translation times.
    bundle.timing.capture_ms = crate::step_timing::ms(capture);
    if bundle.needs_translation() {
        let target = state
            .lenses
            .target_language(&id)
            .unwrap_or_else(|| state.settings.snapshot().subtitle.target_language.clone());
        pipeline
            .translate_capture_as(
                &mut bundle,
                &target,
                None,
                crate::pipeline::history_kind::LENS,
            )
            .await
            .map_err(|e| user_error::provider(&e, Capability::Translate))?;
    }
    // Lens captures must obey the same clipboard policy as the
    // regular ⌘⇧Space flow. Without this the user's auto_copy settings
    // would apply to ad-hoc captures but silently drop lens results.
    let clipboard_cfg = state.settings.snapshot().clipboard.clone();
    if let Some(src) = &bundle.source_text {
        clipboard::auto_copy(&app, clipboard::Kind::Source, src, &clipboard_cfg);
    }
    if let crate::providers::TaskOutput::Text(t) = &bundle.result.output {
        let kind = match bundle.intent {
            crate::providers::Intent::Qr => clipboard::Kind::Qr,
            _ => clipboard::Kind::Translation,
        };
        clipboard::auto_copy(&app, kind, t, &clipboard_cfg);
    }
    // Push the result to the lens-specific event channel so the lens
    // renderer updates in place.
    let _ = app.emit_to(
        tauri::EventTarget::WebviewWindow { label: id.clone() },
        "moonlens://lens-result",
        bundle.clone(),
    );
    Ok(bundle)
}

/* --------------------------- lifecycle / housekeeping --------------------------- */

#[tauri::command]
pub async fn list_notices() -> Result<Vec<crate::notices::Notice>, String> {
    Ok(crate::notices::list())
}

#[tauri::command]
pub async fn dismiss_notice(id: String) -> Result<(), String> {
    crate::notices::clear(&id);
    Ok(())
}

/// Problems found in config.toml, each with its proposed fix.
#[tauri::command]
pub async fn list_config_issues() -> Result<Vec<crate::settings::validate::Issue>, String> {
    Ok(crate::settings::validate::list())
}

/// Apply the proposed fixes of the given issues (all when `ids` is
/// empty). Returns how many changed config.toml.
#[tauri::command]
pub async fn apply_config_fixes(
    ids: Vec<String>,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let n = state.settings.apply_fixes(&ids).map_err(|e| {
        crate::user_error::coded(
            "error",
            tr!("ipc:could_not_fix_the_settings_e", e = format!("{:#}", e)),
        )
    })?;
    // A reload that left the settings unchanged does not broadcast;
    // re-check the chains anyway.
    state.pipeline.rebuild_providers();
    Ok(n)
}

/// Open an `http(s)` link (a decoded QR code) in the default browser. Only
/// ever called from a user click; nothing else is sent anywhere.
#[tauri::command]
pub async fn open_external_url(url: String, app: AppHandle) -> Result<(), String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(user_error::coded(
            "error",
            tr!("ipc:only_http_and_https_links_are_supported"),
        ));
    }
    tauri_plugin_opener::OpenerExt::opener(&app)
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Show the main window on an in-app page, e.g. the model downloads from
/// the "モデル準備" button.
#[tauri::command]
pub async fn open_main_route(path: String, app: AppHandle) -> Result<(), String> {
    if !path.starts_with('/') || path.contains("//") {
        return Err("invalid route".into());
    }
    crate::app::route_main(&app, &path);
    Ok(())
}

/// The main window's close button: hide to the tray, keep running.
#[tauri::command]
pub async fn hide_main(app: AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("main") {
        w.hide().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub async fn quit_app(app: AppHandle) -> Result<(), String> {
    app.exit(0);
    Ok(())
}

/// Where MoonLens keeps its files, for the settings screen and the
/// uninstall notes. Sizes are in bytes.
#[derive(Serialize)]
pub struct DataLocations {
    /// App version and build commit.
    pub version: String,
    pub config_dir: String,
    pub data_dir: String,
    pub models_dir: String,
    /// The user chose the models folder (`storage.models_dir`).
    pub models_dir_custom: bool,
    /// Log files (`moonlens.log`); attach them to bug reports.
    pub log_dir: String,
    pub models_bytes: u64,
    pub data_bytes: u64,
}

#[tauri::command]
pub async fn data_locations(app: AppHandle) -> Result<DataLocations, String> {
    let config_dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let models_dir = ocr_ocrs::default_models_dir().ok_or("no data dir")?;
    let (m, d) = (models_dir.clone(), data_dir.clone());
    let (models_bytes, data_bytes) =
        tokio::task::spawn_blocking(move || (dir_size(&m), dir_size(&d)))
            .await
            .map_err(|e| e.to_string())?;
    Ok(DataLocations {
        version: crate::build_version(),
        config_dir: config_dir.display().to_string(),
        data_dir: data_dir.display().to_string(),
        models_dir: models_dir.display().to_string(),
        models_dir_custom: crate::models_dir::custom().is_some(),
        log_dir: crate::log_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        models_bytes,
        // The models folder may live inside the data folder.
        data_bytes: if models_dir.starts_with(&data_dir) {
            data_bytes.saturating_sub(models_bytes)
        } else {
            data_bytes
        },
    })
}

/// Choose a folder for the models with the platform's folder picker.
/// `None` when the user cancels.
#[tauri::command]
pub async fn pick_models_dir(app: AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let dialog = app.dialog().clone();
    let start = ocr_ocrs::default_models_dir();
    let chosen = tokio::task::spawn_blocking(move || {
        let mut d = dialog.file();
        if let Some(dir) = start.as_ref().and_then(|d| d.parent()) {
            d = d.set_directory(dir);
        }
        d.blocking_pick_folder()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(dir) = chosen else { return Ok(None) };
    Ok(Some(
        dir.into_path()
            .map_err(|e| e.to_string())?
            .display()
            .to_string(),
    ))
}

/// What switching the models folder to `path` ("" = the built-in one)
/// would take, for the confirmation on the settings screen.
#[derive(Serialize)]
pub struct ModelsDirCheck {
    /// The folder as it will be used.
    pub path: String,
    /// Bytes a move copies.
    pub move_bytes: u64,
    /// The current folder holds files to move (or already in `path`).
    pub has_models: bool,
    /// Why `path` cannot be used at all.
    pub problem: Option<String>,
    /// Why the models cannot be moved there (switching still works).
    pub move_problem: Option<String>,
}

fn models_dir_target(path: &str) -> Result<PathBuf, String> {
    if path.trim().is_empty() {
        ocr_ocrs::builtin_models_dir().ok_or_else(|| "no data dir".to_string())
    } else {
        Ok(PathBuf::from(path.trim()))
    }
}

fn gb(n: u64) -> String {
    format!("{:.1} GB", n as f64 / 1_073_741_824.0)
}

fn models_dir_problem(p: crate::models_dir::Problem) -> String {
    use crate::models_dir::Problem;
    match p {
        Problem::Same => tr!("models-dir:same"),
        Problem::Nested => tr!("models-dir:nested"),
        Problem::NotAbsolute => tr!("models-dir:not_absolute"),
        Problem::Conflict(rel) => tr!("models-dir:conflict", name = rel.display()),
        Problem::LinkedFolder(rel) => tr!("models-dir:linked_folder", name = rel.display()),
        Problem::Unreadable(rel) => tr!("models-dir:unreadable", name = rel.display()),
        Problem::NoSpace { need, free } => {
            tr!("models-dir:no_space", need = gb(need), free = gb(free))
        }
    }
}

fn check_models_dir_blocking(from: &std::path::Path, to: &std::path::Path) -> ModelsDirCheck {
    use crate::models_dir as md;
    let mut out = ModelsDirCheck {
        path: to.display().to_string(),
        move_bytes: 0,
        has_models: false,
        problem: None,
        move_problem: None,
    };
    if let Err(p) = md::check_target(from, to) {
        out.problem = Some(models_dir_problem(p));
        return out;
    }
    match md::plan(from, to) {
        Ok(plan) => {
            out.move_bytes = plan.bytes();
            out.has_models = !plan.is_empty();
            let free = crate::providers::model_store::free_space(to);
            if let Err(p) = md::check_space(
                &plan,
                free,
                crate::providers::model_store::FREE_SPACE_MARGIN,
            ) {
                out.move_problem = Some(models_dir_problem(p));
            }
        }
        Err(p) => {
            out.has_models = true;
            out.move_problem = Some(models_dir_problem(p));
        }
    }
    out
}

#[tauri::command]
pub async fn check_models_dir(path: String) -> Result<ModelsDirCheck, String> {
    let from = ocr_ocrs::default_models_dir().ok_or("no data dir")?;
    let to = models_dir_target(&path)?;
    tokio::task::spawn_blocking(move || check_models_dir_blocking(&from, &to))
        .await
        .map_err(|e| e.to_string())
}

#[derive(Clone, Serialize)]
pub struct ModelsMoveProgress {
    pub copied: u64,
    pub total: u64,
}

/// Switch the models folder to `path` ("" = the built-in one). With
/// `move_models` the models are copied over first and the originals
/// deleted after the switch; progress arrives as
/// `moonlens://models-move-progress`. Returns how many originals could
/// not be deleted yet (they go at the next start).
#[tauri::command]
pub async fn change_models_dir(
    path: String,
    move_models: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    use crate::models_dir as md;
    let Some(_moving) = crate::providers::model_store::begin_move() else {
        return Err(tr!("models-dir:busy"));
    };
    let from = ocr_ocrs::default_models_dir().ok_or("no data dir")?;
    let to = models_dir_target(&path)?;
    md::check_target(&from, &to).map_err(models_dir_problem)?;
    // A move into the current folder may still owe deletions in the
    // folder before it; its record lives here and must not be lost.
    let f = from.clone();
    let pending = tokio::task::spawn_blocking(move || {
        md::finish_pending(&f);
        md::has_pending(&f)
    })
    .await
    .map_err(|e| e.to_string())?;
    if pending {
        return Err(tr!("models-dir:pending_cleanup"));
    }
    let (mut made, mut moved) = (Vec::new(), Vec::new());
    if move_models {
        let (f, t) = (from.clone(), to.clone());
        let emitter = app.clone();
        (made, moved) = tokio::task::spawn_blocking(move || -> Result<_, String> {
            let plan = md::plan(&f, &t).map_err(models_dir_problem)?;
            let free = crate::providers::model_store::free_space(&t);
            md::check_space(
                &plan,
                free,
                crate::providers::model_store::FREE_SPACE_MARGIN,
            )
            .map_err(models_dir_problem)?;
            let last = std::sync::atomic::AtomicU64::new(u64::MAX);
            let made = md::copy(&plan, &f, &t, &|copied, total| {
                // One event per percent.
                let pct = copied.saturating_mul(100) / total.max(1);
                if last.swap(pct, std::sync::atomic::Ordering::Relaxed) != pct {
                    let _ = emitter.emit(
                        "moonlens://models-move-progress",
                        ModelsMoveProgress { copied, total },
                    );
                }
            })
            .map_err(|e| tr!("models-dir:move_failed", e = e))?;
            let moved = plan.moved();
            md::write_marker(&f, &t, &moved).map_err(|e| {
                md::discard(&made);
                tr!("models-dir:move_failed", e = e)
            })?;
            Ok((made, moved))
        })
        .await
        .map_err(|e| e.to_string())??;
    }
    let mut next = (*state.settings.snapshot()).clone();
    next.storage.models_dir = if path.trim().is_empty() {
        String::new()
    } else {
        to.display().to_string()
    };
    if move_models {
        // Models picked by path from the old folder move along.
        for cfg in next.providers.configs.values_mut() {
            md::rebase_paths(cfg, &from, &to);
        }
    }
    if !move_models {
        // A record found there is not from this move: never act on it.
        let _ = std::fs::remove_file(to.join(md::MOVED_FROM_MARKER));
    }
    if let Err(e) = state.settings.save(next) {
        if move_models {
            // The originals stay in use: drop the copies again.
            md::discard(&made);
            let _ = std::fs::remove_file(to.join(md::MOVED_FROM_MARKER));
        }
        return Err(e.to_string());
    }
    md::apply(&state.settings.snapshot().storage.models_dir);
    // Engines that read the old folder are rebuilt on the new one.
    state.pipeline.rebuild_providers();
    if !move_models {
        return Ok(0);
    }
    let zero = std::time::Duration::ZERO;
    for holder in crate::loaded_models::holders() {
        holder.unload_idle(zero);
    }
    tokio::task::spawn_blocking(move || {
        let left = md::remove_originals(&from, &to, &moved);
        if left == 0 {
            let _ = std::fs::remove_file(to.join(md::MOVED_FROM_MARKER));
        }
        left
    })
    .await
    .map_err(|e| e.to_string())
}

fn dir_size(p: &std::path::Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else {
        return 0;
    };
    rd.filter_map(|e| e.ok())
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

/// Model files left behind by earlier versions (no longer in the catalog)
/// or by an abandoned download of one.
#[tauri::command]
pub async fn list_orphan_llm_files() -> Result<Vec<llm_models::OrphanFile>, String> {
    Ok(llm_models::orphans(&llm_dir()?))
}

#[tauri::command]
pub async fn delete_orphan_llm_file(name: String) -> Result<(), String> {
    let dir = llm_dir()?;
    tokio::task::spawn_blocking(move || llm_models::remove_orphan(&dir, &name))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_args_history_is_optional() {
        let a: TranslateArgs =
            serde_json::from_str(r#"{"text":"x","source_language":"auto","target_language":"ja"}"#)
                .unwrap();
        assert!(a.history.is_empty());
        let a: TranslateArgs = serde_json::from_str(
            r#"{"text":"x","source_language":"auto","target_language":"ja","history":[["Theme","テーマ"]]}"#,
        )
        .unwrap();
        assert_eq!(a.history, vec![("Theme".to_string(), "テーマ".to_string())]);
    }

    #[test]
    fn translate_context_keeps_the_latest_history_within_budget() {
        let line = "a".repeat(1000);
        let history: Vec<(String, String)> = (0..10)
            .map(|i| (format!("{i}{line}"), line.clone()))
            .collect();
        let ctx = translate_context(history);
        assert!(ctx.reference.is_none());
        let cost: usize = ctx
            .history
            .iter()
            .map(|(s, t)| crate::translate_plan::cost(s) + crate::translate_plan::cost(t))
            .sum();
        assert!(cost <= crate::translate_plan::HISTORY);
        assert!(ctx.history.last().unwrap().0.starts_with('9'));
        assert!(translate_context(vec![]).is_empty());
    }

    #[test]
    fn document_pdf_body_splits_into_meta_and_pdf() {
        let json = br#"{"name":"report.ja.pdf","source":null}"#;
        let mut body = (json.len() as u32).to_le_bytes().to_vec();
        body.extend_from_slice(json);
        body.extend_from_slice(b"%PDF-1.7 ...");
        let (meta, pdf) = split_document_pdf(&body).unwrap();
        assert_eq!(meta.name, "report.ja.pdf");
        assert!(meta.source.is_none());
        assert_eq!(pdf, b"%PDF-1.7 ...");
        // 短い本文・PDF 以外は拒否
        assert!(split_document_pdf(&body[..3]).is_err());
        let mut bad = body[..4 + json.len()].to_vec();
        bad.extend_from_slice(b"GIF89a");
        assert!(split_document_pdf(&bad).is_err());
    }
}

#[cfg(test)]
mod image_file_tests {
    use super::is_image_path;
    use std::path::Path;

    #[test]
    fn only_image_extensions_are_read() {
        assert!(is_image_path(Path::new("/tmp/shot.PNG")));
        assert!(is_image_path(Path::new("C:\\photos\\menu.jpeg")));
        assert!(is_image_path(Path::new("a.webp")));
        assert!(!is_image_path(Path::new("/home/u/.ssh/id_ed25519")));
        assert!(!is_image_path(Path::new("notes.txt")));
        assert!(!is_image_path(Path::new("png")));
    }
}

fn image_too_large() -> String {
    tr!("common:image_too_large_limit_40_mb")
}

/// Disk-full message for a download that needs `need` bytes with `free` left.
fn not_enough_space(need: u64, free: u64) -> String {
    tr!(
        "ipc:not_enough_free_space_need_gb_needed",
        need = format!("{:.1}", need as f64 / 1e9),
        free = format!("{:.1}", free as f64 / 1e9)
    )
}
