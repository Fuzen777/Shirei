//! Every run of the app, by id: started, attached to terminals, stopped, rerun and closed.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use super::session::{Ended, RunOutput, RunSession};
use super::shell::{Shell, TerminalInfo};
use super::{
    OutputSink, RunError, RunHook, RunId, RunInfo, RunListener, RunState, SpawnSpec, StartOptions,
    TerminalSize, now_ms,
};
use crate::index::EntryKey;
use crate::sync::lock;

/// The app's runs, in progress and finished, until each is closed.
pub struct RunManager {
    shared: Arc<Shared>,
}

struct Shared {
    runs: Mutex<Runs>,
    ended: Condvar,
    listener: Arc<dyn RunListener>,
    /// Held from reading what a run in progress turned to until the listener is told, as two threads follow a run: what
    /// it hears last is then what is so.
    telling: Mutex<()>,
}

#[derive(Default)]
struct Runs {
    last_id: u32,
    by_id: BTreeMap<RunId, Run>,
    /// Runs removed from `by_id` while still running, kept until their process tree ends so hooks and history settle.
    closing: BTreeMap<RunId, Run>,
}

struct Run {
    info: RunInfo,
    spec: SpawnSpec,
    size: TerminalSize,
    output: Arc<Mutex<RunOutput>>,
    /// While it runs.
    session: Option<Arc<RunSession>>,
    /// True after `session` is cleared while its hook and listener still settle the ended state.
    settling: bool,
    hook: Option<Arc<dyn RunHook>>,
    /// A regular terminal's.
    shell: Option<Arc<Shell>>,
}

/// A program started by a shell in the background is told to ignore Ctrl+C, and so is everything it starts in turn. The
/// app itself may be started so (by a script that installs it), which would leave Ctrl+C dead in every terminal.
fn let_runs_take_ctrl_c() {
    #[cfg(windows)]
    // SAFETY: no handler is passed, only the setting that this process's children inherit.
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0);
    }
}

impl RunManager {
    pub fn new(listener: Arc<dyn RunListener>) -> Self {
        let_runs_take_ctrl_c();
        Self {
            shared: Arc::new(Shared {
                runs: Mutex::default(),
                ended: Condvar::new(),
                listener,
                telling: Mutex::default(),
            }),
        }
    }

    /// Starts `spec` as a new run named `title`: a run of `entry` with `arguments` (as typed), or a command line.
    pub fn start(
        &self,
        title: String,
        spec: SpawnSpec,
        entry: Option<EntryKey>,
        arguments: String,
    ) -> Result<RunInfo, RunError> {
        self.start_with(title, spec, entry, arguments, StartOptions::default())
    }

    /// `start`, with a hook told before the run starts and once it ends, and whether it is elevated.
    pub fn start_with(
        &self,
        title: String,
        spec: SpawnSpec,
        entry: Option<EntryKey>,
        arguments: String,
        options: StartOptions,
    ) -> Result<RunInfo, RunError> {
        let not_started = |reason: String| RunError::Start {
            program: spec.program.display().to_string(),
            reason,
        };
        if let Some(hook) = &options.hook {
            hook.starting().map_err(not_started)?;
        }
        let mut runs = lock(&self.shared.runs);
        runs.last_id += 1;
        let id = RunId(runs.last_id);
        let size = TerminalSize::default();
        let output = Arc::default();
        let session = match self.launch(id, &spec, size, &output, options.shell.clone()) {
            Ok(session) => session,
            Err(error) => {
                drop(runs);
                if let Some(hook) = &options.hook {
                    hook.ended(RunState::Failed);
                }
                return Err(error);
            }
        };
        let info = RunInfo {
            id,
            title,
            entry,
            arguments,
            state: RunState::Running,
            started_at: now_ms(),
            ended_at: None,
            exit_code: None,
            elevated: options.elevated,
            ongoing: options.ongoing,
            needs_input: false,
            terminal: options.shell.as_ref().map(|shell| shell.info()),
        };
        runs.by_id.insert(
            id,
            Run {
                info: info.clone(),
                spec,
                size,
                output,
                session: Some(session),
                settling: false,
                hook: options.hook,
                shell: options.shell,
            },
        );
        drop(runs);
        self.shared.listener.changed(&info);
        Ok(info)
    }

