//! Tauri application wiring.

use std::sync::Arc;

use anyhow::Result;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Listener, Manager,
};

use crate::tr;
use crate::{
    hotkey, ipc,
    lens::{LensRegistry, LensRegistryHandle},
    pipeline::Pipeline,
    plugins::PluginRegistry,
    settings::{SettingsStore, Watcher},
    storage::Storage,
    subtitle::SubtitleService,
};

macro_rules! all_commands {
    () => {
        tauri::generate_handler![
            ipc::get_settings,
            ipc::set_settings,
            ipc::get_settings_schema,
            ipc::get_default_settings,
            ipc::list_plugins,
            ipc::set_plugin_enabled,
            ipc::install_plugin_from_path,
            ipc::pick_and_install_plugin,
            ipc::check_plugin_updates,
            ipc::run_translate,
            ipc::record_translation,
            ipc::run_ocr,
            ipc::run_intent,
            ipc::run_qr,
            ipc::run_explain,
            ipc::run_reverse_image_search,
            ipc::capture_region_cmd,
            ipc::translate_image,
            ipc::read_image_file,
            ipc::translate_document_page,
            ipc::read_pdf_file,
            ipc::install_ocr_models,
            ipc::ocr_models_status,
            ipc::ocr_scripts_status,
            ipc::install_ocr_script,
            ipc::delete_ocr_script,
            ipc::list_llm_models,
            ipc::install_llm_model,
            ipc::accept_license,
            ipc::set_file_split,
            ipc::cancel_llm_download,
            ipc::delete_llm_model,
            ipc::select_llm_model,
            ipc::list_asr_models,
            ipc::install_asr_model,
            ipc::cancel_asr_download,
            ipc::delete_asr_model,
            ipc::select_asr_model,
            ipc::align_model_status,
            ipc::install_align_model,
            ipc::cancel_align_download,
            ipc::delete_align_model,
            ipc::align_texts,
            ipc::show_main,
            ipc::window_ready,
            ipc::lens_spare_wait,
            ipc::toggle_subtitle,
            ipc::subtitle_state,
            ipc::stop_subtitle,
            ipc::block_subtitle_phrase,
            ipc::start_subtitle,
            ipc::start_conversation,
            ipc::open_subtitle_window,
            ipc::close_subtitle_window,
            ipc::set_subtitle_source,
            ipc::subtitle_session,
            ipc::set_subtitle_language,
            ipc::set_subtitle_mouse,
            ipc::list_audio_apps,
            ipc::list_microphones,
            ipc::get_onboarding_status,
            ipc::get_system_profile,
            ipc::complete_setup,
            ipc::mark_macos_permissions_reviewed,
            ipc::open_macos_privacy_pane,
            ipc::macos_permissions_snapshot,
            ipc::macos_request_screen_capture,
            ipc::open_lens,
            ipc::set_lens_language,
            ipc::set_lens_read_mode,
            ipc::set_lens_interactive,
            ipc::set_lens_operate,
            ipc::set_lens_pointer,
            ipc::set_lens_text_dock,
            ipc::close_lens_window,
            ipc::list_lens_windows,
            crate::attach::list_attach_targets,
            crate::attach::list_window_apps,
            crate::attach::attach_window,
            crate::attach::detach_window,
            crate::attach::window_attachment,
            crate::attach::set_window_pin,
            crate::auto_hide::toggle_auto_hide_title_bar,
            crate::layout_sets::list_layout_sets,
            crate::layout_sets::save_layout_set,
            crate::layout_sets::update_layout_set,
            crate::layout_sets::delete_layout_set,
            crate::layout_sets::put_layout_set,
            crate::layout_sets::restore_layout_set,
            crate::layout_sets::set_lens_view,
            crate::stream::stream_state,
            crate::stream::set_stream,
            crate::stream::set_stream_paint,
            crate::speech::speak,
            crate::speech::stop_speaking,
            crate::speech::list_voices,
            ipc::set_lens_insets,
            ipc::set_lens_continuous,
            ipc::refresh_lens,
            ipc::toggle_lens_pause,
            ipc::trigger_supported,
            ipc::capture_trigger,
            ipc::cancel_trigger_capture,
            ipc::lens_controls,
            ipc::fit_lens,
            ipc::restore_lens,
            ipc::capture_lens_now,
            ipc::list_history,
            ipc::delete_history_entry,
            ipc::restore_history_entry,
            ipc::get_subtitle_record,
            ipc::export_history_entries,
            ipc::pick_input_files,
            ipc::start_file_subtitle,
            ipc::cancel_file_subtitle,
            ipc::resume_file_subtitle,
            ipc::remove_file_subtitle,
            ipc::file_subtitle_status,
            ipc::export_file_subtitle,
            ipc::export_document_text,
            ipc::export_document_pdf,
            ipc::get_history_entry,
            ipc::burn_file_subtitle,
            ipc::ffmpeg_status,
            ipc::pick_ffmpeg,
            ipc::set_ffmpeg_path,
            ipc::cancel_burn_file_subtitle,
            ipc::file_subtitle_cues,
            ipc::clear_file_subtitle,
            ipc::open_history_file,
            ipc::file_subtitle_media,
            ipc::clear_history,
            ipc::translation_cache_usage,
            ipc::perf_sample,
            ipc::export_diagnostics,
            ipc::loaded_models,
            ipc::release_models,
            ipc::clear_translation_cache,
            ipc::translation_cache_bypassed,
            ipc::set_translation_cache_bypassed,
            ipc::list_notices,
            ipc::dismiss_notice,
            ipc::list_config_issues,
            ipc::apply_config_fixes,
            ipc::open_external_url,
            ipc::open_main_route,
            ipc::hide_main,
            ipc::quit_app,
            ipc::data_locations,
            ipc::pick_models_dir,
            ipc::check_models_dir,
            ipc::change_models_dir,
            ipc::list_orphan_llm_files,
            ipc::delete_orphan_llm_file,
        ]
    };
}

