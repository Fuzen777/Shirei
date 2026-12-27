//! Whether a run is waiting for the user's answer.
//!
//! Windows says when a program is blocked reading its console (`ProcessTree::reads_console`), but a server listening for
//! keys looks the same as a question; and some programs (`choice`, Node) wait another way. So the screen has its say: a
//! question leaves its line unfinished, with the cursor after it. A run waits when its line is unfinished and either a
//! program reads the console, or the output has gone quiet on a line that reads as a question.
//!
//! The screen is followed on a thread of its own, away from the one that carries the output to the terminal.

use std::mem;
use std::num::NonZero;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::TerminalSize;
use crate::sync::lock;

/// How often a run is checked.
const CHECK_INTERVAL: Duration = Duration::from_millis(500);

/// How long the output is quiet before a program reading the console counts as waiting.
const QUIET_BEFORE_READING: Duration = Duration::from_millis(400);

/// How long it is quiet before a line that reads as a question counts by itself.
const QUIET_BEFORE_QUESTION: Duration = Duration::from_secs(2);

/// Checks in a row that must find a run no longer waiting on a line still there: between two keys typed, a program is
/// for an instant not reading.
const CHECKS_TO_CLEAR: u32 = 2;

/// Output not looked at yet is cut to its last `KEPT_OUTPUT` bytes past this: only the end of a flood is on the screen.
const MOST_OUTPUT: usize = 1024 * 1024;
const KEPT_OUTPUT: usize = 64 * 1024;

/// A run's output on its way to the thread that follows its screen.
pub struct Watched {
    pending: Mutex<Pending>,
    wake: Condvar,
}

struct Pending {
    output: Vec<u8>,
    size: TerminalSize,
    last_output: Instant,
    ended: bool,
}

impl Watched {
    pub fn new(size: TerminalSize) -> Self {
        Self {
            pending: Mutex::new(Pending {
                output: Vec::new(),
                size,
                last_output: Instant::now(),
                ended: false,
            }),
            wake: Condvar::new(),
        }
    }

    pub fn push(&self, bytes: &[u8]) {
        let mut pending = lock(&self.pending);
        pending.output.extend_from_slice(bytes);
        if pending.output.len() > MOST_OUTPUT {
            let dropped = pending.output.len() - KEPT_OUTPUT;
            pending.output.drain(..dropped);
        }
        pending.last_output = Instant::now();
    }

    pub fn resize(&self, size: TerminalSize) {
        lock(&self.pending).size = size;
    }

    /// Ends `follow`.
    pub fn end(&self) {
        lock(&self.pending).ended = true;
        self.wake.notify_all();
    }

    /// Follows the run until `end`, calling `on_change` each time it starts or stops waiting. `reads_console` says
    /// whether one of its programs is reading the console; it is asked only while a line is unfinished. `may_ask` is
    /// asked at each check whether a question can be on the screen at all. In a regular terminal (`in_shell`), a shell
    /// or another program's own prompt (`>>>`) isn't a question.
    pub fn follow(
        &self,
        in_shell: bool,
        may_ask: impl Fn() -> bool,
        reads_console: impl Fn() -> bool,
        on_change: impl Fn(bool),
    ) {
        let mut size = lock(&self.pending).size;
        let mut screen = vt100::Parser::new(cells(size.rows), cells(size.columns), 0);
        let mut decision = Decision::default();
        let mut prompt = None;
        loop {
            let pending = lock(&self.pending);
            let mut pending = self
                .wake
                .wait_timeout_while(pending, CHECK_INTERVAL, |pending| !pending.ended)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            if pending.ended {
                return;
            }
            let output = mem::take(&mut pending.output);
            let new_size = pending.size;
            let quiet = pending.last_output.elapsed();
            drop(pending);

            if new_size != size {
                size = new_size;
                screen
                    .screen_mut()
                    .set_size(cells(size.rows), cells(size.columns));
            }
            screen.process(&output);
            let was_waiting = decision.waiting;
            let line = may_ask()
                .then(|| unfinished_line(screen.screen()))
                .flatten()
                .filter(|line| !(in_shell && is_prompt(line, &mut prompt)));
            decision.check(line, quiet, &reads_console);
            if decision.waiting != was_waiting {
                on_change(decision.waiting);
            }
        }
    }
}

/// A screen's side, at least one cell.
fn cells(side: u16) -> NonZero<u16> {
    NonZero::new(side).unwrap_or(NonZero::<u16>::MIN)
}

/// Whether the run is waiting, from one check to the next.
#[derive(Default)]
struct Decision {
    waiting: bool,
    /// The question that made it wait by its text alone. Typing an answer after it changes the line, not the wait.
    asked: Option<String>,
    misses: u32,
}

impl Decision {
    fn check(
        &mut self,
        line: Option<String>,
        quiet: Duration,
        reads_console: impl FnOnce() -> bool,
    ) {
        let Some(line) = line else {
            *self = Self::default();
            return;
        };
        let reading = (self.waiting || quiet >= QUIET_BEFORE_READING) && reads_console();
        let still_asked = self
            .asked
            .as_ref()
            .is_some_and(|asked| line.starts_with(asked.as_str()));
        if !still_asked {
            self.asked = (!reading && quiet >= QUIET_BEFORE_QUESTION && reads_as_question(&line))
                .then_some(line);
        }
        if reading || self.asked.is_some() {
            self.waiting = true;
            self.misses = 0;
        } else if self.waiting {
            self.misses += 1;
            if self.misses >= CHECKS_TO_CLEAR {
                *self = Self::default();
            }
        }
    }
}