    /// Opens a regular terminal: `program`, PowerShell 7, in `folder`, with `first_input` typed at its first prompt.
    pub fn open_terminal(
        &self,
        program: PathBuf,
        folder: PathBuf,
        first_input: Option<String>,
    ) -> Result<RunInfo, RunError> {
        let shell = Arc::new(Shell::new(folder, first_input));
        self.start_with(
            shell.info().title(),
            shell.spec(program),
            None,
            String::new(),
            StartOptions {
                shell: Some(shell),
                ..StartOptions::default()
            },
        )
    }

    /// Starts a finished run again, under the same id, with its output cleared. Its terminal is detached and attaches
    /// again to show the new run from its start.
    pub fn restart(&self, id: RunId) -> Result<RunInfo, RunError> {
        let mut runs = lock(&self.shared.runs);
        let run = runs.by_id.get(&id).ok_or(RunError::UnknownRun)?;
        if run.session.is_some() || run.settling {
            return Err(RunError::StillRunning);
        }
        if let Some(hook) = &run.hook {
            hook.starting().map_err(|reason| RunError::Start {
                program: run.spec.program.display().to_string(),
                reason,
            })?;
        }
        let output = Arc::clone(&run.output);
        lock(&output).reset();
        let session = match self.launch(id, &run.spec, run.size, &output, run.shell.clone()) {
            Ok(session) => session,
            Err(error) => {
                if let Some(hook) = &run.hook {
                    hook.ended(RunState::Failed);
                }
                return Err(error);
            }
        };
        let run = runs.by_id.get_mut(&id).ok_or(RunError::UnknownRun)?;
        run.session = Some(session);
        run.info.state = RunState::Running;
        run.info.started_at = now_ms();
        run.info.ended_at = None;
        run.info.exit_code = None;
        let info = run.info.clone();
        drop(runs);
        self.shared.listener.changed(&info);
        Ok(info)
    }

    /// Starts a finished run again under `id` with fresh spec, title, entry, arguments, and options.
    pub fn restart_with(
        &self,
        id: RunId,
        title: String,
        spec: SpawnSpec,
        entry: Option<EntryKey>,
        arguments: String,
        options: StartOptions,
    ) -> Result<RunInfo, RunError> {
        let mut runs = lock(&self.shared.runs);
        let run = runs.by_id.get(&id).ok_or(RunError::UnknownRun)?;
        if run.session.is_some() || run.settling {
            return Err(RunError::StillRunning);
        }
        if let Some(hook) = &options.hook {
            hook.starting().map_err(|reason| RunError::Start {
                program: spec.program.display().to_string(),
                reason,
            })?;
        }
        let output = Arc::clone(&run.output);
        let size = run.size;
        lock(&output).reset();
        let session = match self.launch(id, &spec, size, &output, options.shell.clone()) {
            Ok(session) => session,
            Err(error) => {
                if let Some(hook) = &options.hook {
                    hook.ended(RunState::Failed);
                }
                return Err(error);
            }
        };
        let run = runs.by_id.get_mut(&id).ok_or(RunError::UnknownRun)?;
        run.spec = spec;
        run.hook = options.hook;
        run.info.terminal = options.shell.as_ref().map(|shell| shell.info());
        run.shell = options.shell;
        run.session = Some(session);
        run.info.title = title;
        run.info.entry = entry;
        run.info.arguments = arguments;
        run.info.elevated = options.elevated;
        run.info.ongoing = options.ongoing;
        run.info.state = RunState::Running;
        run.info.started_at = now_ms();
        run.info.ended_at = None;
        run.info.exit_code = None;
        let info = run.info.clone();
        drop(runs);
        self.shared.listener.changed(&info);
        Ok(info)
    }

