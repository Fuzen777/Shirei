//! Regular terminals: a PowerShell 7 prompt in a tab, with the user's profile and no script.
//!
//! A small hook, run after the profile, wraps the function PowerShell reads each command line with. It writes marks the
//! app picks out of the output: the shell is at its prompt (and in which folder), a command started (and its text), and
//! how it ended. The terminal itself ignores them. The user's own `prompt` isn't touched.

use std::ffi::OsString;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use ts_rs::TS;

use super::SpawnSpec;
use crate::sync::lock;

/// The shell of every regular terminal.
pub const PROGRAM: &str = "pwsh";

/// How long the profile has to bring the first prompt, before a shell with no marks is judged by what it runs instead.
const FIRST_PROMPT_LIMIT: Duration = Duration::from_secs(10);

/// The longest title made of a command, in characters.
const TITLE_LENGTH: usize = 80;

/// What a regular terminal is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TerminalInfo {
    /// The folder its prompt is in.
    #[ts(type = "string")]
    pub folder: PathBuf,
    /// The command it runs now, as typed; none at the prompt.
    pub command: Option<String>,
    /// Whether it runs something: closing it then asks first.
    pub busy: bool,
}

impl TerminalInfo {
    /// Its tab's title: the command it runs, else its folder's name.
    pub fn title(&self) -> String {
        if let Some(command) = &self.command {
            let line = command.trim().lines().next().unwrap_or_default();
            let mut title: String = line.chars().take(TITLE_LENGTH).collect();
            if title.len() < command.trim().len() {
                title.push('…');
            }
            return title;
        }
        self.folder.file_name().map_or_else(
            || self.folder.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }
}

/// What the hook says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    /// The command before ended, with this exit code.
    Finished { exit_code: Option<i32> },
    /// The shell waits at its prompt. No folder when it isn't in one (the registry's `HKCU:`).
    Prompt { folder: Option<PathBuf> },
    /// A command was entered and starts.
    Started { command: String },
}

/// A regular terminal's shell, followed through its marks.
pub struct Shell {
    /// Told apart by it, marks of another shell shown in this terminal (over `ssh`) count for nothing.
    id: String,
    state: Mutex<State>,
}

struct State {
    marks: MarkReader,
    info: TerminalInfo,
    prompted: bool,
    started_at: Instant,
    /// Typed for the user at the first prompt.
    first_input: Option<String>,
}

/// What reading some output changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ShellChange {
    pub info: Option<TerminalInfo>,
    /// To type now.
    pub input: Option<String>,
}

impl Shell {
    /// A shell about to start in `folder`, with `first_input` typed (not entered) at its first prompt.
    pub fn new(folder: PathBuf, first_input: Option<String>) -> Self {
        let random = || RandomState::new().build_hasher().finish();
        let id = format!("{:016x}", random());
        Self {
            state: Mutex::new(State {
                marks: MarkReader::new(&id),
                info: TerminalInfo {
                    folder,
                    command: None,
                    busy: false,
                },
                prompted: false,
                started_at: Instant::now(),
                first_input,
            }),
            id,
        }
    }

    /// How it starts: `program` with the user's profile, then the hook.
    pub fn spec(&self, program: PathBuf) -> SpawnSpec {
        let folder = self.info().folder;
        let script = hook(&self.id, &folder);
        SpawnSpec {
            program,
            arguments: ["-NoLogo", "-NoExit", "-EncodedCommand", &encoded(&script)]
                .map(OsString::from)
                .to_vec(),
            folder,
        }
    }

    pub fn info(&self) -> TerminalInfo {
        lock(&self.state).info.clone()
    }

    /// Whether its tab closes when it exits. One that ends before its first prompt couldn't start, so its tab stays to
    /// say why.
    pub fn closes_on_exit(&self) -> bool {
        let state = lock(&self.state);
        state.prompted || state.started_at.elapsed() >= FIRST_PROMPT_LIMIT
    }

    /// Whether a command runs, so a question on the screen is the command's rather than the prompt.
    pub fn runs_command(&self) -> bool {
        lock(&self.state).info.command.is_some()
    }