/// Application-wide shared state. Kept as `Arc` fields so handles can be
/// cheaply cloned into async tasks and Tauri commands.
pub struct AppState {
    pub settings: Arc<SettingsStore>,
    pub storage: Arc<Storage>,
    pub plugins: Arc<PluginRegistry>,
    pub pipeline: Arc<Pipeline>,
    pub subtitle: Arc<SubtitleService>,
    /// Click-through of the subtitle windows.
    pub subtitle_mouse: crate::subtitle_mouse::Windows,
    pub file_subtitle: Arc<crate::file_subtitle::FileSubtitleService>,
    /// ファイル単位の文書の履歴（ファイル翻訳の PDF）。
    pub documents: crate::document_record::DocumentRecords,
    /// ファイル翻訳で読み込んだファイルの読込時の同一性の目安（履歴の保存用）。
    pub read_stamps: crate::history_file::ReadStamps,
    pub lenses: LensRegistryHandle,
    pub speech: Arc<crate::speech::SpeechService>,
    /// Background watcher that re-reads `config.toml` when the user
    /// edits it outside of the app. Held here so its thread stays alive
    /// for the lifetime of the Tauri AppHandle.
    pub _settings_watcher: Watcher,
}

/// Command-line flag for launching straight to the tray (e.g. from a
/// login item). Without it every launch shows the main window, so a user
/// who starts the app always sees it start.
pub const START_HIDDEN_FLAG: &str = "--hidden";