    /// Stops a live run in tab `id`, waits for its hook and history to settle as Stopped, then starts the replacement
    /// in the same tab.
    pub fn stop_and_restart_with(
        &self,
        id: RunId,
        title: String,
        spec: SpawnSpec,
        entry: Option<EntryKey>,
        arguments: String,
        options: StartOptions,
    ) -> Result<RunInfo, RunError> {
        let session = {
            let runs = lock(&self.shared.runs);
            let run = runs.by_id.get(&id).ok_or(RunError::UnknownRun)?;
            run.session.clone()
        };
        if let Some(session) = session {
            session.stop();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut runs = lock(&self.shared.runs);
        loop {
            match runs.by_id.get(&id) {
                None => return Err(RunError::UnknownRun),
                Some(run) if run.session.is_none() && !run.settling => break,
                Some(_) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(RunError::StillRunning);
                    }
                    runs = self
                        .shared
                        .ended
                        .wait_timeout(runs, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            }
        }
        drop(runs);
        self.restart_with(id, title, spec, entry, arguments, options)
    }

    fn launch(
        &self,
        id: RunId,
        spec: &SpawnSpec,
        size: TerminalSize,
        output: &Arc<Mutex<RunOutput>>,
        shell: Option<Arc<Shell>>,
    ) -> Result<Arc<RunSession>, RunError> {
        let shared = Arc::downgrade(&self.shared);
        let asked = Weak::clone(&shared);
        let followed = Weak::clone(&shared);
        RunSession::start(
            spec,
            size,
            Arc::clone(output),
            shell,
            move |needs_input| Shared::input_changed(&asked, id, needs_input),
            move |info| Shared::terminal_changed(&followed, id, info),
            move |ended| Shared::ended(&shared, id, ended),
        )
    }

    /// Ends a run and everything it started. Its state turns to Stopped once it has ended.
    pub fn stop(&self, id: RunId) {
        if let Some(session) = self.session(id) {
            session.stop();
        }
    }

    pub fn stop_all(&self) {
        let sessions: Vec<_> = {
            let runs = lock(&self.shared.runs);
            runs.by_id
                .values()
                .chain(runs.closing.values())
                .filter_map(|run| run.session.clone())
                .collect()
        };
        for session in sessions {
            session.stop();
        }
    }

    /// Sends typed input to a run. Input to a finished run goes nowhere.
    pub fn write(&self, id: RunId, bytes: &[u8]) -> Result<(), RunError> {
        match self.session(id) {
            Some(session) => session.write(bytes),
            None => Ok(()),
        }
    }

    /// Resizes a run's pseudo-console to its terminal's new size. A Rerun starts at the last size.
    pub fn resize(&self, id: RunId, size: TerminalSize) {
        let session = {
            let mut runs = lock(&self.shared.runs);
            let Some(run) = runs.by_id.get_mut(&id) else {
                return;
            };
            run.size = size;
            run.session.clone()
        };
        if let Some(session) = session {
            session.resize(size);
        }
    }

    /// Gives `sink` the run's output so far, then its output as it comes, replacing the sink attached before.
    pub fn attach(&self, id: RunId, sink: Box<dyn OutputSink>) -> Result<(), RunError> {
        let output = self.output(id).ok_or(RunError::UnknownRun)?;
        lock(&output).attach(sink);
        Ok(())
    }

    /// Stops passing the run's output on. It is still kept for the next attach.
    pub fn detach(&self, id: RunId) {
        if let Some(output) = self.output(id) {
            lock(&output).detach();
        }
    }

    /// Forgets a run, stopping it first if it still runs. A run closed while in progress stays in `closing` until its
    /// process tree ends, so its hook and history still settle as Stopped and `RunListener::closed` runs.
    pub fn close(&self, id: RunId) {
        let session = {
            let mut runs = lock(&self.shared.runs);
            let Some(run) = runs.by_id.remove(&id) else {
                return;
            };
            let session = run.session.clone();
            if session.is_some() {
                runs.closing.insert(id, run);
            }
            session
        };
        if let Some(session) = session {
            session.stop();
        }
    }

    /// The newest run of `entry` still running, if any.
    pub fn running_run_of(&self, entry: &EntryKey) -> Option<RunInfo> {
        lock(&self.shared.runs)
            .by_id
            .values()
            .rev()
            .find(|run| run.session.is_some() && run.info.entry.as_ref() == Some(entry))
            .map(|run| run.info.clone())
    }

    /// The newest finished (and settled) run of `entry`, if any.
    pub fn finished_run_of(&self, entry: &EntryKey) -> Option<RunInfo> {
        lock(&self.shared.runs)
            .by_id
            .values()
            .rev()
            .find(|run| {
                run.session.is_none() && !run.settling && run.info.entry.as_ref() == Some(entry)
            })
            .map(|run| run.info.clone())
    }

    /// Every run, oldest first.
    pub fn list(&self) -> Vec<RunInfo> {
        lock(&self.shared.runs)
            .by_id
            .values()
            .map(|run| run.info.clone())
            .collect()
    }

    fn session(&self, id: RunId) -> Option<Arc<RunSession>> {
        lock(&self.shared.runs).by_id.get(&id)?.session.clone()
    }

    fn output(&self, id: RunId) -> Option<Arc<Mutex<RunOutput>>> {
        lock(&self.shared.runs)
            .by_id
            .get(&id)
            .map(|run| Arc::clone(&run.output))
    }
}

impl Shared {
    /// Records that a run started or stopped waiting for an answer, and tells the listener. Nothing for a closed run.
    fn input_changed(shared: &Weak<Self>, id: RunId, needs_input: bool) {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let _telling = lock(&shared.telling);
        let info = {
            let mut runs = lock(&shared.runs);
            let Some(run) = runs.by_id.get_mut(&id) else {
                return;
            };
            run.info.needs_input = needs_input;
            run.info.clone()
        };
        shared.listener.input_changed(&info);
    }

