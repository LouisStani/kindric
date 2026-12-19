//! The terminals of the sessions: at most one shell per session, which keeps running while the
//! page shows something else and gives back what it printed when it is shown again.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use kindric_core::attach::AttachCommand;
use serde::Serialize;

use crate::layout::SessionKey;
use crate::pane::{self, Pane};

/// What a shell printed beyond this is forgotten, the oldest first.
const KEPT_BYTES: usize = 256 * 1024;

/// What a shell prints: where it goes now, and the last of it for the next time it is shown.
struct Printed {
    /// The number the page gave the terminal that shows it.
    output: u32,
    kept: Vec<u8>,
}

impl Printed {
    fn keep(&mut self, bytes: &[u8]) {
        self.kept.extend_from_slice(bytes);
        // Cut now and then, not at every piece.
        if self.kept.len() > 2 * KEPT_BYTES {
            let cut = self.kept.len() - KEPT_BYTES;
            // From a whole line: a colour or a letter is not cut in two.
            let line = self.kept[cut..].iter().position(|byte| *byte == b'\n').map_or(cut, |end| cut + end + 1);
            self.kept.drain(..line);
        }
    }
}

struct Terminal {
    generation: u64,
    directory: Option<PathBuf>,
    pane: Pane,
    printed: Arc<Mutex<Printed>>,
}

#[derive(Debug, Serialize)]
pub struct Opened {
    /// Told again with the end of the shell: one started since has another.
    pub generation: u64,
    /// What the shell printed before, to write first; empty for a new one.
    pub kept: String,
    /// Where the shell started.
    pub directory: Option<PathBuf>,
}

#[derive(Default)]
pub struct Terminals {
    generation: u64,
    running: HashMap<SessionKey, Terminal>,
}

impl Terminals {
    /// Shows the shell of `session` in the terminal `output` of the page, starting it with
    /// `command` when none runs. `post` gets what it prints, `ended` its generation once it has
    /// gone, on other threads.
    pub fn open(
        &mut self,
        session: SessionKey,
        command: impl FnOnce() -> Result<AttachCommand, String>,
        (columns, rows): (u16, u16),
        output: u32,
        post: impl Fn(u32, &[u8]) + Send + 'static,
        ended: impl FnOnce(u64) + Send + 'static,
    ) -> Result<Opened, String> {
        if let Some(terminal) = self.running.get(&session) {
            let kept = {
                let mut printed = terminal.printed.lock().unwrap_or_else(PoisonError::into_inner);
                printed.output = output;
                String::from_utf8_lossy(&printed.kept).into_owned()
            };
            // One that has just ended says so by itself.
            let _ = terminal.pane.resize(columns, rows);
            return Ok(Opened { generation: terminal.generation, kept, directory: terminal.directory.clone() });
        }
        let command = command()?;
        self.generation += 1;
        let generation = self.generation;
        let printed = Arc::new(Mutex::new(Printed { output, kept: Vec::new() }));
        let printing = Arc::clone(&printed);
        let pane = Pane::open(
            &command,
            columns,
            rows,
            move |bytes| {
                // Held while posting: shown elsewhere meanwhile, a piece goes to one place only.
                let mut printed = printing.lock().unwrap_or_else(PoisonError::into_inner);
                printed.keep(bytes);
                post(printed.output, bytes);
            },
            move || ended(generation),
        )
        .map_err(|error| format!("cannot start {}: {error}", command.program))?;
        let directory = command.directory;
        self.running.insert(session, Terminal { generation, directory: directory.clone(), pane, printed });
        Ok(Opened { generation, kept: String::new(), directory })
    }

    /// Forgets the shell of `session` that ended by itself; false when it was closed or replaced.
    pub fn ended(&mut self, session: &SessionKey, generation: u64) -> bool {
        if self.running.get(session).is_none_or(|terminal| terminal.generation != generation) {
            return false;
        }
        // In the background: its thread is the one calling.
        self.close(session);
        true
    }

    pub fn write(&mut self, session: &SessionKey, data: &str) -> Result<(), String> {
        let terminal = self.running.get_mut(session).ok_or("the terminal has ended: restart it")?;
        terminal.pane.write(data.as_bytes()).map_err(|error| format!("the terminal did not get what was typed: {error}"))
    }

    pub fn resize(&self, session: &SessionKey, columns: u16, rows: u16) -> Result<(), String> {
        let terminal = self.running.get(session).ok_or("the terminal has ended: restart it")?;
        terminal.pane.resize(columns, rows).map_err(|error| format!("cannot resize the terminal: {error}"))
    }

    /// Ends the shell of `session`, if one runs, without waiting for it.
    pub fn close(&mut self, session: &SessionKey) {
        if let Some(terminal) = self.running.remove(session) {
            pane::detach(terminal.pane);
        }
    }

