use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use kindric_accounts::Paths;
use kindric_accounts::files::create_private_dir;
use serde::{Deserialize, Serialize};

const READ_DIR: &str = "read";
/// Where a message file that cannot be read goes, so that it does not stop the others.
const BROKEN_DIR: &str = "broken";
/// In an inbox: the unread messages the session was already told of (see `notice`).
const NOTIFIED_FILE: &str = "notified";

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub from_session: String,
    pub from_title: String,
    pub from_account: String,
    pub sent_at: u64,
    pub text: String,
    /// The sender asks the session to act now: it wakes a session at rest (see `wake`). A message
    /// written before this field does not.
    #[serde(default)]
    pub wake: bool,
}

pub struct Mailbox {
    root: PathBuf,
}

/// A message as the app shows it: received by a session when `to_session` is that session,
/// sent by it otherwise. `unread` until the receiving session calls `read_messages`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub message: Message,
    pub to_session: String,
    pub unread: bool,
}

/// The message files of `dir`, in name order (the order they were sent); none if `dir` does
/// not exist.
fn message_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.is_file() && is_message_file(&path) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Numbers padded to a fixed width, so that name order is the order of sending: unpadded,
/// the 10th message of a second would sort before the 9th.
fn file_stem(sent_at: u64, process: u32, sequence: u64) -> String {
    format!("{sent_at:020}-{process}-{sequence:020}")
}

/// When the message in `file` was sent, from its name (`file_stem`).
fn sent_at_of(file: &Path) -> Option<u64> {
    file.file_stem()?.to_str()?.split('-').next()?.parse().ok()
}

/// Where kindric keeps its files, next to the kindric-accounts data: `$XDG_DATA_HOME`
/// (else `~/.local/share`) on Unix, the user's AppData on Windows, then `kindric`.
pub fn data_dir() -> io::Result<PathBuf> {
    data_dir_for(&Paths::from_env().map_err(io::Error::other)?)
}

fn data_dir_for(paths: &Paths) -> io::Result<PathBuf> {
    paths.kindric_data_dir().ok_or_else(|| io::Error::other("kindric-accounts data has no parent"))
}

/// `mailbox` in the data directory.
pub fn default_root() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("mailbox"))
}

#[cfg(test)]
fn root_for(paths: &Paths) -> io::Result<PathBuf> {
    Ok(data_dir_for(paths)?.join("mailbox"))
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

/// Session ids become directory names: only those of Claude Code and Codex (UUIDs) and of OpenCode
/// (`ses_…`) are accepted, never a separator or a dot.
pub(crate) fn is_valid_session_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// 700 on Unix; Windows keeps the profile's own access rules.
fn private_dir(path: &Path) -> io::Result<()> {
    create_private_dir(path)
}

fn is_message_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "json")
        && path.file_name().is_some_and(|name| !name.to_string_lossy().starts_with('.'))
}

impl Mailbox {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Creates the root (700) so it can be watched before the first message.
    pub fn create_root(&self) -> io::Result<()> {
        private_dir(&self.root)
    }