pub fn build() -> Result<()> {
    tauri::Builder::default()
        // Must be the first plugin: a second launch hands over to the
        // running instance and exits before anything else starts.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // A second launch exits and hands over to this (older) process.
            tracing::info!("second launch redirected to the running instance");
            show_main_window(app);
        }))
        .plugin(crate::app_icon::plugin())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();
            crate::notices::attach(&handle);
            crate::i18n::apply(&SettingsStore::peek_ui_language(&handle));
            let settings = Arc::new(SettingsStore::load_or_default(&handle)?);
            crate::apply_log_level(settings.snapshot().developer.log_level);
            crate::i18n::apply(&settings.snapshot().appearance.ui_language);
            crate::models_dir::apply(&settings.snapshot().storage.models_dir);
            // First run: the main window opens on the setup wizard
            // directly (decided while the splash is up, so home never
            // shows first).
            crate::setup::set_pending(crate::ipc::needs_setup(&settings.snapshot()));
            create_main_window(app)?;
            // Originals a move could not delete while they were loaded.
            std::thread::spawn(|| {
                if let Some(dir) = crate::providers::ocr_ocrs::default_models_dir() {
                    crate::models_dir::finish_pending(&dir);
                }
            });
            let settings_watcher = Watcher::spawn(settings.clone())?;
            // Wire disk reloads to the parts of the app that need to
            // react (providers + hotkeys). `subscribe` returns a fresh
            // receiver each call so this does not starve any other
            // subscriber.
            // Before subscribing: a login item the OS switched off turns
            // the setting off here, and that save needs no reaction.
            crate::autostart::sync_at_startup(&settings);
            let mut launch_at_login = settings.snapshot().startup.launch_at_login;
            let reload_handle = handle.clone();
            let mut reload_rx = settings.subscribe();
            let mut previous = settings.snapshot();
            tauri::async_runtime::spawn(async move {
                while let Ok(snapshot) = reload_rx.recv().await {
                    // Screen layout only (file translation split): windows
                    // follow it, services stay untouched (no provider
                    // rebuild, warm-up or hotkey re-registration).
                    let layout_only = crate::settings::layout_only_change(&previous, &snapshot);
                    previous = snapshot.clone();
                    if layout_only {
                        let _ = reload_handle.emit("moonlens://settings-changed", &*snapshot);
                        continue;
                    }
                    crate::apply_log_level(snapshot.developer.log_level);
                    crate::models_dir::apply(&snapshot.storage.models_dir);
                    let auto_hide_switched = reload_handle
                        .try_state::<Arc<crate::auto_hide::Mode>>()
                        .is_some_and(|m| m.apply(&snapshot.appearance));
                    if crate::i18n::apply(&snapshot.appearance.ui_language) {
                        retitle(&reload_handle);
                    } else if auto_hide_switched {
                        // The tray shows the mode with a check mark.
                        refresh_tray(&reload_handle);
                    }
                    if snapshot.startup.launch_at_login != launch_at_login {
                        launch_at_login = snapshot.startup.launch_at_login;
                        crate::autostart::sync_on_change(launch_at_login);
                    }
                    // Let every window (overlay, subtitle, lens) apply theme
                    // or font changes, whether saved here or edited on disk.
                    let _ = reload_handle.emit("moonlens://settings-changed", &*snapshot);
                    let state = reload_handle.state::<AppState>();
                    crate::lens::apply_capture_visibility(&reload_handle, &state.lenses);
                    if let Err(e) = state.storage.apply_retention(
                        snapshot.storage.retention_days,
                        snapshot.storage.max_entries,
                    ) {
                        tracing::warn!("history retention failed: {e}");
                    }
                    state.inner().pipeline.rebuild_providers();
                    if !snapshot.developer.enabled {
                        state.inner().pipeline.set_translation_cache_bypassed(false);
                    }
                    let pipeline = state.inner().pipeline.clone();
                    tauri::async_runtime::spawn(async move { pipeline.warm_up().await });
                    if let Err(e) = hotkey::reapply(&reload_handle) {
                        tracing::warn!("hotkey reapply after settings reload: {e}");
                    }
                }
            });
            let storage = Arc::new(Storage::open_or_recover(&handle)?);
            {
                // The history page reloads its list on this event.
                let emit_handle = handle.clone();
                storage.set_on_change(move || {
                    let _ = tauri::Emitter::emit(&emit_handle, "moonlens://history-changed", ());
                });
            }
            {
                // History written before the retention settings changed.
                let st = settings.snapshot();
                if let Err(e) =
                    storage.apply_retention(st.storage.retention_days, st.storage.max_entries)
                {
                    tracing::warn!("history retention failed: {e}");
                }
            }
            let plugins = Arc::new(PluginRegistry::load(&handle, settings.clone())?);
            let pipeline = Arc::new(Pipeline::new(
                settings.clone(),
                storage.clone(),
                plugins.clone(),
            ));
            let llm_loading = pipeline.preload_local_llm();
            // Forward LLM streaming chunks to the webviews (file
            // translation renders tokens in real time).
            {
                let emit_handle = handle.clone();
                pipeline.set_chunk_sink(Some(Arc::new(move |delta, done| {
                    let _ = tauri::Emitter::emit(
                        &emit_handle,
                        "moonlens://translate-chunk",
                        crate::pipeline::TranslateChunk { delta, done },
                    );
                })));
            }
            {
                let pipeline = pipeline.clone();
                tauri::async_runtime::spawn(async move {
                    pipeline.warm_up().await;
                    // The first window translation should not wait for
                    // the recogniser. After the translation model, so
                    // that its loading does not skew the measurement of
                    // the OCR backends.
                    if let Some(loading) = llm_loading {
                        let _ = tauri::async_runtime::spawn_blocking(move || loading.join()).await;
                    }
                    pipeline.preload_ocr();
                });
            }
            let subtitle = Arc::new(SubtitleService::new(
                settings.clone(),
                pipeline.clone(),
                storage.clone(),
            ));
            let file_subtitle = Arc::new(crate::file_subtitle::FileSubtitleService::new(
                settings.clone(),
                pipeline.clone(),
                storage.clone(),
            ));
            let lenses: LensRegistryHandle = Arc::new(LensRegistry::new());

            crate::model_idle::spawn(
                settings.clone(),
                pipeline.clone(),
                lenses.clone(),
                subtitle.clone(),
            );

            // A hotkey another app already owns must not stop MoonLens
            // from starting; the others still register.
            if let Err(e) = hotkey::register_all(&handle, settings.clone()) {
                tracing::warn!("{e}");
            }
            app.manage(crate::attach::Handle::default());
            app.manage(crate::screen_text::Handle::system());
            app.manage(Arc::new(crate::auto_hide::Mode::new(
                &settings.snapshot().appearance,
            )));
            let layout_sets = crate::layout_sets::LayoutSets::open(&storage.data_dir);
            app.manage(layout_sets.clone());
            app.manage(crate::stream::Handle::default());
            app.manage(AppState {
                settings,
                storage,
                plugins,
                pipeline,
                subtitle,
                subtitle_mouse: Default::default(),
                file_subtitle,
                documents: Default::default(),
                read_stamps: Default::default(),
                lenses,
                speech: Arc::new(crate::speech::SpeechService::new(handle.clone())),
                _settings_watcher: settings_watcher,
            });
            crate::layout_sets::watch(&handle, &layout_sets);
            // After the layout sets: the menu lists them.
            if let Err(e) = build_tray(&handle) {
                // Some Linux desktops have no tray; the main window and
                // the hotkeys still work.
                tracing::warn!("tray unavailable: {e}");
            }
            {
                let tray_handle = handle.clone();
                handle.listen(crate::layout_sets::EVENT, move |_| {
                    refresh_tray(&tray_handle)
                });
            }
            crate::startup::setup_done(&handle);
            Ok(())
        })
        .on_window_event(|window, event| {
            // The main window has no title bar of its own; closing it
            // (Alt+F4, Cmd+W, the close button) hides it to the tray
            // instead of destroying it, so the tray and hotkeys can bring
            // it back. Quit is in the tray menu and the command palette.
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
                // Files dropped on the main window open in ファイル翻訳
                // (the page listens). Logged, as an OS that withholds the
                // drop (an app run as administrator gets none from
                // Explorer) otherwise leaves no trace.
                if let tauri::WindowEvent::DragDrop(drop) = event {
                    match drop {
                        tauri::DragDropEvent::Enter { paths, .. } => {
                            tracing::info!("file drag entered: {} file(s)", paths.len())
                        }
                        tauri::DragDropEvent::Drop { paths, .. } => {
                            tracing::info!("files dropped: {}", paths.len())
                        }
                        _ => {}
                    }
                }
                // Coming back to the app after a while: the translation
                // model may have been freed (see `model_idle`).
                if let tauri::WindowEvent::Focused(true) = event {
                    if let Some(state) = window.app_handle().try_state::<AppState>() {
                        state.pipeline.preload_local_llm();
                    }
                }
            }
            // A window that is gone must not go on speaking.
            if let tauri::WindowEvent::Destroyed = event {
                if let Some(state) = window.app_handle().try_state::<AppState>() {
                    state.speech.cancel(window.label());
                }
            }
            // A subtitle window closing by itself (Alt+F4; its × button
            // goes through `close_subtitle_window`): stop its recognition.
            if crate::subtitle::is_window(window.label()) {
                if let tauri::WindowEvent::CloseRequested { .. } = event {
                    let app = window.app_handle();
                    if let Some(state) = app.try_state::<AppState>() {
                        state.subtitle.forget(app, window.label());
                    }
                }
            }
        })
        .invoke_handler(all_commands!())
        .run(tauri::generate_context!())?;
    Ok(())
}

