//! Entries, exposed to the UI: running one, what the details show of it, its command line, and opening it in an editor
//! or its folder. Regular terminals open here too, since many open where an entry is.

use shirei_core::index::EntryKey;
use shirei_core::launch::{
    EntryDetails, EntryError, Launcher, RunRequest, RunStart, TerminalPlace,
};
use shirei_core::registry::undo::RegistryConflict;
use shirei_core::runner::{RunId, RunInfo};
use tauri::State;

use crate::library::Library;
use crate::registry::Registry;
use crate::runs::Runs;
use crate::shell;

pub fn launcher<'a>(library: &'a Library, runs: &'a Runs, registry: &'a Registry) -> Launcher<'a> {
    Launcher {
        settings: &library.settings,
        index: &library.index,
        history: &library.history,
        runs: &runs.0,
        registry: &registry.0,
        window_runs: &runs.1,
    }
}

/// Starts the entry in a new tab, or returns its run in progress for the UI to show (unless Run Another); a Detached
/// entry starts with no tab. An Elevated entry, while `sudo` doesn't run inline, waits for Windows' prompt here and
/// opens in an administrator's window.
#[tauri::command]
pub async fn run_entry(
    library: State<'_, Library>,
    runs: State<'_, Runs>,
    registry: State<'_, Registry>,
    request: RunRequest,
) -> Result<RunStart, EntryError> {
    launcher(&library, &runs, &registry).run(request)
}

#[tauri::command]
pub async fn entry_details(
    library: State<'_, Library>,
    runs: State<'_, Runs>,
    registry: State<'_, Registry>,
    entry: EntryKey,
) -> Result<EntryDetails, EntryError> {
    launcher(&library, &runs, &registry).details(&entry)
}

/// The command line a run of the entry would have with `arguments` (none: the arguments of its last run).
#[tauri::command]
pub async fn command_line(
    library: State<'_, Library>,
    runs: State<'_, Runs>,
    registry: State<'_, Registry>,
    entry: EntryKey,
    arguments: Option<String>,
) -> Result<String, EntryError> {
    launcher(&library, &runs, &registry).command_line(&entry, arguments)
}

/// What changed since the registry file's latest import, which undoing it would overwrite.
#[tauri::command]
pub async fn registry_undo_conflicts(
    library: State<'_, Library>,
    runs: State<'_, Runs>,
    registry: State<'_, Registry>,
    entry: EntryKey,
) -> Result<Vec<RegistryConflict>, EntryError> {
    launcher(&library, &runs, &registry).registry_conflicts(&entry)
}

/// Undoes the registry file's latest import, in a tab named `title`.
#[tauri::command]
pub async fn undo_registry(
    library: State<'_, Library>,
    runs: State<'_, Runs>,
    registry: State<'_, Registry>,
    entry: EntryKey,
    title: String,
) -> Result<RunStart, EntryError> {
    launcher(&library, &runs, &registry).undo_registry(&entry, title)
}

/// Opens a regular terminal, PowerShell 7 with the user's profile, at `place`.
#[tauri::command]
pub async fn open_terminal(
    library: State<'_, Library>,
    runs: State<'_, Runs>,
    registry: State<'_, Registry>,
    place: TerminalPlace,
) -> Result<RunInfo, EntryError> {
    launcher(&library, &runs, &registry).open_terminal(place)
}

/// Types the entry's command in the terminal `run`, without entering it, or in a new terminal when `run` is none or busy.
#[tauri::command]
pub async fn insert_into_terminal(
    library: State<'_, Library>,
    runs: State<'_, Runs>,
    registry: State<'_, Registry>,
    entry: EntryKey,
    arguments: Option<String>,
    run: Option<RunId>,
) -> Result<RunInfo, EntryError> {
    launcher(&library, &runs, &registry).insert_into_terminal(&entry, arguments, run)
}

fn not_opened(detail: String) -> EntryError {
    EntryError::NotOpened { detail }
}

/// Opens the entry's file in an editor, never running it (`shell::edit_file`).
#[tauri::command]
pub async fn open_in_editor(
    library: State<'_, Library>,
    runs: State<'_, Runs>,
    registry: State<'_, Registry>,
    entry: EntryKey,
) -> Result<(), EntryError> {
    let file = launcher(&library, &runs, &registry).file(&entry)?;
    shell::in_background(
        move || shell::edit_file(&file).map_err(|error| not_opened(error.to_string())),
        not_opened,
    )
    .await
}

/// Shows the entry's file in the default folder app, selected.
#[tauri::command]
pub async fn reveal_in_folder(
    library: State<'_, Library>,
    runs: State<'_, Runs>,
    registry: State<'_, Registry>,
    entry: EntryKey,
) -> Result<(), EntryError> {
    let file = launcher(&library, &runs, &registry).file(&entry)?;
    shell::in_background(
        move || shell::show_in_folder(&file).map_err(|error| not_opened(error.to_string())),
        not_opened,
    )
    .await
}
