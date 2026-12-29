//! The app in the background: the global shortcuts that show and hide the window and the search bar and open a terminal, starting with Windows (in the
//! tray), and the notification when a run ends while the window is away. Settings → Background sets them.

use shirei_core::background::{
    BackgroundSettings, RunEnding, Shortcut, ShortcutError, ShortcutKey, ShortcutTarget,
    disable_autostart, enable_autostart, format_duration,
};
use shirei_core::launch::RunStart;
use shirei_core::runner::RunId;
use shirei_core::settings::{DesktopNotificationMode, NotificationCorner, NotificationSettings};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_fuzen_notifications::{
    AppIdentity, Corner, FuzenNotificationsExt, NotificationInput, NotificationTarget,
    NotificationTone, OverlayConfig,
};
use tauri_plugin_global_shortcut::{
    Code, GlobalShortcutExt, Modifiers, Shortcut as Keys, ShortcutEvent, ShortcutState,
};
use tauri_plugin_notification::NotificationExt;

use crate::IS_DEV_BUILD;
use crate::focus_main_window;
use crate::library::Library;
use crate::search_bar;

/// Sent when the shortcut shows the window: the UI focuses its search field and selects its text.
const FOCUS_SEARCH_EVENT: &str = "focus-search";
/// Sent when a new terminal's shortcut shows the window: the UI opens one, where New Terminal would.
const NEW_TERMINAL_EVENT: &str = "new-terminal";

pub const APP_ID: &str = if IS_DEV_BUILD { "shirei-dev" } else { "shirei" };
pub const APP_NAME: &str = if IS_DEV_BUILD { "Shirei Dev" } else { "Shirei" };
pub const OVERLAY_URL: &str = "index.html?window=fuzen-toasts";
pub const APP_ICON_SVG: &str = if IS_DEV_BUILD {
    include_str!("../icons/dev/icon-dev.svg")
} else {
    include_str!("../icons/source.svg")
};
pub const APP_ICON_PNG: &[u8] = if IS_DEV_BUILD {
    include_bytes!("../icons/dev/128x128.png")
} else {
    include_bytes!("../icons/128x128.png")
};

pub fn app_identity() -> AppIdentity {
    AppIdentity {
        id: APP_ID.to_owned(),
        name: APP_NAME.to_owned(),
        short_name: None,
        icon_svg: Some(APP_ICON_SVG.to_owned()),
    }
}

fn to_plugin_corner(corner: NotificationCorner) -> Corner {
    match corner {
        NotificationCorner::Br => Corner::Br,
        NotificationCorner::Tr => Corner::Tr,
        NotificationCorner::Bl => Corner::Bl,
        NotificationCorner::Tl => Corner::Tl,
    }
}

pub fn overlay_config(settings: &NotificationSettings) -> OverlayConfig {
    OverlayConfig {
        corner: to_plugin_corner(settings.corner),
        show_countdown: settings.show_countdown,
        sound: settings.sound,
        overlay_url: OVERLAY_URL.to_owned(),
        app: Some(app_identity()),
    }
}

/// Keeps the notifications plugin in sync with Settings → Notifications.
pub fn sync_notification_config(app: &AppHandle, settings: &NotificationSettings) {
    app.fuzen_set_notification_config(overlay_config(settings));
    if settings.desktop_mode != DesktopNotificationMode::Custom {
        app.fuzen_clear_notifications();
    }
}

/// The notifications' text, which Windows draws.
mod text {
    pub fn succeeded(duration: &str) -> String {
        format!("Succeeded in {duration}")
    }

    pub fn failed(exit_code: Option<u32>, duration: &str) -> String {
        match exit_code {
            Some(code) => format!("Failed with exit code {code} after {duration}"),
            None => format!("Failed after {duration}"),
        }
    }

    pub const NEEDS_INPUT: &str = "Needs your input to continue.";
    pub const STARTED: &str = "Started";
    pub const ALREADY_RUNNING: &str = "Already Running";
    pub const STARTED_DETACHED: &str = "Started in the background";
    pub const STARTED_IN_WINDOW: &str = "Started in an administrator's window";
}