    /// Records what a regular terminal does now, in its title too, and tells the listener. Nothing for a closed one.
    fn terminal_changed(shared: &Weak<Self>, id: RunId, terminal: TerminalInfo) {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let _telling = lock(&shared.telling);
        let info = {
            let mut runs = lock(&shared.runs);
            let Some(run) = runs.by_id.get_mut(&id) else {
                return;
            };
            run.info.title = terminal.title();
            run.info.terminal = Some(terminal);
            run.info.clone()
        };
        shared.listener.terminal_changed(&info);
    }

    /// Records how a run ended and tells the listener. A run closed while still running notifies `closed` instead of
    /// `changed`, so the UI never puts its tab back; so does a regular terminal whose shell exits, which closes it.
    fn ended(shared: &Weak<Self>, id: RunId, ended: Ended) {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let (info, hook, was_closed) = {
            let mut runs = lock(&shared.runs);
            let shell_exited = |run: &Run| {
                run.shell
                    .as_ref()
                    .is_some_and(|shell| shell.closes_on_exit())
            };
            if runs.by_id.get(&id).is_some_and(shell_exited)
                && let Some(run) = runs.by_id.remove(&id)
            {
                runs.closing.insert(id, run);
            }
            let (mut run_owned, run_ref, was_closed) = if let Some(run) = runs.by_id.get_mut(&id) {
                (None, Some(run), false)
            } else if let Some(run) = runs.closing.remove(&id) {
                (Some(run), None, true)
            } else {
                return;
            };
            let run = run_ref.unwrap_or_else(|| run_owned.as_mut().expect("closing run"));
            run.session = None;
            if !was_closed {
                run.settling = true;
            }
            run.info.state = match ended {
                Ended { stopped: true, .. } => RunState::Stopped,
                Ended {
                    exit_code: Some(0), ..
                } => RunState::Succeeded,
                Ended { .. } => RunState::Failed,
            };
            run.info.exit_code = ended.exit_code;
            run.info.ended_at = Some(now_ms());
            run.info.needs_input = false;
            (run.info.clone(), run.hook.clone(), was_closed)
        };
        if let Some(hook) = hook {
            hook.ended(info.state);
        }
        if was_closed {
            shared.listener.closed(&info);
        } else {
            shared.listener.changed(&info);
            if let Some(run) = lock(&shared.runs).by_id.get_mut(&id) {
                run.settling = false;
            }
            shared.ended.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Condvar;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    /// Every test that starts a program ends within this, or fails and stops its runs.
    const TIME_LIMIT: Duration = Duration::from_secs(10);

    #[derive(Default)]
    struct Recorder {
        changes: Mutex<Vec<RunInfo>>,
        closed: Mutex<Vec<RunInfo>>,
        /// Each `needs_input` a run turned to.
        inputs: Mutex<Vec<bool>>,
        /// Each thing a regular terminal turned to.
        terminals: Mutex<Vec<RunInfo>>,
        changed: Condvar,
    }

    impl RunListener for Recorder {
        fn terminal_changed(&self, run: &RunInfo) {
            lock(&self.terminals).push(run.clone());
        }

        fn changed(&self, run: &RunInfo) {
            lock(&self.changes).push(run.clone());
            self.changed.notify_all();
        }

        fn closed(&self, run: &RunInfo) {
            lock(&self.closed).push(run.clone());
            self.changed.notify_all();
        }

        fn input_changed(&self, run: &RunInfo) {
            lock(&self.inputs).push(run.needs_input);
        }
    }

    impl Recorder {
        /// The run's state once it has ended, or a failure after `limit`.
        fn wait_for_end(&self, id: RunId, limit: Duration) -> RunInfo {
            let deadline = Instant::now() + limit;
            let mut changes = lock(&self.changes);
            loop {
                if let Some(ended) = changes
                    .iter()
                    .find(|change| change.id == id && change.state != RunState::Running)
                {
                    return ended.clone();
                }
                let left = deadline.saturating_duration_since(Instant::now());
                assert!(!left.is_zero(), "the run didn't end within {limit:?}");
                changes = self
                    .changed
                    .wait_timeout(changes, left)
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0;
            }
        }

        /// The closed run's final state once its process tree ends, or a failure after `limit`.
        fn wait_for_close(&self, id: RunId, limit: Duration) -> RunInfo {
            let deadline = Instant::now() + limit;
            let mut closed = lock(&self.closed);
            loop {
                if let Some(ended) = closed.iter().find(|change| change.id == id) {
                    return ended.clone();
                }
                let left = deadline.saturating_duration_since(Instant::now());
                assert!(
                    !left.is_zero(),
                    "the closed run didn't end within {limit:?}"
                );
                closed = self
                    .changed
                    .wait_timeout(closed, left)
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0;
            }
        }
    }

    #[derive(Clone, Default)]
    struct Collector(Arc<Mutex<Vec<u8>>>);

    impl OutputSink for Collector {
        fn scrollback(&mut self, bytes: Vec<u8>) {
            lock(&self.0).extend(bytes);
        }

        fn output(&mut self, bytes: &[u8]) {
            lock(&self.0).extend_from_slice(bytes);
        }
    }

    impl Collector {
        fn text(&self) -> String {
            String::from_utf8_lossy(&lock(&self.0)).into_owned()
        }
    }

    /// Runs `test` with a new manager, failing it and stopping its runs if it takes longer than `TIME_LIMIT`.
    fn within_time_limit(test: impl FnOnce(&RunManager, &Recorder) + Send + 'static) {
        let recorder = Arc::new(Recorder::default());
        let manager = Arc::new(RunManager::new(recorder.clone()));
        let (done, finished) = mpsc::channel();
        let tested = Arc::clone(&manager);
        thread::spawn(move || {
            test(&tested, &recorder);
            let _ = done.send(());
        });
        match finished.recv_timeout(TIME_LIMIT) {
            Ok(()) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                manager.stop_all();
                panic!("the test didn't finish within {TIME_LIMIT:?}");
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("the test failed"),
        }
    }

    fn command_line(text: &str) -> SpawnSpec {
        SpawnSpec::command_line(text, std::env::temp_dir())
    }

    #[test]
    fn echo_shows_its_text_and_succeeds() {
        within_time_limit(|manager, recorder| {
            let run = manager
                .start(
                    "echo".into(),
                    command_line("echo hello"),
                    None,
                    String::new(),
                )
                .expect("starts");
            let output = Collector::default();
            manager
                .attach(run.id, Box::new(output.clone()))
                .expect("attaches");
            let ended = recorder.wait_for_end(run.id, Duration::from_secs(5));
            assert_eq!(ended.state, RunState::Succeeded);
            assert_eq!(ended.exit_code, Some(0));
            assert!(
                output.text().contains("hello"),
                "output: {:?}",
                output.text()
            );
        });
    }

    #[cfg(windows)]
    #[test]
    fn a_question_needs_input_until_it_is_answered() {
        within_time_limit(|manager, recorder| {
            let run = manager
                .start(
                    "ask".into(),
                    command_line("set /p answer=Press Enter to go on "),
                    None,
                    String::new(),
                )
                .expect("starts");
            let started_at = Instant::now();
            while !manager.list()[0].needs_input {
                assert!(
                    started_at.elapsed() < Duration::from_secs(6),
                    "the question wasn't noticed"
                );
                thread::sleep(Duration::from_millis(20));
            }
            manager.write(run.id, b"yes\r").expect("answers");
            let ended = recorder.wait_for_end(run.id, Duration::from_secs(3));
            assert!(!ended.needs_input);
            assert_eq!(lock(&recorder.inputs).first(), Some(&true));
        });
    }

    #[cfg(windows)]
    #[test]
    fn waiting_for_another_program_needs_no_input() {
        within_time_limit(|manager, recorder| {
            let run = manager
                .start(
                    "work".into(),
                    command_line(
                        r#"powershell -NoProfile -Command "Write-Host -NoNewline Working...; $lines = ping -n 4 127.0.0.1""#,
                    ),
                    None,
                    String::new(),
                )
                .expect("starts");
            recorder.wait_for_end(run.id, Duration::from_secs(9));
            assert!(lock(&recorder.inputs).is_empty());
        });
    }

    #[test]
    fn an_exit_code_is_kept() {
        within_time_limit(|manager, recorder| {
            let run = manager
                .start("exit".into(), command_line("exit 3"), None, String::new())
                .expect("starts");
            let ended = recorder.wait_for_end(run.id, Duration::from_secs(5));
            assert_eq!(ended.state, RunState::Failed);
            assert_eq!(ended.exit_code, Some(3));
        });
    }

    #[cfg(windows)]
    fn wait_for_active_processes(session: &RunSession, minimum: u32, limit: Duration) {
        let started_at = Instant::now();
        while session.active_processes() < minimum {
            assert!(
                started_at.elapsed() < limit,
                "expected at least {minimum} active processes within {limit:?}, got {}",
                session.active_processes()
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(windows)]
    #[test]
    fn stop_ends_the_run_and_everything_it_started() {
        within_time_limit(|manager, recorder| {
            // cmd, then ping as its child.
            let run = manager
                .start(
                    "ping".into(),
                    command_line("ping -n 30 127.0.0.1"),
                    None,
                    String::new(),
                )
                .expect("starts");
            let session = manager.session(run.id).expect("runs");
            wait_for_active_processes(&session, 2, Duration::from_secs(5));

            let stopped_at = Instant::now();
            manager.stop(run.id);
            let ended = recorder.wait_for_end(run.id, Duration::from_secs(2));
            assert_eq!(ended.state, RunState::Stopped);
            while session.active_processes() > 0 {
                assert!(
                    stopped_at.elapsed() < Duration::from_secs(2),
                    "a process outlived Stop"
                );
                thread::sleep(Duration::from_millis(20));
            }
        });
    }

    #[test]
    fn rerun_starts_again_under_the_same_id() {
        within_time_limit(|manager, recorder| {
            let run = manager
                .start(
                    "echo".into(),
                    command_line("echo again"),
                    None,
                    String::new(),
                )
                .expect("starts");
            recorder.wait_for_end(run.id, Duration::from_secs(5));
            lock(&recorder.changes).clear();
            let rerun = manager.restart(run.id).expect("restarts");
            assert_eq!(rerun.id, run.id);
            assert_eq!(rerun.state, RunState::Running);
            let ended = recorder.wait_for_end(run.id, Duration::from_secs(5));
            assert_eq!(ended.state, RunState::Succeeded);
        });
    }

    #[derive(Default)]
    struct EndedStateHook(Mutex<Option<RunState>>);

    impl RunHook for EndedStateHook {
        fn starting(&self) -> Result<(), String> {
            Ok(())
        }

        fn ended(&self, state: RunState) {
            *lock(&self.0) = Some(state);
        }
    }

    #[cfg(windows)]
    #[test]
    fn closing_a_running_run_stops_it_runs_its_hook_and_notifies_closed() {
        within_time_limit(|manager, recorder| {
            let hook = Arc::new(EndedStateHook::default());
            let run = manager
                .start_with(
                    "ping".into(),
                    command_line("ping -n 30 127.0.0.1"),
                    None,
                    String::new(),
                    StartOptions {
                        hook: Some(hook.clone()),
                        elevated: false,
                        ongoing: false,
                        shell: None,
                    },
                )
                .expect("starts");
            let session = manager.session(run.id).expect("runs");
            wait_for_active_processes(&session, 2, Duration::from_secs(5));

            let closed_at = Instant::now();
            manager.close(run.id);
            assert!(manager.list().is_empty(), "removed from list immediately");

            let closed = recorder.wait_for_close(run.id, Duration::from_secs(3));
            assert_eq!(closed.state, RunState::Stopped);
            assert_eq!(*lock(&hook.0), Some(RunState::Stopped));
            assert_eq!(
                lock(&recorder.changes)
                    .iter()
                    .filter(|change| change.id == run.id)
                    .map(|change| change.state)
                    .collect::<Vec<_>>(),
                vec![RunState::Running],
                "no post-close changed event should fire"
            );
            while session.active_processes() > 0 {
                assert!(
                    closed_at.elapsed() < Duration::from_secs(2),
                    "a process outlived close"
                );
                thread::sleep(Duration::from_millis(20));
            }
        });
    }

    #[test]
    fn closing_a_finished_run_forgets_it_without_closed_event() {
        within_time_limit(|manager, recorder| {
            let run = manager
                .start(
                    "echo".into(),
                    command_line("echo done"),
                    None,
                    String::new(),
                )
                .expect("starts");
            recorder.wait_for_end(run.id, Duration::from_secs(5));
            manager.close(run.id);
            assert!(manager.list().is_empty());
            assert!(lock(&recorder.closed).is_empty());
        });
    }

    #[test]
    fn restart_with_replaces_spec_arguments_and_clears_output() {
        within_time_limit(|manager, recorder| {
            let run = manager
                .start(
                    "first".into(),
                    command_line("echo first"),
                    None,
                    "first-arg".into(),
                )
                .expect("starts");
            recorder.wait_for_end(run.id, Duration::from_secs(5));
            lock(&recorder.changes).clear();

            let restarted = manager
                .restart_with(
                    run.id,
                    "second".into(),
                    command_line("echo second"),
                    None,
                    "second-arg".into(),
                    StartOptions::default(),
                )
                .expect("restarts with fresh spec");
            assert_eq!(restarted.id, run.id);
            assert_eq!(restarted.title, "second");
            assert_eq!(restarted.arguments, "second-arg");

            let output = Collector::default();
            manager
                .attach(run.id, Box::new(output.clone()))
                .expect("attaches");
            let ended = recorder.wait_for_end(run.id, Duration::from_secs(5));
            assert_eq!(ended.state, RunState::Succeeded);
            let text = output.text();
            assert!(text.contains("second"), "output: {text:?}");
            assert!(!text.contains("first"), "output: {text:?}");
        });
    }

    #[cfg(windows)]
    #[test]
    fn stop_and_restart_with_stops_live_run_and_restarts_same_tab() {
        within_time_limit(|manager, recorder| {
            let hook = Arc::new(EndedStateHook::default());
            let run = manager
                .start_with(
                    "ping".into(),
                    command_line("ping -n 30 127.0.0.1"),
                    None,
                    "old".into(),
                    StartOptions {
                        hook: Some(hook.clone()),
                        elevated: false,
                        ongoing: false,
                        shell: None,
                    },
                )
                .expect("starts");
            let old_session = manager.session(run.id).expect("runs");
            wait_for_active_processes(&old_session, 2, Duration::from_secs(5));
            lock(&recorder.changes).clear();

            let restarted = manager
                .stop_and_restart_with(
                    run.id,
                    "echo".into(),
                    command_line("echo restarted"),
                    None,
                    "new".into(),
                    StartOptions::default(),
                )
                .expect("stops and restarts");
            assert_eq!(restarted.id, run.id);
            assert_eq!(restarted.arguments, "new");
            assert_eq!(*lock(&hook.0), Some(RunState::Stopped));

            let output = Collector::default();
            manager
                .attach(run.id, Box::new(output.clone()))
                .expect("attaches");
            let deadline = Instant::now() + Duration::from_secs(5);
            let states = loop {
                let collected: Vec<_> = lock(&recorder.changes)
                    .iter()
                    .filter(|change| change.id == run.id)
                    .map(|change| change.state)
                    .collect();
                if collected.len() >= 3 {
                    break collected;
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for restarted run to finish; got {collected:?}"
                );
                thread::sleep(Duration::from_millis(20));
            };
            assert!(output.text().contains("restarted"));
            assert_eq!(
                states,
                vec![RunState::Stopped, RunState::Running, RunState::Succeeded]
            );
            let settled_at = Instant::now();
            while old_session.active_processes() > 0 {
                assert!(
                    settled_at.elapsed() < Duration::from_secs(2),
                    "old ping outlived stop_and_restart_with"
                );
                thread::sleep(Duration::from_millis(20));
            }
        });
    }

    /// Waits for a run to be as `wanted`, or fails after 8 seconds.
    #[cfg(windows)]
    fn wait_until(manager: &RunManager, what: &str, wanted: impl Fn(&RunInfo) -> bool) -> RunInfo {
        let started_at = Instant::now();
        loop {
            if let Some(run) = manager.list().into_iter().find(&wanted) {
                return run;
            }
            assert!(
                started_at.elapsed() < Duration::from_secs(8),
                "{what}: {:?}",
                manager.list()
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(windows)]
    fn is_at_prompt_in(run: &RunInfo, folder: &str) -> bool {
        run.terminal.as_ref().is_some_and(|terminal| {
            !terminal.busy
                && terminal
                    .folder
                    .to_string_lossy()
                    .eq_ignore_ascii_case(folder)
        })
    }

    #[cfg(windows)]
    #[test]
    fn a_terminal_follows_its_folder_and_commands_and_closes_on_exit() {
        within_time_limit(|manager, recorder| {
            // Typed at the first prompt, but not entered.
            let run = manager
                .open_terminal("pwsh".into(), "C:\\".into(), Some("cd C:\\Windows".into()))
                .expect("opens");
            assert!(!run.in_progress());
            let output = Collector::default();
            manager
                .attach(run.id, Box::new(output.clone()))
                .expect("attaches");
            let started_at = Instant::now();
            while !output.text().contains("Windows") {
                assert!(started_at.elapsed() < Duration::from_secs(8), "no prompt");
                thread::sleep(Duration::from_millis(20));
            }
            thread::sleep(Duration::from_millis(1200));
            assert!(
                lock(&recorder.inputs).is_empty(),
                "a prompt isn't a question"
            );
            manager.write(run.id, b"\r").expect("enters");
            let moved = wait_until(manager, "didn't move", |run| {
                is_at_prompt_in(run, "C:\\Windows")
            });
            assert_eq!(moved.title, "Windows");

            manager.write(run.id, b"Read-Host 'Name'\r").expect("asks");
            let asking = wait_until(manager, "didn't ask", |run| run.needs_input);
            assert!(asking.in_progress());
            assert_eq!(asking.title, "Read-Host 'Name'");
            manager.write(run.id, b"me\r").expect("answers");
            wait_until(manager, "didn't go on", |run| {
                !run.needs_input && !run.in_progress()
            });

            manager.write(run.id, b"exit 3\r").expect("exits");
            recorder.wait_for_close(run.id, Duration::from_secs(5));
            assert!(manager.list().is_empty());
        });
    }

    #[cfg(windows)]
    #[test]
    fn closing_a_terminal_ends_what_it_started() {
        within_time_limit(|manager, recorder| {
            let run = manager
                .open_terminal("pwsh".into(), "C:\\".into(), None)
                .expect("opens");
            wait_until(manager, "no prompt", |run| reached_prompt(run, manager));
            let session = manager.session(run.id).expect("runs");
            manager
                .write(run.id, b"ping -n 30 127.0.0.1\r")
                .expect("types");
            wait_until(manager, "isn't busy", RunInfo::in_progress);
            wait_for_active_processes(&session, 2, Duration::from_secs(5));
            manager.close(run.id);
            recorder.wait_for_close(run.id, Duration::from_secs(3));
            assert_eq!(session.active_processes(), 0);
        });
    }

    #[cfg(windows)]
    fn reached_prompt(run: &RunInfo, manager: &RunManager) -> bool {
        lock(&manager.shared.runs)
            .by_id
            .get(&run.id)
            .and_then(|run| run.shell.as_ref())
            .is_some_and(|shell| shell.closes_on_exit())
    }
}
