//! The Tauri app: the window, the plugins, and the commands that expose `shirei_core` to the UI.

mod appearance;
mod background;
mod config;
mod entries;
mod icons;
mod library;
mod registry;
mod runs;
mod search_bar;
mod shell;
mod tray;
mod virtual_folders;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use shirei_core::app_info::AppInfo;
use shirei_core::config::ConfigStore;
use shirei_core::database::Database;
use shirei_core::history::{History, HistoryRecorder};
use shirei_core::icons::IconCache;
use shirei_core::index::Index;
use shirei_core::registry::apply::RegistryFiles;
use shirei_core::registry::view::LiveRegistry;
use shirei_core::runner::{RunInfo, RunManager};
use shirei_core::settings::{SettingsStore, UpdateMode, WhatsNewSettings};
use shirei_core::windows_build::windows_build;
use tauri::utils::config::AppDirectoriesOverride;
use tauri::{AppHandle, Manager, RunEvent, State, WebviewWindow, WindowEvent};
use tauri_plugin_fuzen_notifications::FuzenNotificationsExt;
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

/// How long the hidden main window waits for the UI to show it before showing itself, so a UI that fails to start
/// still leaves a window on screen.
const SHOW_WINDOW_FALLBACK_DELAY: Duration = Duration::from_secs(3);

/// Whether this is Shirei Dev, which runs beside the daily app with its own data, and never starts with Windows.
pub const IS_DEV_BUILD: bool = tauri_plugin_fuzen_dev::is_dev_build!();

/// Tauri application identifier used for release AppData storage.
const APP_IDENTIFIER: &str = "io.github.fuzen777.shirei";

/// Tauri application identifier used for Shirei Dev (kept isolated from release AppData).
const DEV_APP_IDENTIFIER: &str = "io.github.fuzen777.shirei.dev";

/// Resolved data folder for the running build.
struct DataFolder {
    path: PathBuf,
}

/// Install status and data-location metadata shared between `app_info` and `move_data_location`.
struct DataLocationMeta {
    other_data_folder: PathBuf,
    data_location: fuzen_launch::DataLocationKind,
    install_status: fuzen_launch::InstallStatus,
    can_use_local_data: bool,
}

fn install_status_key(status: fuzen_launch::InstallStatus) -> &'static str {
    match status {
        fuzen_launch::InstallStatus::Installed => "installed",
        fuzen_launch::InstallStatus::Portable => "portable",
        fuzen_launch::InstallStatus::OrphanedInstall => "orphanedInstall",
        fuzen_launch::InstallStatus::Other => "other",
    }
}

fn data_location_key(location: fuzen_launch::DataLocationKind) -> &'static str {
    match location {
        fuzen_launch::DataLocationKind::Local => "local",
        fuzen_launch::DataLocationKind::AppData => "appdata",
    }
}

fn real_app_data_dir() -> Option<PathBuf> {
    fuzen_launch::local_app_data_dir()
        .ok()
        .map(|dir| dir.join(APP_IDENTIFIER))
}

fn dev_app_data_dir() -> Option<PathBuf> {
    fuzen_launch::local_app_data_dir()
        .ok()
        .map(|dir| dir.join(DEV_APP_IDENTIFIER))
}

fn move_data_options() -> fuzen_launch::DataMoveOptions {
    fuzen_launch::DataMoveOptions {
        webview_folders: vec!["EBWebView".into(), "WebView".into()],
        excluded_top_level_dirs: vec!["EBWebView".into(), "WebView".into()],
        ..fuzen_launch::DataMoveOptions::default()
    }
}