/// Whether Windows started the app at sign-in: its window then waits in the tray.
pub struct StartedInTray(pub bool);

/// Sets up what runs in the background once the settings are read: the shortcuts picked, and Start with
/// Windows' entry, written again so it follows the app if it moved.
pub fn start(app: &AppHandle, settings: &BackgroundSettings) {
    for target in ShortcutTarget::ALL {
        if let Some(keys) = settings.shortcut_of(target).and_then(keys) {
            // Another app may have taken the keys since they were picked; Settings says so when they're picked again.
            let _ = app.global_shortcut().register(keys);
        }
    }
    if settings.search_shortcut.is_some() {
        search_bar::prepare(app, true);
    }
    if settings.start_with_windows
        && !IS_DEV_BUILD
        && let Ok(exe) = std::env::current_exe()
    {
        let _ = enable_autostart(&exe);
    }
    let handle = app.clone();
    let _ = app
        .notification()
        .on_action(move |_| focus_main_window(&handle));
}

/// The keys Windows is asked for, or none for a shortcut that doesn't pass `Shortcut::check`.
fn keys(shortcut: Shortcut) -> Option<Keys> {
    let code = match shortcut.check().ok()? {
        ShortcutKey::Space => Code::Space,
        ShortcutKey::Letter(letter) => LETTERS[usize::from(letter)],
        ShortcutKey::Digit(digit) => DIGITS[usize::from(digit)],
        ShortcutKey::Function(number) => FUNCTION_KEYS[usize::from(number - 1)],
    };
    let mut modifiers = Modifiers::empty();
    modifiers.set(Modifiers::CONTROL, shortcut.ctrl);
    modifiers.set(Modifiers::ALT, shortcut.alt);
    modifiers.set(Modifiers::SHIFT, shortcut.shift);
    modifiers.set(Modifiers::SUPER, shortcut.win);
    Some(Keys::new(Some(modifiers), code))
}

const LETTERS: [Code; 26] = [
    Code::KeyA,
    Code::KeyB,
    Code::KeyC,
    Code::KeyD,
    Code::KeyE,
    Code::KeyF,
    Code::KeyG,
    Code::KeyH,
    Code::KeyI,
    Code::KeyJ,
    Code::KeyK,
    Code::KeyL,
    Code::KeyM,
    Code::KeyN,
    Code::KeyO,
    Code::KeyP,
    Code::KeyQ,
    Code::KeyR,
    Code::KeyS,
    Code::KeyT,
    Code::KeyU,
    Code::KeyV,
    Code::KeyW,
    Code::KeyX,
    Code::KeyY,
    Code::KeyZ,
];

const DIGITS: [Code; 10] = [
    Code::Digit0,
    Code::Digit1,
    Code::Digit2,
    Code::Digit3,
    Code::Digit4,
    Code::Digit5,
    Code::Digit6,
    Code::Digit7,
    Code::Digit8,
    Code::Digit9,
];

const FUNCTION_KEYS: [Code; 12] = [
    Code::F1,
    Code::F2,
    Code::F3,
    Code::F4,
    Code::F5,
    Code::F6,
    Code::F7,
    Code::F8,
    Code::F9,
    Code::F10,
    Code::F11,
    Code::F12,
];

/// Settings → Background.
#[tauri::command]
pub fn background_options(library: State<'_, Library>) -> BackgroundSettings {
    library.settings.get().background
}

/// Saves Start with Windows, the start tab and whether the first run's steps are done, adding or removing the app's entry among
/// Windows' startup apps (release builds only). The shortcut is `change_shortcut`'s, so it is kept as saved.
#[tauri::command]
pub fn save_background_options(
    library: State<'_, Library>,
    options: BackgroundSettings,
) -> Result<BackgroundSettings, String> {
    let previous = library.settings.get().background;
    let start_with_windows = options.start_with_windows && !IS_DEV_BUILD;
    // Windows' entry belongs to the daily app: Dev neither adds nor removes it.
    if !IS_DEV_BUILD && start_with_windows != previous.start_with_windows {
        let changed = if start_with_windows {
            let exe = std::env::current_exe().map_err(|error| error.to_string())?;
            enable_autostart(&exe)
        } else {
            disable_autostart()
        };
        changed.map_err(|error| error.to_string())?;
    }
    library
        .settings
        .update(|settings| {
            settings.background.start_with_windows = start_with_windows;
            settings.background.setup_done = options.setup_done;
            settings.background.start_tab = options.start_tab;
            settings.background.clone()
        })
        .map_err(|error| error.to_string())
}