/// The text before the cursor on its line, from the line's first row when it wraps. None when there is none (the last
/// line was finished), or while a full-screen program has the screen.
fn unfinished_line(screen: &vt100::Screen) -> Option<String> {
    if screen.alternate_screen() {
        return None;
    }
    let (row, column) = screen.cursor_position();
    let mut first_row = row;
    while first_row > 0 && screen.row_wrapped(first_row - 1) {
        first_row -= 1;
    }
    let text = screen.contents_between(first_row, 0, row, column);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Whether a line is a program's own prompt (`PS C:\>`, `>>>`, `user@host:~$`), with or without a command being typed
/// after it. `known` keeps the last one seen.
fn is_prompt(line: &str, known: &mut Option<String>) -> bool {
    if line.ends_with(['>', '$', '#', '%', '❯', '➜', 'λ']) {
        *known = Some(line.to_owned());
        return true;
    }
    known
        .as_ref()
        .is_some_and(|prompt| line.starts_with(prompt.as_str()))
}

/// Whether a line reads as a question by itself: it ends in `?` or `:`, or offers yes and no.
fn reads_as_question(line: &str) -> bool {
    if line.ends_with(['?', ':']) {
        return true;
    }
    let Some(offered) = line
        .strip_suffix([']', ')'])
        .and_then(|rest| rest.rfind(['[', '(']).map(|start| &rest[start + 1..]))
    else {
        return false;
    };
    matches!(
        offered.to_lowercase().as_str(),
        "y/n" | "yes/no" | "n/y" | "no/yes" | "y,n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(5);

    fn line_of(output: &[u8]) -> Option<String> {
        let mut parser = vt100::Parser::new(cells(30), cells(60), 0);
        parser.process(output);
        unfinished_line(parser.screen())
    }

    #[test]
    fn finds_the_line_the_cursor_is_left_on() {
        assert_eq!(
            line_of(b"\x1b[2J\x1b[Hhello\r\nPick:\x1b[1C\x1b]0;a title\x07\x1b[?25h").as_deref(),
            Some("Pick:")
        );
        // Node draws the screen again below its question, then goes back to it.
        assert_eq!(
            line_of(b"Name:\x1b[K\r\n\x1b[K\r\n\x1b[K\x1b[1;7H").as_deref(),
            Some("Name:")
        );
        assert_eq!(line_of(b"ready, press h\r\n"), None);
        assert_eq!(line_of(b""), None);
        assert_eq!(line_of(b"\x1b[?1049hFile name:"), None);
    }

    #[test]
    fn joins_a_wrapped_question() {
        let question = format!("Pick {}:", "a long name ".repeat(8).trim());
        assert_eq!(line_of(question.as_bytes()), Some(question));
    }

    #[test]
    fn tells_questions_from_progress() {
        for question in ["Name:", "[Y,N]?", "Continue? [y/N]", "Overwrite (yes/no)"] {
            assert!(reads_as_question(question), "{question}");
        }
        for progress in ["Working...", "Building [====>  ]", "Copying (3/7)", "45%"] {
            assert!(!reads_as_question(progress), "{progress}");
        }
    }

    #[test]
    fn a_prompt_with_a_command_typed_after_it_is_still_a_prompt() {
        let mut known = None;
        assert!(!is_prompt("Name:", &mut known));
        assert!(is_prompt(">>>", &mut known));
        assert!(is_prompt(">>> print(1)", &mut known));
        assert!(!is_prompt("Name:", &mut known));
        assert!(is_prompt("PS C:\\Apps>", &mut known));
        assert!(!is_prompt(">>> print(1)", &mut known));
    }

    #[test]
    fn a_program_reading_the_console_waits_only_on_an_unfinished_line() {
        let mut decision = Decision::default();
        decision.check(None, LONG, || true);
        assert!(!decision.waiting);
        decision.check(Some("Working...".into()), LONG, || false);
        assert!(!decision.waiting);
        decision.check(Some("Press any key".into()), Duration::ZERO, || true);
        assert!(!decision.waiting, "its output is still coming");
        decision.check(Some("Press any key".into()), LONG, || true);
        assert!(decision.waiting);
    }

    #[test]
    fn typing_an_answer_keeps_it_waiting_until_the_line_ends() {
        let mut decision = Decision::default();
        decision.check(Some("Name:".into()), LONG, || false);
        assert!(decision.waiting);
        decision.check(Some("Name: Fu".into()), Duration::ZERO, || false);
        assert!(decision.waiting);
        decision.check(None, Duration::ZERO, || false);
        assert!(!decision.waiting);
    }

    #[test]
    fn one_missed_read_between_two_keys_changes_nothing() {
        let mut decision = Decision::default();
        decision.check(Some("PS C:\\>".into()), LONG, || true);
        decision.check(Some("PS C:\\> d".into()), Duration::ZERO, || false);
        assert!(decision.waiting);
        decision.check(Some("PS C:\\> di".into()), Duration::ZERO, || true);
        decision.check(Some("PS C:\\> dir".into()), Duration::ZERO, || false);
        assert!(decision.waiting);
        decision.check(Some("PS C:\\> dir".into()), Duration::ZERO, || false);
        assert!(!decision.waiting);
    }
}