    /// Follows the marks in the output's next bytes.
    pub fn read(&self, bytes: &[u8]) -> ShellChange {
        let mut state = lock(&self.state);
        let before = state.info.clone();
        let mut input = None;
        for mark in state.marks.read(bytes) {
            match mark {
                Mark::Finished { .. } => {}
                Mark::Prompt { folder } => {
                    state.prompted = true;
                    state.info.command = None;
                    state.info.busy = false;
                    if let Some(folder) = folder {
                        state.info.folder = folder;
                    }
                    input = state.first_input.take().or(input);
                }
                Mark::Started { command } => {
                    state.info.command = Some(command);
                    state.info.busy = true;
                }
            }
        }
        ShellChange {
            info: (state.info != before).then(|| state.info.clone()),
            input,
        }
    }

    /// For a shell that gives no marks (PSReadLine is off): it's busy while it runs other processes.
    pub fn check_without_marks(&self, processes: impl FnOnce() -> usize) -> Option<TerminalInfo> {
        {
            let state = lock(&self.state);
            if state.prompted || state.started_at.elapsed() < FIRST_PROMPT_LIMIT {
                return None;
            }
        }
        let busy = processes() > 1;
        let mut state = lock(&self.state);
        if state.prompted || state.info.busy == busy {
            return None;
        }
        state.info.busy = busy;
        Some(state.info.clone())
    }
}

/// The script run after the profile. The profile may have moved elsewhere, so it goes back to the folder asked for.
fn hook(id: &str, folder: &Path) -> String {
    const HOOK: &str = r#"Set-Location -LiteralPath <FOLDER>
if ($function:PSConsoleHostReadLine) {
    $global:__shirei = @{ Read = $function:PSConsoleHostReadLine; Ran = $false }
    function global:PSConsoleHostReadLine {
        $succeeded = $?
        Set-StrictMode -Off
        $shirei = $global:__shirei
        $start = "$([char]27)]133;"
        $end = ";aid=<ID>$([char]7)"
        $marks = ''
        if ($shirei.Ran) {
            $code = if ($succeeded) { 0 } elseif ($global:LASTEXITCODE) { $global:LASTEXITCODE } else { 1 }
            $marks = "${start}D;$code$end"
            $shirei.Ran = $false
        }
        $location = $ExecutionContext.SessionState.Path.CurrentLocation
        $folder = if ($location.Provider.Name -eq 'FileSystem') { [uri]::EscapeDataString($location.ProviderPath) }
        [Console]::Write("$marks${start}B;cwd=$folder$end")
        # The function wrapped reads whether the last command succeeded too.
        if (-not $succeeded) { Write-Error ' ' -ErrorAction Ignore }
        $line = & $shirei.Read
        if ("$line".Trim()) {
            $shirei.Ran = $true
            $text = "$line"
            if ($text.Length -gt 4096) { $text = $text.Substring(0, 4096) }
            [Console]::Write("${start}C;cmd=$([uri]::EscapeDataString($text))$end")
        }
        $line
    }
}
"#;
    let hook = HOOK
        .replace("<ID>", id)
        .replace("<FOLDER>", &quoted(&folder.to_string_lossy()));
    if cfg!(test) {
        // What tests type stays out of the user's own command history.
        return format!("Set-PSReadLineOption -HistorySaveStyle SaveNothing\n{hook}");
    }
    hook
}

/// `text` as `-EncodedCommand` takes it: base64 of its UTF-16, so nothing needs quoting.
fn encoded(text: &str) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let byte = |index: usize| u32::from(chunk.get(index).copied().unwrap_or(0));
        let group = byte(0) << 16 | byte(1) << 8 | byte(2);
        for digit in 0..4 {
            encoded.push(if digit <= chunk.len() {
                char::from(DIGITS[(group >> (18 - 6 * digit) & 63) as usize])
            } else {
                '='
            });
        }
    }
    encoded
}

/// `text` as a PowerShell string that means exactly it. PowerShell takes curly quotes for straight ones.
fn quoted(text: &str) -> String {
    let mut quoted = String::from("'");
    for character in text.chars() {
        if matches!(character, '\'' | '‘' | '’' | '‚' | '‛') {
            quoted.push(character);
        }
        quoted.push(character);
    }
    quoted.push('\'');
    quoted
}

/// `spec` as it's typed at a PowerShell prompt in `folder`: going to its own folder first when it's another, since what
/// it runs may count on it. On one line, so nothing in it is entered by being typed.
pub fn typed_command(spec: &SpawnSpec, folder: &Path) -> String {
    let program = argument(&spec.program.to_string_lossy());
    let mut typed = String::new();
    if !same_folder(&spec.folder, folder) {
        typed = format!("cd {}; ", argument(&spec.folder.to_string_lossy()));
    }
    // A quoted name alone would be a string, not a command.
    if program.starts_with('\'') {
        typed.push_str("& ");
    }
    typed.push_str(&program);
    for part in &spec.arguments {
        typed.push(' ');
        typed.push_str(&argument(&part.to_string_lossy()));
    }
    let lines: Vec<&str> = typed
        .split(['\r', '\n'])
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines
        .join("; ")
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect()
}

