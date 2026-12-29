//! The search bar: a small window over any app, opened by its own shortcut, to find a script and run it. Its page is
//! the UI's (`?window=search-bar`). It is made hidden as soon as a shortcut is picked, so it opens at once, and it goes
//! away when it loses the focus.

use std::thread;
use std::time::Duration;

use shirei_core::launch::{EntryError, RunRequest, RunStart};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use crate::background;
use crate::entries::launcher;
use crate::focus_main_window;
use crate::library::Library;
use crate::registry::Registry;
use crate::runs::Runs;
use crate::tray::SHOW_RUN_EVENT;

pub const LABEL: &str = "search-bar";
const URL: &str = "index.html?window=search-bar";
/// The window's title, which only screen readers and Alt+Tab show.
const TITLE: &str = if crate::IS_DEV_BUILD {
    "Shirei Dev Search"
} else {
    "Shirei Search"
};

/// Sent to the bar with whether it is shown: it takes the keyboard when it opens and starts over once it's gone.
const SHOWN_EVENT: &str = "search-bar-shown";
/// Sent once the bar ran an entry, for the main window to catch up: with the run whose tab was used again, as its terminal
/// attaches again, or null.
const RAN_EVENT: &str = "search-bar-ran";

/// The window's size, with the room its shadow takes around the bar. The page gives the height it needs.
const WIDTH: f64 = 688.0;
const FIRST_HEIGHT: f64 = 104.0;
const MAX_HEIGHT: f64 = 640.0;
/// How far down the screen it opens, as a share of the screen's height.
const TOP_SHARE: f64 = 0.2;

/// Windows can take the focus away for a moment while the page takes it from its window, so the bar looks again after
/// this long before it goes away.
const FOCUS_SETTLES: Duration = Duration::from_millis(80);

/// Makes the hidden window on a thread of its own (making one from an event handler can lock up on Windows), or
/// removes it when its shortcut is cleared.
pub fn prepare(app: &AppHandle, wanted: bool) {
    let app = app.clone();
    thread::spawn(move || {
        if wanted {
            window(&app);
        } else if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.destroy();
        }
    });
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL).or_else(|| {
        // Fails when another thread made it meanwhile, which is then the one to use.
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(URL.into()))
            .title(TITLE)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .focused(false)
            .visible(false)
            .inner_size(WIDTH, FIRST_HEIGHT)
            .build()
            .ok()
            .or_else(|| app.get_webview_window(LABEL))
    })
}

/// The shortcut: opens the bar, or closes it when it's open.
pub fn toggle(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        let Some(window) = window(&app) else {
            return;
        };
        if window.is_visible().unwrap_or(false) {
            hide(&app);
            return;
        }
        // Best effort: a bar that can't be moved still opens where it was.
        let _ = place(&app, &window);
        show(&app, &window);
    });
}

fn show(app: &AppHandle, window: &WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
    let _ = app.emit_to(LABEL, SHOWN_EVENT, true);
}

fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL)
        && window.is_visible().unwrap_or(false)
    {
        let _ = window.hide();
        let _ = app.emit_to(LABEL, SHOWN_EVENT, false);
    }
}

/// Moves the bar to the screen the pointer is on: centered, in its upper part.
fn place(app: &AppHandle, window: &WebviewWindow) -> tauri::Result<()> {
    let pointer = app.cursor_position()?;
    let Some(monitor) = app
        .monitor_from_point(pointer.x, pointer.y)?
        .or(app.primary_monitor()?)
    else {
        return Ok(());
    };
    let (left, top) = position(
        (monitor.position().x, monitor.position().y),
        (monitor.size().width, monitor.size().height),
        monitor.scale_factor(),
    );
    window.set_position(PhysicalPosition::new(left, top))
}

/// Where the window's top left corner goes, in physical pixels, on a screen at `origin`.
fn position(origin: (i32, i32), size: (u32, u32), scale: f64) -> (i32, i32) {
    let left = (f64::from(size.0) - WIDTH * scale) / 2.0;
    let top = f64::from(size.1) * TOP_SHARE;
    (
        origin.0 + left.round() as i32,
        origin.1 + top.round() as i32,
    )
}

/// The bar lost the focus: a click elsewhere, or another window coming forward. It goes away.
pub fn on_focus_lost(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(FOCUS_SETTLES);
        if !in_front(&app) {
            hide(&app);
        }
    });
}

fn in_front(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL)
        .and_then(|window| window.hwnd().ok())
        // SAFETY: reads which window is in front; it takes no pointer.
        .is_some_and(|window| unsafe { GetForegroundWindow() } == HWND(window.0))
}

#[tauri::command]
pub async fn hide_search_bar(app: AppHandle) {
    hide(&app);
}

/// Gives the window the height its page needs.
#[tauri::command]
pub async fn resize_search_bar(app: AppHandle, height: f64) {
    if let Some(window) = app.get_webview_window(LABEL)
        && height.is_finite()
    {
        let _ = window.set_size(LogicalSize::new(WIDTH, height.clamp(1.0, MAX_HEIGHT)));
    }
}

/// Runs an entry from the bar, which closes, and makes its tab the one Shirei shows. With `open`, Shirei comes forward;
/// otherwise a notification says it started, and the usual one says how it ended. When it can't start, the bar comes back to say why.
#[tauri::command]
pub async fn run_from_search_bar(
    app: AppHandle,
    library: State<'_, Library>,
    runs: State<'_, Runs>,
    registry: State<'_, Registry>,
    request: RunRequest,
    open: bool,
) -> Result<(), EntryError> {
    let title = request.title.clone();
    let in_progress = runs.0.running_run_of(&request.entry).map(|run| run.id);
    let started = match launcher(&library, &runs, &registry).run(request) {
        Ok(started) => started,
        Err(error) => {
            if let Some(window) = app.get_webview_window(LABEL)
                && !window.is_visible().unwrap_or(false)
            {
                show(&app, &window);
            }
            return Err(error);
        }
    };
    hide(&app);
    let (run, reused) = match &started {
        RunStart::Tab { run, reused } => (Some(run.id), *reused),
        _ => (None, false),
    };
    let _ = app.emit(RAN_EVENT, run.filter(|_| reused));
    // Sent without `open` too: the window, hidden or not, turns to this run's tab, so it's the one shown when the user
    // next opens Shirei.
    if let Some(run) = run {
        let _ = app.emit(SHOW_RUN_EVENT, run);
        if open {
            focus_main_window(&app);
            return Ok(());
        }
    }
    let already_running = run.is_some() && run == in_progress && !reused;
    background::run_started(&app, &title, &started, already_running);
    if open && !matches!(started, RunStart::Cancelled) {
        focus_main_window(&app);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_centered_in_the_upper_part_of_the_screen() {
        assert_eq!(position((0, 0), (1920, 1080), 1.0), (616, 216));
    }

    #[test]
    fn follows_the_screens_place_and_scale() {
        assert_eq!(
            position((-3840, 100), (3840, 2160), 1.5),
            (-3840 + 1404, 532)
        );
    }
}