fn read_initial_update_mode(data_dir: &Path) -> tauri_plugin_fuzen_updater::UpdateMode {
    let parsed = fs::read(data_dir.join("settings.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    match parsed
        .as_ref()
        .and_then(|value| value.get("updateMode"))
        .and_then(|mode| mode.as_str())
    {
        Some("manual") => tauri_plugin_fuzen_updater::UpdateMode::Manual,
        Some("notify") => tauri_plugin_fuzen_updater::UpdateMode::Notify,
        Some("download") => tauri_plugin_fuzen_updater::UpdateMode::Download,
        Some("auto") => tauri_plugin_fuzen_updater::UpdateMode::Auto,
        _ => tauri_plugin_fuzen_updater::UpdateMode::Notify,
    }
}

fn shutdown_runtime(app: &AppHandle) {
    app.fuzen_clear_notifications();
    if let Some(runs) = app.try_state::<runs::Runs>() {
        runs.0.stop_all();
    }
    if let Some(database) = app.try_state::<Arc<Database>>() {
        database.checkpoint();
    }
}

#[tauri::command]
fn app_info(
    app: AppHandle,
    backdrop: State<'_, appearance::Backdrop>,
    started_in_tray: State<'_, background::StartedInTray>,
    data_folder: State<'_, DataFolder>,
    location_meta: State<'_, DataLocationMeta>,
) -> AppInfo {
    let (install_status, can_use_local_data, read_only_reason) = if IS_DEV_BUILD {
        (
            location_meta.install_status,
            location_meta.can_use_local_data,
            Some("Every copy of Shirei Dev shares this folder.".to_owned()),
        )
    } else if let (Some(app_root), Some(app_data)) = (
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf)),
        real_app_data_dir(),
    ) {
        let resolved = fuzen_launch::resolve_data_location(&app_root, &app_data, &[]);
        let writable = resolved.can_use_local_data;
        let reason = (!writable)
            .then(|| fuzen_launch::probe_writable(&app_root).err())
            .flatten();
        (resolved.install_status, writable, reason)
    } else {
        (
            location_meta.install_status,
            location_meta.can_use_local_data,
            None,
        )
    };
    AppInfo {
        version: app.package_info().version.to_string(),
        is_dev: IS_DEV_BUILD,
        supports_mica_backdrop: backdrop.supports_mica(),
        supports_acrylic_backdrop: backdrop.supports_acrylic(),
        windows_build: windows_build(),
        started_in_tray: started_in_tray.0,
        data_folder: data_folder.path.display().to_string(),
        system_theme: appearance::system_theme(app.get_webview_window("main").as_ref()),
        install_status: install_status_key(install_status).to_string(),
        data_location: data_location_key(location_meta.data_location).to_string(),
        other_data_folder: location_meta.other_data_folder.display().to_string(),
        can_use_local_data,
        read_only_reason,
    }
}

#[tauri::command]
fn reveal_main_window(
    app: AppHandle,
    window: WebviewWindow,
    backdrop: State<'_, appearance::Backdrop>,
) {
    // Best effort: the tray icon and a second launch show it too.
    let _ = tauri_plugin_fuzen_updater::show_window_on_startup(&window);
    if window.is_visible().unwrap_or(false) {
        appearance::sync_window_on_show(&app, &window, true, &backdrop);
    }
}

#[tauri::command]
fn save_update_mode(library: State<'_, library::Library>, mode: UpdateMode) -> Result<(), String> {
    library
        .settings
        .update(|settings| settings.update_mode = mode)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn move_data_location(
    app: AppHandle,
    meta: State<'_, DataLocationMeta>,
    to_local: bool,
) -> Result<(), String> {
    if IS_DEV_BUILD {
        return Err(
            "Every copy of Shirei Dev shares one data folder, so it can't be moved.".to_string(),
        );
    }
    let currently_local = meta.data_location == fuzen_launch::DataLocationKind::Local;
    if to_local == currently_local {
        return Ok(());
    }
    if to_local {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let app_root = exe
            .parent()
            .ok_or_else(|| "Couldn't locate Shirei's application folder.".to_string())?;
        if let Err(detail) = fuzen_launch::probe_writable(app_root) {
            return Err(format!("Application folder is not writable: {detail}"));
        }
    }
    let _ = app.save_window_state(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED);
    shutdown_runtime(&app);
    fuzen_launch::restart_to_move(to_local, &[]).map_err(|error| error.to_string())?;
    app.exit(0);
    Ok(())
}

/// Settings → About: What's New dialog state.
#[tauri::command]
fn whats_new_options(library: State<'_, library::Library>) -> WhatsNewSettings {
    library.settings.get().whats_new
}

/// Saves Settings → About's What's New state.
#[tauri::command]
fn save_whats_new_options(
    library: State<'_, library::Library>,
    options: WhatsNewSettings,
) -> Result<WhatsNewSettings, String> {
    library
        .settings
        .update(|settings| {
            settings.whats_new = options.clone();
            settings.whats_new.clone()
        })
        .map_err(|error| error.to_string())
}

/// Shows the data folder, its `settings.json` selected (`shell::show_in_folder`), for Settings → About.
#[tauri::command]
async fn open_data_folder(data_folder: State<'_, DataFolder>) -> Result<(), String> {
    let folder = data_folder.path.clone();
    shell::in_background(
        move || {
            shell::show_in_folder(&folder.join("settings.json")).map_err(|error| error.to_string())
        },
        |failure| failure,
    )
    .await
}

/// Brings the main window to the front: for a second launch of the app, the tray icon, the shortcut or a notification.
fn focus_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let was_hidden_or_minimized =
            !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false);
        // Best effort: a window that can't be restored or focused is still the one already open.
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        if let Some(backdrop) = app.try_state::<appearance::Backdrop>() {
            appearance::sync_window_on_show(app, &window, was_hidden_or_minimized, &backdrop);
        }
    }
}