/// Menu id prefix of the tray's "restore layout set" entries.
const TRAY_LAYOUT_PREFIX: &str = "layout:";

/// Tray menu in the current display language. Same features as the
/// home dial and the command palette: window translation (and its
/// layout sets), audio translation (and conversation), file and text
/// translation, history, settings.
fn tray_menu(app: &AppHandle) -> Result<Menu<tauri::Wry>> {
    use tauri::menu::{IsMenuItem, PredefinedMenuItem, Submenu};
    let item = |id: &str, text: String| MenuItem::with_id(app, id, text, true, None::<&str>);
    let sep = || PredefinedMenuItem::separator(app);

    let open = item("open", tr!("app:show_moonlens"))?;
    let window = item("window", tr!("common:window_translation"))?;
    let pause = item("pause", tr!("common:window_translation_pause_resume"))?;
    let layouts = Submenu::with_id(app, "layouts", tr!("settings:layout_sets"), true)?;
    layouts.append(&item(
        "layout-save",
        tr!("command-palette:save_layout_set"),
    )?)?;
    let saved = app
        .try_state::<crate::layout_sets::Handle>()
        .map(|sets| crate::layout_sets::names(&sets))
        .unwrap_or_default();
    if !saved.is_empty() {
        layouts.append(&sep()?)?;
        for (id, name) in saved {
            layouts.append(&item(&format!("{TRAY_LAYOUT_PREFIX}{id}"), name)?)?;
        }
    }
    let subtitle = item("subtitle", tr!("common:audio_translation_start_stop"))?;
    let conversation = item("conversation", tr!("command-palette:start_conversation"))?;
    let auto_hide_on = app
        .try_state::<Arc<crate::auto_hide::Mode>>()
        .is_some_and(|m| m.on());
    let auto_hide = tauri::menu::CheckMenuItem::with_id(
        app,
        "auto-hide",
        tr!("settings:auto_hide_title_bar"),
        true,
        auto_hide_on,
        None::<&str>,
    )?;
    let file = item("file", tr!("common:file_translation"))?;
    let text = item("text", tr!("common:text_translation"))?;
    let history = item("history", tr!("common:history"))?;
    let settings = item("settings", tr!("common:settings"))?;
    let plugins = item("plugins", tr!("common:extensions"))?;
    let quit = item("quit", tr!("app:quit"))?;
    let (sep1, sep2, sep3, sep4, sep5) = (sep()?, sep()?, sep()?, sep()?, sep()?);

    let mut items: Vec<&dyn IsMenuItem<tauri::Wry>> = vec![
        &open,
        &sep1,
        &window,
        &pause,
        &layouts,
        &sep2,
        &subtitle,
        &conversation,
        &sep3,
        &auto_hide,
        &sep5,
        &file,
        &text,
        &history,
        &settings,
    ];
    // Extensions entry: hidden while the plugin subsystem is off.
    if crate::plugins::PLUGINS_ENABLED {
        items.push(&plugins);
    }
    items.extend([&sep4 as &dyn IsMenuItem<tauri::Wry>, &quit]);
    Ok(Menu::with_items(app, &items)?)
}