/// One part of a command line, quoted only when PowerShell would read it otherwise. It splits `-a.b` and `-a:b`, so an
/// option is plain only when it's a name.
fn argument(text: &str) -> String {
    let is_option = text.starts_with('-');
    let plain = !text.is_empty()
        && text.chars().all(|character| {
            character.is_alphanumeric()
                || matches!(character, '-' | '_')
                || (!is_option && matches!(character, '.' | '\\' | '/' | ':' | '=' | '+'))
        });
    if plain { text.to_owned() } else { quoted(text) }
}

fn same_folder(first: &Path, second: &Path) -> bool {
    let plain = |path: &Path| {
        path.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    plain(first) == plain(second)
}

/// Picks one shell's marks out of its output, however it is cut into reads.
struct MarkReader {
    /// What every mark of the shell ends with, before the bell.
    signature: String,
    /// The output not decided on yet: a mark whose end hasn't come, or what may be the start of one.
    pending: Vec<u8>,
}

const MARK_START: &[u8] = b"\x1b]133;";
/// Longer than any mark the hook writes (a command's text is cut to 4096 characters, each up to 9 bytes escaped).
const LONGEST_MARK: usize = 64 * 1024;

impl MarkReader {
    fn new(id: &str) -> Self {
        Self {
            signature: format!(";aid={id}"),
            pending: Vec::new(),
        }
    }

    fn read(&mut self, bytes: &[u8]) -> Vec<Mark> {
        self.pending.extend_from_slice(bytes);
        let mut marks = Vec::new();
        let mut done = 0;
        loop {
            let left = &self.pending[done..];
            let Some(start) = left
                .windows(MARK_START.len())
                .position(|window| window == MARK_START)
            else {
                // The last bytes may start a mark the next read ends.
                done += left.len() - (MARK_START.len() - 1).min(left.len());
                break;
            };
            let body = &left[start + MARK_START.len()..];
            let Some(length) = body.iter().position(|&byte| matches!(byte, 0x07 | 0x1b)) else {
                done += if body.len() > LONGEST_MARK {
                    left.len()
                } else {
                    start
                };
                break;
            };
            marks.extend(self.mark(&body[..length]));
            done += start + MARK_START.len() + length;
        }
        self.pending.drain(..done);
        marks
    }

    fn mark(&self, body: &[u8]) -> Option<Mark> {
        let body = std::str::from_utf8(body)
            .ok()?
            .strip_suffix(self.signature.as_str())?;
        let (kind, value) = body.split_once(';')?;
        match kind {
            "D" => Some(Mark::Finished {
                exit_code: value.parse().ok(),
            }),
            "B" => {
                let folder = unescaped(value.strip_prefix("cwd=")?);
                Some(Mark::Prompt {
                    folder: (!folder.is_empty()).then(|| folder.into()),
                })
            }
            "C" => Some(Mark::Started {
                command: unescaped(value.strip_prefix("cmd=")?),
            }),
            _ => None,
        }
    }
}

/// Undoes `[uri]::EscapeDataString`: `%20` for a space.
fn unescaped(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut left = text.as_bytes();
    while let Some((&first, rest)) = left.split_first() {
        let escaped = (first == b'%')
            .then(|| rest.get(..2))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(escaped.unwrap_or(first));
        left = if escaped.is_some() { &rest[2..] } else { rest };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(shell: &Shell, body: &str) -> Vec<u8> {
        format!("\x1b]133;{body};aid={}\x07", shell.id).into_bytes()
    }

    #[test]
    fn follows_the_folder_and_the_command() {
        let shell = Shell::new("C:\\".into(), None);
        assert!(!shell.closes_on_exit());
        let info = shell
            .read(&mark(&shell, "B;cwd=C%3A%5CMy%20Apps%5CCaf%C3%A9"))
            .info;
        let info = info.expect("the folder changed");
        assert_eq!(info.folder, PathBuf::from("C:\\My Apps\\Café"));
        assert_eq!(info.title(), "Café");
        assert!(!info.busy && shell.closes_on_exit());

        let info = shell.read(&mark(&shell, "C;cmd=git%20status")).info;
        let info = info.expect("a command runs");
        assert!(info.busy && shell.runs_command());
        assert_eq!(info.title(), "git status");

        // Back at a prompt that isn't in a folder: the last one stays.
        let end = [mark(&shell, "D;1"), mark(&shell, "B;cwd=")].concat();
        let info = shell.read(&end).info.expect("the command ended");
        assert_eq!(info.title(), "Café");
        assert!(!info.busy);
        assert_eq!(shell.read(b"PS C:\\> "), ShellChange::default());
    }

    #[test]
    fn reads_marks_cut_anywhere_and_no_other_shells() {
        let shell = Shell::new("C:\\".into(), None);
        let output = [b"text\x1b]0;title\x07".to_vec(), mark(&shell, "C;cmd=ls")].concat();
        for cut in 0..output.len() {
            let mut reader = MarkReader::new(&shell.id);
            let mut marks = reader.read(&output[..cut]);
            marks.extend(reader.read(&output[cut..]));
            assert_eq!(
                marks,
                [Mark::Started {
                    command: "ls".into()
                }],
                "cut at {cut}"
            );
        }
        assert_eq!(
            shell.read(b"\x1b]133;C;cmd=ls\x07\x1b]133;C;cmd=ls;aid=other\x07"),
            ShellChange::default()
        );
    }

    #[test]
    fn a_shell_without_marks_is_busy_while_it_runs_others() {
        let shell = Shell::new("C:\\".into(), None);
        assert_eq!(shell.check_without_marks(|| 2), None);
        let past = Instant::now().checked_sub(FIRST_PROMPT_LIMIT);
        lock(&shell.state).started_at = past.expect("the PC has been on for a while");
        let info = shell.check_without_marks(|| 2).expect("turned busy");
        assert!(info.busy && info.command.is_none());
        assert_eq!(shell.check_without_marks(|| 3), None);
        let info = shell.check_without_marks(|| 1).expect("turned idle");
        assert!(!info.busy && shell.closes_on_exit());
        // Once a mark comes, only marks count.
        shell.read(&mark(&shell, "B;cwd=C%3A%5C"));
        assert_eq!(shell.check_without_marks(|| 2), None);
    }

    #[test]
    fn types_the_first_input_once() {
        let shell = Shell::new("C:\\".into(), Some("npm run dev".into()));
        let prompt = mark(&shell, "B;cwd=C%3A%5C");
        assert_eq!(shell.read(&prompt).input.as_deref(), Some("npm run dev"));
        assert_eq!(shell.read(&prompt).input, None);
    }

    #[test]
    fn a_long_command_is_cut_in_the_title() {
        let mut info = TerminalInfo {
            folder: "D:\\".into(),
            command: None,
            busy: false,
        };
        assert_eq!(info.title(), "D:\\");
        info.command = Some("first\nsecond".into());
        assert_eq!(info.title(), "first…");
        info.command = Some("x".repeat(200));
        assert_eq!(info.title().chars().count(), TITLE_LENGTH + 1);
    }

    #[test]
    fn encodes_as_powershell_reads_it() {
        assert_eq!(encoded("ls"), "bABzAA==");
        assert_eq!(encoded("dir"), "ZABpAHIA");
    }

    #[test]
    fn a_typed_command_is_quoted_for_powershell() {
        let spec = |program: &str, arguments: &[&str]| SpawnSpec {
            program: program.into(),
            arguments: arguments.iter().map(OsString::from).collect(),
            folder: "C:\\My Apps".into(),
        };
        let here = Path::new("c:/my apps/");
        assert_eq!(
            typed_command(
                &spec("pwsh", &["-NoProfile", "-File", "C:\\My Apps\\Go.ps1"]),
                here
            ),
            "pwsh -NoProfile -File 'C:\\My Apps\\Go.ps1'"
        );
        assert_eq!(
            typed_command(
                &spec("C:\\Program Files\\a.exe", &["it's", "", "-p:x=1"]),
                here
            ),
            "& 'C:\\Program Files\\a.exe' 'it''s' '' '-p:x=1'"
        );
        assert_eq!(
            typed_command(&spec("npm", &["run", "dev"]), Path::new("D:\\")),
            "cd 'C:\\My Apps'; npm run dev"
        );
        assert_eq!(
            typed_command(&spec("pwsh", &["-Command", "one\r\ntwo\tthree"]), here),
            "pwsh -Command 'one; two three'"
        );
    }
}