    /// Ends every shell and waits for them: kindric is leaving.
    pub fn close_all(&mut self) {
        self.running.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_lines_printed_are_kept() {
        let mut printed = Printed { output: 1, kept: Vec::new() };
        let line = b"0123456789\n";
        for _ in 0..(2 * KEPT_BYTES / line.len() + 2) {
            printed.keep(line);
        }
        assert!((KEPT_BYTES / 2..KEPT_BYTES + 10 * line.len()).contains(&printed.kept.len()), "{}", printed.kept.len());
        assert!(printed.kept.starts_with(b"0123456789\n"), "starts in the middle of a line");
    }

    #[cfg(unix)]
    mod shells {
        use std::sync::mpsc::{self, Receiver};
        use std::time::{Duration, Instant};

        use super::*;

        const TIMEOUT: Duration = Duration::from_secs(5);

        enum Seen {
            Output(u32, String),
            Ended(u64),
        }

        fn key(short_id: &str) -> SessionKey {
            SessionKey { account: "personal".into(), short_id: short_id.into() }
        }

        fn open(terminals: &mut Terminals, short_id: &str, script: &str, output: u32) -> (Opened, Receiver<Seen>) {
            let (sender, seen) = mpsc::channel();
            let end = sender.clone();
            let command = AttachCommand {
                program: "sh".into(),
                args: vec!["-c".into(), script.into()],
                env: Vec::new(),
                env_remove: Vec::new(),
                directory: Some(std::env::temp_dir()),
            };
            let opened = terminals
                .open(
                    key(short_id),
                    || Ok(command),
                    (80, 24),
                    output,
                    move |output, bytes| {
                        let _ = sender.send(Seen::Output(output, String::from_utf8_lossy(bytes).into_owned()));
                    },
                    move |generation| {
                        let _ = end.send(Seen::Ended(generation));
                    },
                )
                .unwrap();
            (opened, seen)
        }

        /// The terminal that got `wanted`, or None at the timeout.
        fn shown_in(seen: &Receiver<Seen>, wanted: &str) -> Option<u32> {
            let deadline = Instant::now() + TIMEOUT;
            let mut text = String::new();
            while let Ok(event) = seen.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                if let Seen::Output(output, piece) = event {
                    text.push_str(&piece);
                    if text.contains(wanted) {
                        return Some(output);
                    }
                }
            }
            None
        }

        fn end_of(seen: &Receiver<Seen>) -> Option<u64> {
            let deadline = Instant::now() + TIMEOUT;
            while let Ok(event) = seen.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                if let Seen::Ended(generation) = event {
                    return Some(generation);
                }
            }
            None
        }

        #[test]
        fn a_shell_shown_again_keeps_running_and_gives_back_what_it_printed() {
            let mut terminals = Terminals::default();
            let (first, seen) = open(&mut terminals, "a", "printf ready; read line; printf 'got:%s' \"$line\"; sleep 30", 1);
            assert_eq!(first.kept, "");
            assert_eq!(shown_in(&seen, "ready"), Some(1));
            let (again, _) = open(&mut terminals, "a", "exit 1", 2);
            assert_eq!(again.generation, first.generation);
            assert_eq!(again.directory, Some(std::env::temp_dir()));
            assert!(again.kept.contains("ready"), "{:?}", again.kept);
            terminals.write(&key("a"), "hello\r").unwrap();
            assert_eq!(shown_in(&seen, "got:hello"), Some(2));
        }

        #[test]
        fn each_session_has_its_own_shell() {
            let mut terminals = Terminals::default();
            let (one, _) = open(&mut terminals, "a", "sleep 30", 1);
            let (other, _) = open(&mut terminals, "b", "sleep 30", 2);
            assert_ne!(one.generation, other.generation);
            terminals.close(&key("a"));
            assert!(terminals.write(&key("a"), "x").unwrap_err().contains("restart"));
            assert!(terminals.resize(&key("b"), 100, 30).is_ok());
        }

        #[test]
        fn the_end_of_a_shell_since_replaced_is_not_the_end_of_the_new_one() {
            let mut terminals = Terminals::default();
            let (first, seen) = open(&mut terminals, "a", "exit 0", 1);
            assert_eq!(end_of(&seen), Some(first.generation));
            terminals.close(&key("a"));
            let (second, _) = open(&mut terminals, "a", "sleep 30", 1);
            assert!(!terminals.ended(&key("a"), first.generation));
            assert!(terminals.resize(&key("a"), 90, 20).is_ok());
            assert!(terminals.ended(&key("a"), second.generation));
            assert!(terminals.resize(&key("a"), 90, 20).is_err());
        }

        #[test]
        fn a_shell_that_cannot_start_says_which() {
            let mut terminals = Terminals::default();
            let command = || {
                Ok(AttachCommand { program: "/no/such/shell".into(), args: Vec::new(), env: Vec::new(), env_remove: Vec::new(), directory: None })
            };
            let error = terminals.open(key("a"), command, (80, 24), 1, |_, _| {}, |_| {}).unwrap_err();
            assert!(error.contains("/no/such/shell"), "{error}");
            assert!(terminals.running.is_empty());
        }
    }
}