    fn inbox(&self, session: &str) -> io::Result<PathBuf> {
        if !is_valid_session_id(session) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("invalid session id: {session:?}")));
        }
        Ok(self.root.join(session))
    }

    /// Writes to a hidden temporary file first, then renames: a reader never sees half a message.
    /// The text reaches the disk before the rename, so that a machine that freezes right after
    /// leaves no empty message behind.
    pub fn send(&self, to_session: &str, message: &Message) -> io::Result<()> {
        let inbox = self.inbox(to_session)?;
        private_dir(&inbox)?;
        let stem = file_stem(message.sent_at, std::process::id(), SEQUENCE.fetch_add(1, Ordering::Relaxed));
        let temporary = inbox.join(format!(".{stem}.tmp"));
        let mut file = fs::File::create(&temporary)?;
        io::Write::write_all(&mut file, &serde_json::to_vec(message).map_err(io::Error::other)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, inbox.join(format!("{stem}.json")))
    }

    fn unread_files(&self, session: &str) -> io::Result<Vec<PathBuf>> {
        message_files(&self.inbox(session)?)
    }

    /// The messages of an inbox, read or not, with the name of their file.
    fn inbox_entries(&self, to_session: &str) -> io::Result<Vec<(String, Entry)>> {
        let inbox = self.inbox(to_session)?;
        let mut found = Vec::new();
        for (dir, unread) in [(inbox.clone(), true), (inbox.join(READ_DIR), false)] {
            for file in message_files(&dir)? {
                // A damaged file must not hide the other messages.
                let Ok(message) = fs::read(&file).map_err(io::Error::other).and_then(|bytes| serde_json::from_slice(&bytes).map_err(io::Error::other)) else {
                    continue;
                };
                let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                found.push((name, Entry { message, to_session: to_session.to_string(), unread }));
            }
        }
        Ok(found)
    }

    /// What `session` received and sent, read or not, oldest first. Nothing is marked read:
    /// the session still gets its messages from `read_messages`.
    pub fn conversation(&self, session: &str) -> io::Result<Vec<Entry>> {
        let mut found = self.inbox_entries(session)?;
        let inboxes = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        for inbox in inboxes {
            let inbox = inbox?;
            let other = inbox.file_name().to_string_lossy().into_owned();
            if other == session || !is_valid_session_id(&other) || !inbox.path().is_dir() {
                continue;
            }
            let sent = self.inbox_entries(&other)?.into_iter().filter(|(_, entry)| entry.message.from_session == session);
            found.extend(sent);
        }
        found.sort_by(|(a_name, a), (b_name, b)| (a.message.sent_at, a_name).cmp(&(b.message.sent_at, b_name)));
        Ok(found.into_iter().map(|(_, entry)| entry).collect())
    }

    pub fn unread_count(&self, session: &str) -> io::Result<usize> {
        Ok(self.unread_files(session)?.len())
    }

    /// The unread messages of `session` sent at `since` (Unix seconds) or later, told by the
    /// names of their files: none is read. A name that gives no time counts, so that nothing
    /// is hidden by mistake.
    pub fn unread_count_since(&self, session: &str, since: u64) -> io::Result<usize> {
        Ok(self.unread_files(session)?.iter().filter(|file| sent_at_of(file).is_none_or(|sent| sent >= since)).count())
    }

    /// What a session is told about its unread messages, once per new message: "2 unread
    /// messages from …". The unread messages already told of are written down in `notified`, so
    /// a hook run after every tool says it once. `None` when there is nothing new.
    pub fn notice(&self, session: &str) -> io::Result<Option<String>> {
        let files = self.unread_files(session)?;
        let names: Vec<String> = files.iter().filter_map(|file| Some(file.file_name()?.to_string_lossy().into_owned())).collect();
        let marker = self.inbox(session)?.join(NOTIFIED_FILE);
        let told = fs::read_to_string(&marker).unwrap_or_default();
        if names.iter().all(|name| told.lines().any(|line| line == name)) {
            return Ok(None);
        }
        let mut senders: Vec<String> = Vec::new();
        for file in &files {
            let Ok(message) = fs::read(file).map_err(io::Error::other).and_then(|bytes| serde_json::from_slice::<Message>(&bytes).map_err(io::Error::other)) else {
                continue;
            };
            let sender = format!("{} ({})", message.from_title, message.from_account);
            if !senders.contains(&sender) {
                senders.push(sender);
            }
        }
        fs::write(&marker, names.join("\n"))?;
        let count = names.len();
        let (plural, them) = if count == 1 { ("", "it") } else { ("s", "them") };
        Ok(Some(format!(
            "{count} unread message{plural} from another Claude session: {}. Call the read_messages tool of the kindric server to read {them}.",
            senders.join(", ")
        )))
    }

    /// The notice of `notice`, only when an unread message not told of yet asks to wake the
    /// session. Messages without `wake` wait for the session's next prompt or tool.
    pub fn wake_notice(&self, session: &str) -> io::Result<Option<String>> {
        let marker = self.inbox(session)?.join(NOTIFIED_FILE);
        let told = fs::read_to_string(&marker).unwrap_or_default();
        let wakes = self.unread_files(session)?.iter().any(|file| {
            let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            !told.lines().any(|line| line == name)
                && fs::read(file).ok().and_then(|bytes| serde_json::from_slice::<Message>(&bytes).ok()).is_some_and(|message| message.wake)
        });
        if wakes { self.notice(session) } else { Ok(None) }
    }

    /// Returns unread messages, oldest first, and moves them to `read/`. A file that cannot be
    /// read (left empty by a machine that froze, say) goes to `broken/` and the others are read.
    pub fn take_unread(&self, session: &str) -> io::Result<Unread> {
        let files = self.unread_files(session)?;
        let mut unread = Unread::default();
        if files.is_empty() {
            return Ok(unread);
        }
        let inbox = self.inbox(session)?;
        let read_dir = inbox.join(READ_DIR);
        private_dir(&read_dir)?;
        for file in files {
            let name = file.file_name().ok_or_else(|| io::Error::other("message file without name"))?.to_owned();
            match fs::read(&file).and_then(|bytes| serde_json::from_slice::<Message>(&bytes).map_err(io::Error::other)) {
                Ok(message) => {
                    fs::rename(&file, read_dir.join(&name))?;
                    unread.messages.push(message);
                },
                Err(_) => {
                    let broken_dir = inbox.join(BROKEN_DIR);
                    private_dir(&broken_dir)?;
                    let kept = broken_dir.join(&name);
                    fs::rename(&file, &kept)?;
                    unread.broken.push(kept);
                },
            }
        }
        Ok(unread)
    }
}