/// Swaps one of the global shortcuts for another, or for none. When Windows won't give the new keys (another app has them), the old
/// shortcut stays.
#[tauri::command]
pub fn change_shortcut(
    app: AppHandle,
    library: State<'_, Library>,
    target: ShortcutTarget,
    shortcut: Option<Shortcut>,
) -> Result<BackgroundSettings, ShortcutError> {
    let background = library.settings.get().background;
    let previous = background.shortcut_of(target);
    if let Some(shortcut) = shortcut {
        background.check_shortcut(target, shortcut)?;
    }
    if previous != shortcut {
        let shortcuts = app.global_shortcut();
        let previous_keys = previous.and_then(keys);
        if let Some(previous_keys) = previous_keys {
            let _ = shortcuts.unregister(previous_keys);
        }
        if let Some(keys) = shortcut.and_then(keys)
            && shortcuts.register(keys).is_err()
        {
            if let Some(previous_keys) = previous_keys {
                let _ = shortcuts.register(previous_keys);
            }
            return Err(ShortcutError::Taken);
        }
    }
    let saved = library
        .settings
        .update(|settings| {
            settings.background.set_shortcut(target, shortcut);
            settings.background.clone()
        })
        .map_err(|error| ShortcutError::NotSaved {
            detail: error.to_string(),
        })?;
    if target == ShortcutTarget::SearchBar {
        search_bar::prepare(&app, shortcut.is_some());
    }
    Ok(saved)
}

/// The global shortcut plugin's handler. The search bar's opens and closes it. A new terminal's brings the window
/// forward and opens one. The window's hides it when it's in
/// front; otherwise it comes forward with its search focused.
pub fn on_shortcut(app: &AppHandle, pressed: &Keys, event: ShortcutEvent) {
    if event.state != ShortcutState::Pressed {
        return;
    }
    let background = app
        .try_state::<Library>()
        .map(|library| library.settings.get().background)
        .unwrap_or_default();
    let is = |target| background.shortcut_of(target).and_then(keys).as_ref() == Some(pressed);
    if is(ShortcutTarget::SearchBar) {
        search_bar::toggle(app);
        return;
    }
    if is(ShortcutTarget::Terminal) {
        focus_main_window(app);
        let _ = app.emit(NEW_TERMINAL_EVENT, ());
        return;
    }
    if window_in_front(app) {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.hide();
        }
    } else {
        focus_main_window(app);
        let _ = app.emit(FOCUS_SEARCH_EVENT, ());
    }
}

/// A run ended: a notification says how (Custom Stacking or Windows Native), unless the window is in front,
/// the user stopped it, or that outcome's toggle is off.
pub fn run_ended(app: &AppHandle, run_id: Option<RunId>, title: &str, ending: Option<RunEnding>) {
    let Some(ending) = ending else {
        return;
    };
    if window_in_front(app) {
        return;
    }
    let settings = app
        .try_state::<Library>()
        .map(|library| library.settings.get().notifications)
        .unwrap_or_default();
    if settings.desktop_mode == DesktopNotificationMode::Off {
        return;
    }
    let (tone, body, enabled) = match ending {
        RunEnding::Succeeded { duration_ms } => (
            NotificationTone::Success,
            text::succeeded(&format_duration(duration_ms)),
            settings.notify_succeeded,
        ),
        RunEnding::Failed {
            exit_code,
            duration_ms,
        } => (
            NotificationTone::Error,
            text::failed(exit_code, &format_duration(duration_ms)),
            settings.notify_failed,
        ),
    };
    if !enabled {
        return;
    }
    let target_id = run_id.map(run_target);
    dispatch_desktop_notification(app, settings.desktop_mode, tone, title, body, target_id);
}