/// What a tray menu entry does, by its menu id.
#[derive(Debug, PartialEq, Eq)]
enum TrayAction {
    Show,
    OpenWindow,
    TogglePause,
    SaveLayout,
    RestoreLayout(String),
    ToggleSubtitle,
    Conversation,
    /// Auto-hide of the translation windows' title bars on / off.
    ToggleAutoHide,
    /// Main window on this route.
    Route(&'static str),
    Quit,
}

impl TrayAction {
    fn parse(id: &str) -> Option<Self> {
        Some(match id {
            "open" => Self::Show,
            "window" => Self::OpenWindow,
            "pause" => Self::TogglePause,
            "layout-save" => Self::SaveLayout,
            "subtitle" => Self::ToggleSubtitle,
            "conversation" => Self::Conversation,
            "auto-hide" => Self::ToggleAutoHide,
            "file" => Self::Route("/file/"),
            "text" => Self::Route("/translate/"),
            "history" => Self::Route("/history/"),
            "settings" => Self::Route("/settings/"),
            "plugins" => Self::Route("/settings/#section-plugins"),
            "quit" => Self::Quit,
            other => Self::RestoreLayout(other.strip_prefix(TRAY_LAYOUT_PREFIX)?.to_string()),
        })
    }

    fn run(self, app: &AppHandle) {
        match self {
            Self::Show => show_main_window(app),
            Self::OpenWindow => crate::lens::open_new(app),
            Self::TogglePause => {
                let state = app.state::<AppState>();
                crate::lens::toggle_pause(app, &state.lenses);
            }
            Self::SaveLayout => crate::layout_sets::from_tray(app, None),
            Self::RestoreLayout(id) => crate::layout_sets::from_tray(app, Some(id)),
            Self::ToggleSubtitle => app.state::<AppState>().subtitle.toggle_checked(app),
            Self::Conversation => start_conversation_from_tray(app),
            Self::ToggleAutoHide => {
                // The check mark follows the saved setting (settings
                // subscriber), also when the save fails.
                if let Err(e) = crate::auto_hide::toggle(&app.state::<AppState>().settings) {
                    tracing::warn!("auto-hide toggle: {e:#}");
                    refresh_tray(app);
                }
            }
            Self::Route(path) => route_main(app, path),
            Self::Quit => app.exit(0),
        }
    }
}

/// Rebuild the tray menu (display language or layout sets changed).
fn refresh_tray(app: &AppHandle) {
    if let Some(tray) = app.tray_by_id("moonlens-tray") {
        match tray_menu(app) {
            Ok(menu) => {
                let _ = tray.set_menu(Some(menu));
            }
            Err(e) => tracing::warn!("tray menu rebuild failed: {e}"),
        }
    }
}

/// 対面会話 from the tray: a failure shows on the main window.
fn start_conversation_from_tray(app: &AppHandle) {
    const NOTICE: &str = "conversation_tray";
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let subtitle = app.state::<AppState>().subtitle.clone();
        match subtitle.start_conversation(&app).await {
            Ok(()) => crate::notices::clear(NOTICE),
            Err(coded) => {
                let (code, message) = coded.split_once('|').unwrap_or(("error", &coded));
                let route = (code == "model_missing").then_some("/settings/#section-model-asr");
                crate::notices::push(
                    NOTICE,
                    tr!("common:audio_translation_message", message = message),
                    route,
                );
                route_main(&app, route.unwrap_or("/"));
            }
        }
    });
}

