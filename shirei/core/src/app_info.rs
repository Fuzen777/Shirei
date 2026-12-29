use serde::Serialize;
use ts_rs::TS;

use crate::appearance::ResolvedTheme;

/// What the UI needs to know about the running app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppInfo {
    /// The app's version, from package.json.
    pub version: String,
    /// Shirei Dev, which runs beside the daily app with its own data.
    pub is_dev: bool,
    /// Whether this Windows build supports Windows 11's Mica backdrop.
    pub supports_mica_backdrop: bool,
    /// Whether this Windows build supports Acrylic translucency (Windows 10 v1809+ and Windows 11).
    pub supports_acrylic_backdrop: bool,
    /// Windows' build number (26100 for Windows 11 24H2), which xterm.js needs to read a pseudo-console's output
    /// right; 0 when it can't be read.
    pub windows_build: u32,
    /// Whether Windows started the app at sign-in (`--in-tray`): the window then stays hidden until it is asked for.
    pub started_in_tray: bool,
    /// Where the app keeps its settings, history and undo files, for Settings → About; empty when Windows can't say.
    pub data_folder: String,
    /// Windows' current light or dark mode at startup so `Theme::Auto` locks CSS and terminals to DWM from frame one.
    pub system_theme: Option<ResolvedTheme>,
    /// Install classification: `"installed"`, `"portable"`, `"orphanedInstall"`, or `"other"`.
    pub install_status: String,
    /// Where data is currently stored: `"local"` (beside the app) or `"appdata"`.
    pub data_location: String,
    /// Alternate data folder path shown when offering to move storage.
    pub other_data_folder: String,
    /// Whether the app folder is writable so local `data\` storage can be used.
    pub can_use_local_data: bool,
    /// Reason why local storage beside the app is unavailable, if any.
    pub read_only_reason: Option<String>,
}