/// What `take_unread` found: the messages, and the files that could not be read, now in `broken/`.
#[derive(Debug, Default)]
pub struct Unread {
    pub messages: Vec<Message>,
    pub broken: Vec<PathBuf>,
}

/// `kindric unread`, the hook kindric-accounts sets on the sessions it starts: reads Claude Code's
/// input and prints the answer. Nothing that goes wrong may disturb the session: it prints nothing.
pub fn run_unread_hook() {
    let mut input = String::new();
    if io::Read::read_to_string(&mut io::stdin(), &mut input).is_err() {
        return;
    }
    let Ok(root) = default_root() else {
        return;
    };
    if let Some(answer) = unread_hook_answer(&Mailbox::new(root), &input) {
        println!("{answer}");
    }
}

/// What `kindric unread` prints for `input`, the JSON Claude Code gives a hook: the notice of
/// new unread messages as context for the session, else nothing. Only for the events it is
/// set on, `UserPromptSubmit` and `PostToolUse`.
pub fn unread_hook_answer(mailbox: &Mailbox, input: &str) -> Option<String> {
    let input: serde_json::Value = serde_json::from_str(input).ok()?;
    let session = input.get("session_id")?.as_str()?;
    let event = input.get("hook_event_name")?.as_str()?;
    if !matches!(event, "UserPromptSubmit" | "PostToolUse") {
        return None;
    }
    let notice = mailbox.notice(session).ok()??;
    Some(serde_json::json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": notice } }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_ids_of_every_agent_and_nothing_that_leaves_the_folder() {
        for id in ["bc20c61e-4ea5-4ed9-bb43-c2cc37a85a2e", "01a20deb-e605-7f33-9975-4cc6f4236732", "ses_df1f965b6ffemaYKD7xpDAGwnn"] {
            assert!(is_valid_session_id(id), "{id}");
        }
        for id in ["", "..", "a/b", "a\\b", "a.b", &"a".repeat(65)] {
            assert!(!is_valid_session_id(id), "{id}");
        }
    }

    #[test]
    fn a_session_is_told_once_of_each_new_message() {
        let mailbox = Mailbox::new(temp_root("notice"));
        assert_eq!(mailbox.notice("bbbb-2222").unwrap(), None, "no inbox yet");
        mailbox.send("bbbb-2222", &message("hello", 100)).unwrap();
        let first = mailbox.notice("bbbb-2222").unwrap().unwrap();
        assert!(first.starts_with("1 unread message from another Claude session: roblox (louis)."), "{first}");
        assert_eq!(mailbox.notice("bbbb-2222").unwrap(), None, "already told");
        mailbox.send("bbbb-2222", &message("again", 101)).unwrap();
        let second = mailbox.notice("bbbb-2222").unwrap().unwrap();
        assert!(second.starts_with("2 unread messages"), "{second}");
        assert!(second.ends_with("to read them."), "{second}");
        mailbox.take_unread("bbbb-2222").unwrap();
        assert_eq!(mailbox.notice("bbbb-2222").unwrap(), None, "all read");
        assert_eq!(mailbox.unread_count("bbbb-2222").unwrap(), 0, "the marker is not a message");
        fs::remove_dir_all(mailbox.root()).unwrap();
    }

    #[test]
    fn only_a_message_that_asks_to_wake_gives_the_wake_notice() {
        let mailbox = Mailbox::new(temp_root("wake-notice"));
        assert_eq!(mailbox.wake_notice("bbbb-2222").unwrap(), None, "no inbox yet");
        mailbox.send("bbbb-2222", &message("for later", 100)).unwrap();
        assert_eq!(mailbox.wake_notice("bbbb-2222").unwrap(), None, "information waits for the next tool");
        mailbox.send("bbbb-2222", &waking("run the tests", 101)).unwrap();
        let notice = mailbox.wake_notice("bbbb-2222").unwrap().unwrap();
        assert!(notice.starts_with("2 unread messages"), "both told at once: {notice}");
        assert_eq!(mailbox.wake_notice("bbbb-2222").unwrap(), None, "told once");
        assert_eq!(mailbox.notice("bbbb-2222").unwrap(), None, "the other hook does not tell it again");
        fs::remove_dir_all(mailbox.root()).unwrap();
    }

    #[test]
    fn a_wake_message_already_told_by_the_other_hook_does_not_wake() {
        let mailbox = Mailbox::new(temp_root("wake-told"));
        mailbox.send("bbbb-2222", &waking("run the tests", 100)).unwrap();
        assert!(mailbox.notice("bbbb-2222").unwrap().is_some(), "told after a tool, while working");
        assert_eq!(mailbox.wake_notice("bbbb-2222").unwrap(), None);
        fs::remove_dir_all(mailbox.root()).unwrap();
    }

    #[test]
    fn a_message_written_before_wake_existed_does_not_wake() {
        let old = r#"{"from_session":"aaaa-1111","from_title":"roblox","from_account":"louis","sent_at":1,"text":"hi"}"#;
        let message: Message = serde_json::from_str(old).unwrap();
        assert!(!message.wake);
    }

    #[test]
    fn the_hook_answers_with_context_for_its_events_only() {
        let mailbox = Mailbox::new(temp_root("hook"));
        mailbox.send("bbbb-2222", &message("hello", 100)).unwrap();
        assert_eq!(unread_hook_answer(&mailbox, r#"{"session_id":"bbbb-2222","hook_event_name":"Stop"}"#), None);
        let answer = unread_hook_answer(&mailbox, r#"{"session_id":"bbbb-2222","hook_event_name":"PostToolUse","tool_name":"Bash"}"#).unwrap();
        let value: serde_json::Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(value["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert!(value["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains("read_messages"));
        assert_eq!(unread_hook_answer(&mailbox, r#"{"session_id":"bbbb-2222","hook_event_name":"UserPromptSubmit"}"#), None, "told once");
        assert_eq!(unread_hook_answer(&mailbox, r#"{"session_id":"../x","hook_event_name":"PostToolUse"}"#), None);
        assert_eq!(unread_hook_answer(&mailbox, "{broken"), None);
        fs::remove_dir_all(mailbox.root()).unwrap();
    }

    #[test]
    fn unread_since_counts_the_messages_sent_from_then_on() {
        let mailbox = Mailbox::new(temp_root("since"));
        mailbox.send("bbbb-2222", &message("old", 100)).unwrap();
        mailbox.send("bbbb-2222", &message("at the limit", 200)).unwrap();
        mailbox.send("bbbb-2222", &message("new", 300)).unwrap();
        assert_eq!(mailbox.unread_count_since("bbbb-2222", 200).unwrap(), 2, "a message sent at the limit counts");
        assert_eq!(mailbox.unread_count_since("bbbb-2222", 301).unwrap(), 0);
        assert_eq!(mailbox.unread_count_since("bbbb-2222", 0).unwrap(), mailbox.unread_count("bbbb-2222").unwrap());
        // A file whose name gives no time is counted rather than hidden.
        fs::write(mailbox.inbox("bbbb-2222").unwrap().join("odd.json"), b"{}").unwrap();
        assert_eq!(mailbox.unread_count_since("bbbb-2222", 301).unwrap(), 1);
        fs::remove_dir_all(mailbox.root()).unwrap();
    }

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-test-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn message(text: &str, sent_at: u64) -> Message {
        Message {
            from_session: "aaaa-1111".into(),
            from_title: "roblox".into(),
            from_account: "louis".into(),
            sent_at,
            text: text.into(),
            wake: false,
        }
    }

    fn waking(text: &str, sent_at: u64) -> Message {
        Message { wake: true, ..message(text, sent_at) }
    }

    #[test]
    fn send_then_take_returns_messages_in_order_once() {
        let root = temp_root("order");
        let mailbox = Mailbox::new(root.clone());
        mailbox.send("bbbb-2222", &message("second", 20)).unwrap();
        mailbox.send("bbbb-2222", &message("first", 10)).unwrap();
        assert_eq!(mailbox.unread_count("bbbb-2222").unwrap(), 2);
        let texts: Vec<_> = mailbox.take_unread("bbbb-2222").unwrap().messages.into_iter().map(|m| m.text).collect();
        assert_eq!(texts, ["first", "second"]);
        assert_eq!(mailbox.unread_count("bbbb-2222").unwrap(), 0);
        assert!(mailbox.take_unread("bbbb-2222").unwrap().messages.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_sort_in_the_order_of_sending_within_a_second() {
        assert!(file_stem(5, 42, 9) < file_stem(5, 42, 10));
        assert!(file_stem(5, 42, 99) < file_stem(5, 42, 100));
        assert!(file_stem(5, 42, u64::MAX) < file_stem(6, 42, 0));
    }

    fn from(session: &str, text: &str, sent_at: u64) -> Message {
        Message { from_session: session.into(), from_title: session.into(), from_account: "louis".into(), sent_at, text: text.into(), wake: false }
    }

    #[test]
    fn a_conversation_holds_what_was_received_and_sent_and_marks_nothing_read() {
        let root = temp_root("conversation");
        let mailbox = Mailbox::new(root.clone());
        mailbox.send("bbbb", &from("aaaa", "a to b", 10)).unwrap();
        mailbox.send("aaaa", &from("cccc", "c to a", 20)).unwrap();
        mailbox.send("aaaa", &from("bbbb", "b to a", 5)).unwrap();
        mailbox.send("cccc", &from("bbbb", "b to c", 7)).unwrap();
        assert_eq!(mailbox.take_unread("aaaa").unwrap().messages.len(), 2);
        mailbox.send("aaaa", &from("bbbb", "b to a again", 30)).unwrap();
        fs::write(root.join("aaaa/00000000000000000040-1-0.json"), b"{broken").unwrap();
        let unread_before = (mailbox.unread_count("aaaa").unwrap(), mailbox.unread_count("bbbb").unwrap());
        let seen: Vec<_> = mailbox
            .conversation("aaaa")
            .unwrap()
            .into_iter()
            .map(|entry| (entry.message.text, entry.to_session, entry.unread))
            .collect();
        assert_eq!(
            seen,
            [
                ("b to a".to_string(), "aaaa".to_string(), false),
                ("a to b".to_string(), "bbbb".to_string(), true),
                ("c to a".to_string(), "aaaa".to_string(), false),
                ("b to a again".to_string(), "aaaa".to_string(), true),
            ]
        );
        assert_eq!((mailbox.unread_count("aaaa").unwrap(), mailbox.unread_count("bbbb").unwrap()), unread_before);
        assert!(mailbox.conversation("never-written").unwrap().is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_message_that_cannot_be_read_is_put_aside_and_the_others_are_read() {
        let root = temp_root("broken");
        let mailbox = Mailbox::new(root.clone());
        fs::create_dir_all(root.join("aaaa")).unwrap();
        fs::write(root.join("aaaa/00000000000000000001-1-00000000000000000000.json"), b"").unwrap();
        mailbox.send("aaaa", &from("bbbb", "after the freeze", 2)).unwrap();
        let unread = mailbox.take_unread("aaaa").unwrap();
        assert_eq!(unread.messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["after the freeze"]);
        let kept = root.join("aaaa").join("broken").join("00000000000000000001-1-00000000000000000000.json");
        assert_eq!(unread.broken, std::slice::from_ref(&kept));
        assert!(kept.is_file(), "kept for the user, not deleted");
        assert_eq!(mailbox.unread_count("aaaa").unwrap(), 0, "nothing left to block the inbox");
        let again = mailbox.take_unread("aaaa").unwrap();
        assert!(again.messages.is_empty() && again.broken.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn no_mailbox_yet_means_no_conversation() {
        assert!(Mailbox::new(temp_root("none")).conversation("aaaa").unwrap().is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn inbox_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root("private");
        let mailbox = Mailbox::new(root.clone());
        mailbox.send("cccc", &message("hi", 1)).unwrap();
        let mode = fs::metadata(root.join("cccc")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn temporary_and_hidden_files_are_ignored() {
        let root = temp_root("ignored");
        let mailbox = Mailbox::new(root.clone());
        mailbox.send("cccc", &message("hi", 1)).unwrap();
        fs::write(root.join("cccc/.half.tmp"), b"{").unwrap();
        fs::write(root.join("cccc/.hidden.json"), b"{").unwrap();
        fs::write(root.join("cccc/stray.txt"), b"{").unwrap();
        assert_eq!(mailbox.unread_count("cccc").unwrap(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unknown_session_has_no_messages_and_bad_ids_are_refused() {
        let mailbox = Mailbox::new(temp_root("ids"));
        assert_eq!(mailbox.unread_count("never-written").unwrap(), 0);
        assert!(mailbox.send("../escape", &message("x", 1)).is_err());
        assert!(mailbox.unread_count("a/b").is_err());
        assert!(mailbox.send("", &message("x", 1)).is_err());
    }

    #[test]
    fn the_mailbox_sits_next_to_the_claude_accounts_data() {
        let home = PathBuf::from("/home/u");
        let paths = Paths::from_roots(home.join(".config"), home.join(".local/share"), home.clone());
        assert_eq!(root_for(&paths).unwrap(), home.join(".local/share").join("kindric").join("mailbox"));
    }

    /// The path of versions up to 0.3.0, so existing messages are still found.
    #[test]
    #[cfg(unix)]
    fn the_unix_path_is_unchanged() {
        let data = match std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
            Some(data) => PathBuf::from(data),
            None => std::env::home_dir().unwrap().join(".local/share"),
        };
        assert_eq!(default_root().unwrap(), data.join("kindric/mailbox"));
    }
}