/// Re-word the tray menu and the audio translation windows' titles after
/// the display language changed. Window contents follow
/// `moonlens://settings-changed`; translation windows have no visible
/// title (frameless, off the taskbar) and take the language when opened.
fn retitle(app: &AppHandle) {
    refresh_tray(app);
    let title = crate::subtitle::window_title();
    for (label, w) in app.webview_windows() {
        if crate::subtitle::is_window(&label) {
            let _ = w.set_title(&title);
        }
    }
}

fn build_tray(app: &AppHandle) -> Result<()> {
    let menu = tray_menu(app)?;

    TrayIconBuilder::with_id("moonlens-tray")
        .tooltip("MoonLens")
        .menu(&menu)
        .icon(
            // The small-size entry: the default window icon is the large one,
            // which the shell would shrink and blur (`app_icon`).
            crate::app_icon::small_image()
                .or_else(|| app.default_window_icon().cloned())
                .unwrap_or_else(|| {
                    // Fall back to a 1x1 so the tray still appears on platforms
                    // that require a non-null icon.
                    tauri::image::Image::new_owned(vec![0, 0, 0, 0], 1, 1)
                }),
        )
        .on_menu_event(move |app, event| {
            if let Some(action) = TrayAction::parse(event.id.as_ref()) {
                action.run(app);
            }
        })
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

/// The main window, from its entry in `tauri.conf.json` (`create: false`)
/// with the start page decided by [`crate::setup::start_path`].
fn create_main_window(app: &tauri::App) -> Result<()> {
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("main window missing from tauri.conf.json"))?;
    config.url = tauri::WebviewUrl::App(crate::setup::start_path().into());
    tauri::WebviewWindowBuilder::from_config(app, &config)?.build()?;
    Ok(())
}