/// The window starts hidden (tauri.conf.json) and the UI shows it after its first paint, so it never flashes white.
/// This shows it anyway if the UI hasn't after a few seconds.
fn show_main_window_if_still_hidden(window: WebviewWindow) {
    thread::spawn(move || {
        thread::sleep(SHOW_WINDOW_FALLBACK_DELAY);
        if !window.is_visible().unwrap_or(true) {
            let _ = tauri_plugin_fuzen_updater::show_window_on_startup(&window);
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut context = tauri::generate_context!();
    tauri_plugin_fuzen_dev::apply_channel(&mut context, IS_DEV_BUILD);
    let deelevate_opts =
        fuzen_launch::DeelevateOptions::new().with_opt_out_flag("--quit-for-publish=");
    if matches!(
        fuzen_launch::try_deelevate_current_process(&deelevate_opts),
        fuzen_launch::DeelevateOutcome::Relaunched
    ) {
        std::process::exit(0);
    }

    let args: Vec<String> = std::env::args().collect();
    let is_quit_for_publish = matches!(
        shirei_core::background::second_instance_action(&args),
        shirei_core::background::SecondInstanceAction::QuitForPublish { .. }
    );
    if !is_quit_for_publish {
        let _startup_args = tauri_plugin_fuzen_updater::handle_startup_args();
    }

    let (updates_dir, initial_update_mode, location_meta) = if IS_DEV_BUILD {
        let dev_dir = dev_app_data_dir().unwrap_or_else(|| PathBuf::from("data"));
        let other = real_app_data_dir().unwrap_or_else(|| dev_dir.clone());
        let mode = read_initial_update_mode(&dev_dir);
        (
            dev_dir.join("updates"),
            mode,
            DataLocationMeta {
                other_data_folder: other,
                data_location: fuzen_launch::DataLocationKind::AppData,
                install_status: fuzen_launch::InstallStatus::Portable,
                can_use_local_data: false,
            },
        )
    } else {
        let exe = std::env::current_exe().ok();
        let app_root = exe.as_deref().and_then(Path::parent).map(Path::to_path_buf);
        if let (Some(exe_path), Some(root), Some(app_data)) =
            (exe.as_deref(), app_root.as_deref(), real_app_data_dir())
        {
            if !is_quit_for_publish {
                let _ = fuzen_launch::migrate_legacy_portable_markers(root);
                if let Some(move_req) = fuzen_launch::DataMoveRequest::parse_args(&args)
                    && let Err(error) = fuzen_launch::move_data_for_restart(
                        root,
                        &app_data,
                        move_req,
                        &move_data_options(),
                    )
                {
                    eprintln!("Couldn't move Shirei's data folder: {error}");
                }
                let exe_name = exe_path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Shirei.exe");
                tauri_plugin_fuzen_updater::cleanup_stale_files(root, exe_name, &[]);
            }
            let resolved = fuzen_launch::resolve_data_location(root, &app_data, &[]);
            if resolved.data_location == fuzen_launch::DataLocationKind::Local {
                context.config_mut().app.app_directories_override =
                    Some(AppDirectoriesOverride::Root(resolved.data_dir.clone()));
            }
            if !is_quit_for_publish {
                let updates_dir = resolved.data_dir.join("updates");
                let copy_kind = tauri_plugin_fuzen_updater::detect_copy_kind(root, &[]);
                let swap_config = tauri_plugin_fuzen_updater::PortableSwapConfig::default();
                if tauri_plugin_fuzen_updater::apply_staged_on_startup(
                    &updates_dir,
                    exe_path,
                    env!("CARGO_PKG_VERSION"),
                    copy_kind,
                    &swap_config,
                ) {
                    std::process::exit(0);
                }
            }
            let mode = read_initial_update_mode(&resolved.data_dir);
            (
                resolved.data_dir.join("updates"),
                mode,
                DataLocationMeta {
                    other_data_folder: resolved.other_data_dir,
                    data_location: resolved.data_location,
                    install_status: resolved.install_status,
                    can_use_local_data: resolved.can_use_local_data,
                },
            )
        } else {
            let fallback = real_app_data_dir().unwrap_or_else(|| PathBuf::from("data"));
            let mode = read_initial_update_mode(&fallback);
            (
                fallback.join("updates"),
                mode,
                DataLocationMeta {
                    other_data_folder: fallback.clone(),
                    data_location: fuzen_launch::DataLocationKind::AppData,
                    install_status: fuzen_launch::InstallStatus::Installed,
                    can_use_local_data: false,
                },
            )
        }
    };

    let app_handle_slot: Arc<Mutex<Option<AppHandle>>> = Arc::new(Mutex::new(None));
    let busy_slot = Arc::clone(&app_handle_slot);
    let exit_slot = Arc::clone(&app_handle_slot);
    let setup_slot = Arc::clone(&app_handle_slot);

    let mut builder = tauri::Builder::default()
        .manage(location_meta)
        // First, as the plugin requires: a second launch focuses the running window instead of opening another copy,
        // unless it was launched with `--in-tray` (e.g. a duplicate startup launch), `--move-data`, or `--quit-for-publish`.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if args.iter().any(|arg| arg == fuzen_launch::MOVE_DATA_FLAG) {
                return;
            }
            match shirei_core::background::second_instance_action(&args) {
                shirei_core::background::SecondInstanceAction::QuitForPublish { target_pid } => {
                    if target_pid == Some(std::process::id())
                        && app
                            .try_state::<runs::Runs>()
                            .is_some_and(|runs| !runs.0.list().iter().any(RunInfo::in_progress))
                    {
                        app.exit(0);
                    }
                }
                shirei_core::background::SecondInstanceAction::StayInTray => {}
                shirei_core::background::SecondInstanceAction::FocusWindow => {
                    focus_main_window(app)
                }
            }
        }))
        // Visibility is left out: the window stays hidden until the UI has painted.
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .with_denylist(&[
                    tauri_plugin_fuzen_notifications::OVERLAY_LABEL,
                    search_bar::LABEL,
                ])
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        // The shortcuts that show the window and the search bar, registered once the settings are read (background::start).
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(background::on_shortcut)
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        // Windows' Snap Layouts over the title bar's Maximize, which `@fuzen/ui` draws.
        .plugin(tauri_plugin_fuzen_title_bar::init())
        // Zero-daemon coordinated desktop toast overlay (`@fuzen/ui/tauri/react`).
        .plugin(
            tauri_plugin_fuzen_notifications::Builder::new()
                .overlay_url(background::OVERLAY_URL)
                .app_identity(background::app_identity())
                .build(),
        )
        .register_uri_scheme_protocol("shirei-icon", |ctx, request| {
            icons::handle_protocol(ctx.app_handle(), request.uri().path())
        });

    if IS_DEV_BUILD {
        builder = builder.plugin(tauri_plugin_fuzen_dev::init());
    }

    let updater_plugin = tauri_plugin_fuzen_updater::Builder::new()
        .dev_build(IS_DEV_BUILD)
        .updates_dir(updates_dir)
        .initial_mode(initial_update_mode)
        .is_busy(move || {
            let Ok(guard) = busy_slot.lock() else {
                return false;
            };
            let Some(app) = guard.as_ref() else {
                return false;
            };
            app.try_state::<runs::Runs>()
                .is_some_and(|runs| runs.0.list().iter().any(RunInfo::in_progress))
        })
        .on_before_exit(move || {
            if let Ok(guard) = exit_slot.lock()
                && let Some(app) = guard.as_ref()
            {
                let _ = app.save_window_state(
                    StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED,
                );
                shutdown_runtime(app);
            }
        });

    let builder = updater_plugin.register(builder);

    builder
        .setup(move |app| {
            let args: Vec<String> = std::env::args().collect();
            // A publish request can race with the original process exiting.
            if matches!(
                shirei_core::background::second_instance_action(&args),
                shirei_core::background::SecondInstanceAction::QuitForPublish { .. }
            ) {
                app.handle().exit(0);
                return Ok(());
            }
            if let Ok(mut guard) = setup_slot.lock() {
                *guard = Some(app.handle().clone());
            }
            // Without a tray icon the window could never come back once hidden, so closing it then quits (below).
            let tray_shown = tray::show(app.handle()).is_ok();
            app.manage(tray::Tray { shown: tray_shown });
            // Managed before Backdrop and Library so `app_info` can never race and read `false`.
            let started_in_tray = tray_shown && shirei_core::background::has_in_tray_arg(&args);
            app.manage(background::StartedInTray(started_in_tray));
            let window = app
                .get_webview_window("main")
                .expect("tauri.conf.json defines the main window");
            app.manage(appearance::Backdrop::detect());
            let data_folder = app.path().app_local_data_dir()?;
            fs::create_dir_all(&data_folder)?;
            app.manage(DataFolder {
                path: data_folder.clone(),
            });
            let aumid = app.config().identifier.clone();
            tauri_plugin_fuzen_notifications::aumid::set_process_aumid(&aumid);
            let _ = tauri_plugin_fuzen_notifications::aumid::register_windows_aumid(
                &aumid,
                background::APP_NAME,
                &data_folder.join("notification-icon.png"),
                background::APP_ICON_PNG,
                background::APP_NAME,
            );
            let database = Arc::new(Database::open(&data_folder.join("shirei.db"))?);
            app.manage(database.clone());
            let history = Arc::new(History::open(database.clone())?);
            // Every run of an entry is recorded before the UI hears of it.
            app.manage(runs::Runs(
                RunManager::new(Arc::new(HistoryRecorder::new(
                    history.clone(),
                    Arc::new(runs::RunEvents(app.handle().clone())),
                ))),
                Arc::new(registry::WindowRunEvents(app.handle().clone())),
            ));
            app.manage(registry::Registry(Arc::new(RegistryFiles::new(
                database.clone(),
                Arc::new(LiveRegistry),
                data_folder.join("undo"),
                Arc::new(registry::RegistryEvents(app.handle().clone())),
            )?)));
            let icon_cache = Arc::new(IconCache::new(data_folder.join("icons")));
            app.manage(icons::Icons(icon_cache.clone()));
            let settings = Arc::new(SettingsStore::open(data_folder.join("settings.json"))?);
            if IS_DEV_BUILD && let Err(error) = shirei_core::samples::add(&settings, &data_folder) {
                eprintln!("Couldn't add the sample scripts: {error}");
            }
            let library = library::Library::new(
                settings,
                Arc::new(Index::new(
                    database,
                    icon_cache,
                    Arc::new(library::IndexEvents(app.handle().clone())),
                )),
                history,
                Arc::new(ConfigStore::new(
                    &data_folder,
                    Arc::new(library::ConfigEvents(app.handle().clone())),
                )),
            );
            library.start_watching();
            library.refresh_all_in_background();
            let startup_settings = library.settings.get();
            background::start(app.handle(), &startup_settings.background);
            background::sync_notification_config(app.handle(), &startup_settings.notifications);
            // The saved theme and backdrop, while the window is still hidden, so its title bar, DWM backdrop and the
            // WebView match from the first frame. A window left in Windows' theme is still usable, so a failure doesn't
            // stop the app.
            app.manage(appearance::ThemeSync::default());
            let saved_appearance = library.settings.get().appearance;
            appearance::sync_startup_theme(
                &window,
                &saved_appearance,
                &app.state::<appearance::Backdrop>(),
                !started_in_tray,
                &app.state::<appearance::ThemeSync>(),
            );
            app.manage(library);
            if !started_in_tray {
                show_main_window_if_still_hidden(window);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == search_bar::LABEL {
                if let WindowEvent::Focused(false) = event {
                    search_bar::on_focus_lost(window.app_handle());
                }
                return;
            }
            if window.label() != "main" {
                return;
            }
            match event {
                // Closing the window hides it: the app keeps running in the tray, with its runs. Quit is in the tray's
                // menu.
                WindowEvent::CloseRequested { api, .. } => {
                    if window.state::<tray::Tray>().shown {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
                WindowEvent::ThemeChanged(new_theme) => {
                    let app = window.app_handle();
                    if let (Some(webview), Some(backdrop)) = (
                        app.get_webview_window("main"),
                        app.try_state::<appearance::Backdrop>(),
                    ) {
                        appearance::handle_os_theme_changed(app, &webview, *new_theme, &backdrop);
                    }
                }
                WindowEvent::Focused(true) => {
                    let app = window.app_handle();
                    if let (Some(webview), Some(backdrop)) = (
                        app.get_webview_window("main"),
                        app.try_state::<appearance::Backdrop>(),
                    ) {
                        appearance::sync_window_on_show(app, &webview, false, &backdrop);
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            reveal_main_window,
            save_update_mode,
            move_data_location,
            open_data_folder,
            whats_new_options,
            save_whats_new_options,
            runs::list_runs,
            runs::run_command_line,
            runs::attach_run,
            runs::detach_run,
            runs::write_run,
            runs::resize_run,
            runs::stop_run,
            runs::restart_run,
            runs::close_run,
            runs::runs_options,
            runs::save_runs_options,
            library::list_roots,
            library::add_root,
            library::update_root,
            library::remove_root,
            library::list_entries,
            library::rescan_roots,
            library::sources,
            library::set_source,
            entries::run_entry,
            entries::entry_details,
            entries::command_line,
            entries::open_in_editor,
            entries::reveal_in_folder,
            entries::registry_undo_conflicts,
            entries::undo_registry,
            entries::open_terminal,
            entries::insert_into_terminal,
            config::set_entry_setting,
            config::save_preset,
            config::remove_preset,
            config::save_command,
            config::remove_command,
            config::ignore_globs,
            config::set_ignore_globs,
            config::orphaned_entries,
            config::relink_entry,
            config::remove_entry_settings,
            config::set_config_location,
            config::config_errors,
            background::background_options,
            background::save_background_options,
            background::change_shortcut,
            search_bar::hide_search_bar,
            search_bar::resize_search_bar,
            search_bar::run_from_search_bar,
            background::notification_options,
            background::save_notification_options,
            background::send_test_notification,
            appearance::appearance_options,
            appearance::save_appearance_options,
            virtual_folders::list_virtual_folders,
            virtual_folders::create_virtual_folder,
            virtual_folders::update_virtual_folder,
            virtual_folders::rename_virtual_folder,
            virtual_folders::delete_virtual_folder,
            virtual_folders::set_virtual_folder_entry,
            icons::set_entry_icon,
            icons::set_folder_icon,
            icons::set_virtual_folder_icon,
            icons::import_icon_image,
            icons::extract_app_icon,
            icons::list_cached_icons,
        ])
        .build(context)
        .expect("error while building tauri application")
        .run(|app, event| {
            // Runs end with the app in any case, as their jobs close; stopping them first is the orderly way.
            if let RunEvent::Exit = event {
                shutdown_runtime(app);
            }
        });
}