/// A run started waiting for an answer: a notification says so, unless the window is in front or its toggle is off.
/// The question itself stays in the terminal.
pub fn run_needs_input(app: &AppHandle, run_id: RunId, title: &str) {
    if window_in_front(app) {
        return;
    }
    let settings = app
        .try_state::<Library>()
        .map(|library| library.settings.get().notifications)
        .unwrap_or_default();
    if !settings.notify_needs_input {
        return;
    }
    dispatch_desktop_notification(
        app,
        settings.desktop_mode,
        NotificationTone::Warning,
        title,
        text::NEEDS_INPUT.to_owned(),
        Some(run_target(run_id)),
    );
}

/// The search bar started a run without opening the window: a notification says so, or that it was running already.
/// Nothing for a declined administrator prompt.
pub fn run_started(app: &AppHandle, title: &str, started: &RunStart, already_running: bool) {
    let (body, run_id) = match started {
        RunStart::Tab { run, .. } if already_running => (text::ALREADY_RUNNING, Some(run.id)),
        RunStart::Tab { run, .. } => (text::STARTED, Some(run.id)),
        RunStart::Detached => (text::STARTED_DETACHED, None),
        RunStart::Window => (text::STARTED_IN_WINDOW, None),
        RunStart::Cancelled => return,
    };
    let mode = app
        .try_state::<Library>()
        .map(|library| library.settings.get().notifications.desktop_mode)
        .unwrap_or_default();
    let target_id = run_id.map(run_target);
    dispatch_desktop_notification(
        app,
        mode,
        NotificationTone::Info,
        title,
        body.to_owned(),
        target_id,
    );
}

/// What a click on a run's notification opens: its tab.
fn run_target(run: RunId) -> String {
    format!("run:{}", run.0)
}

fn dispatch_desktop_notification(
    app: &AppHandle,
    mode: DesktopNotificationMode,
    tone: NotificationTone,
    title: &str,
    body: String,
    target_id: Option<String>,
) {
    match mode {
        DesktopNotificationMode::Off => {}
        DesktopNotificationMode::Native => {
            let _ = app.notification().builder().title(title).body(&body).show();
        }
        DesktopNotificationMode::Custom => {
            let target = target_id.map(|id| NotificationTarget {
                id,
                label: "Runs".to_owned(),
            });
            let _ = app.fuzen_notify(NotificationInput {
                tone,
                title: title.to_owned(),
                message: Some(body),
                detail: None,
                coalesce_key: None,
                coalesce_scope: Default::default(),
                coalesced_title: None,
                coalesced_message: None,
                count: 1,
                ttl_ms: None,
                sticky: false,
                app: Some(app_identity()),
                target,
                card_style: Default::default(),
                badge: None,
                chips: Vec::new(),
                sound: None,
            });
        }
    }
}

/// Settings → Notifications.
#[tauri::command]
pub fn notification_options(library: State<'_, Library>) -> NotificationSettings {
    library.settings.get().notifications
}

/// Saves Settings → Notifications and updates the live overlay plugin right away.
#[tauri::command]
pub fn save_notification_options(
    app: AppHandle,
    library: State<'_, Library>,
    options: NotificationSettings,
) -> Result<NotificationSettings, String> {
    let saved = library
        .settings
        .update(|settings| {
            settings.notifications = options;
            settings.notifications
        })
        .map_err(|error| error.to_string())?;
    sync_notification_config(&app, &saved);
    Ok(saved)
}

/// Sends a sample notification using the active desktop mode (Settings → Notifications).
#[tauri::command]
pub fn send_test_notification(app: AppHandle, library: State<'_, Library>) {
    let settings = library.settings.get().notifications;
    let mode = if settings.desktop_mode == DesktopNotificationMode::Off {
        DesktopNotificationMode::Custom
    } else {
        settings.desktop_mode
    };
    dispatch_desktop_notification(
        &app,
        mode,
        NotificationTone::Success,
        "Test Notification",
        "Notifications are working.".to_owned(),
        None,
    );
}

fn window_in_front(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|window| {
        window.is_visible().unwrap_or(false)
            && !window.is_minimized().unwrap_or(true)
            && window.is_focused().unwrap_or(false)
    })
}