pub(crate) fn show_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Show the main window on `path` (e.g. `/history/` or
/// `/settings/#section-models`). The layout navigates client-side, so the
/// settings screen can still keep unsaved edits.
pub(crate) fn route_main(app: &AppHandle, path: &str) {
    // Until the setup wizard is finished it is the only screen.
    if !crate::setup::pending() {
        let _ = app.emit_to("main", "moonlens://navigate", path);
    }
    show_main_window(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Menu ids of [`tray_menu`] (the layout set entries aside).
    const TRAY_IDS: &[&str] = &[
        "open",
        "window",
        "pause",
        "layout-save",
        "subtitle",
        "conversation",
        "auto-hide",
        "file",
        "text",
        "history",
        "settings",
        "plugins",
        "quit",
    ];

    #[test]
    fn every_tray_entry_has_an_action() {
        for id in TRAY_IDS {
            assert!(TrayAction::parse(id).is_some(), "no action for {id}");
        }
        let src = include_str!("app.rs");
        let menu = &src[src.find("fn tray_menu").unwrap()..src.find("fn refresh_tray").unwrap()];
        for id in TRAY_IDS {
            assert!(menu.contains(&format!("\"{id}\"")), "{id} not in the menu");
        }
    }

    #[test]
    fn layout_entries_restore_their_set() {
        assert_eq!(
            TrayAction::parse("layout:set-1a-0"),
            Some(TrayAction::RestoreLayout("set-1a-0".into()))
        );
        assert_eq!(TrayAction::parse("capture"), None);
        assert_eq!(TrayAction::parse("layout"), None);
    }

    #[test]
    fn routes_are_pages_of_the_main_window() {
        // Main-window pages live in the `(main)` route group (no URL segment).
        let routes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/routes/(main)");
        for id in TRAY_IDS {
            if let Some(TrayAction::Route(path)) = TrayAction::parse(id) {
                let page = path.trim_matches('/').split(['/', '#']).next().unwrap();
                assert!(routes.join(page).join("+page.svelte").exists(), "{path}");
            }
        }
    }
}
