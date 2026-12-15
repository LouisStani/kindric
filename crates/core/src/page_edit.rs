//! A session shows the user a page it wrote, and the user changes it by hand (decisions 820, 821).
//! The `edit_page` tool of kindric's MCP server writes the request and waits; kindric's page opens
//! the HTML file in its own window, where the user selects elements, changes them and comments
//! them, then sends the list of changes the tool gives back. kindric changes no file: the session
//! applies the changes, and shows the page again until the user approves it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::asking::{self, Asked};
use crate::mailbox::data_dir;

/// The folder of the requests, in kindric's data.
pub const FOLDER: &str = "page-edits";

/// `page-edits` in the data directory.
pub fn default_root() -> io::Result<PathBuf> {
    Ok(data_dir()?.join(FOLDER))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub session_id: String,
    pub account: String,
    /// When it was asked, in Unix seconds.
    pub asked_at: i64,
    /// The HTML file, absolute.
    pub path: PathBuf,
    /// What the session says of it, in its words; may be empty.
    pub note: String,
}

impl Asked for Request {
    fn id(&self) -> &str {
        &self.id
    }

    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn asked_at(&self) -> i64 {
        self.asked_at
    }
}

/// What the user decided, written by the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// The changes to make, one line each as the window showed them, and what the user adds.
    Changes { changes: Vec<String>, note: String },
    /// The page is as the user wants it, once these last changes are made.
    Approved { changes: Vec<String>, note: String },
    /// The user closed the window and sent nothing.
    Closed,
}

pub type Waited = asking::Waited<Outcome>;

/// Whether kindric shows the file `name` itself, as a page.
pub fn is_page_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".html") || lower.ends_with(".htm")
}

/// The page at `path`, absolute with its links resolved, or why kindric cannot show it.
pub fn page_at(path: &Path) -> Result<PathBuf, String> {
    if !path.file_name().and_then(|name| name.to_str()).is_some_and(is_page_name) {
        return Err(format!("{}: edit_page shows an .html file. Write the page as one, then call edit_page with its path.", path.display()));
    }
    let real = fs::canonicalize(path).map_err(|error| format!("{}: {error}. Write the page first, then call edit_page with its path.", path.display()))?;
    if !real.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    // A link named .html to something else would be refused by the window, once the user waits.
    if !real.file_name().and_then(|name| name.to_str()).is_some_and(is_page_name) {
        return Err(format!("{} leads to {}, which is not an .html file", path.display(), real.display()));
    }
    Ok(real)
}

/// The pages sessions still wait for at `now`, oldest first.
pub fn live_pending(root: &Path, now: SystemTime) -> Vec<Request> {
    asking::live_pending(root, now)
}

/// The page writes what the user decided of the request `id` of `session`.
pub fn answer(root: &Path, session: &str, id: &str, outcome: &Outcome) -> io::Result<()> {
    asking::answer(root, session, id, outcome)
}

/// Puts `request` before the user and waits for what they decide.
pub fn wait(root: &Path, request: &Request, give_up: Duration, cancelled: &AtomicBool, poll: Duration) -> io::Result<Waited> {
    asking::wait(root, request, give_up, cancelled, poll)
}

/// The changes numbered, then the user's note.
fn listed(changes: &[String], note: &str) -> String {
    let mut text: String = changes.iter().enumerate().map(|(index, change)| format!("\n{}. {change}", index + 1)).collect();
    if !note.trim().is_empty() {
        text.push_str(&format!("\nThe user adds: {}", note.trim()));
    }
    text
}

const HOW: &str = "The selectors are those of the file as you wrote it, and the changes apply in this order.";

/// What the tool tells the session, and whether it is an error; nothing once it was cancelled.
pub fn tool_text(path: &Path, waited: &Waited) -> Option<(String, bool)> {
    let page = path.display();
    Some(match waited {
        Waited::Answered(Outcome::Changes { changes, note }) => (
            format!(
                "The user changed {page} in kindric's window. kindric did not touch the file: make these changes in it, then call edit_page again with the same path. {HOW} \
When a change could be meant for every element of that kind, change what they share (a class, a CSS variable) if it is clear, and say so in the note of edit_page.{}",
                listed(changes, note)
            ),
            false,
        ),
        Waited::Answered(Outcome::Approved { changes, note }) => {
            let last = if changes.is_empty() && note.trim().is_empty() {
                String::new()
            } else {
                format!(" First make these last changes in the file, without showing it again. {HOW}{}\nThen:", listed(changes, note))
            };
            (format!("The user approved {page}.{last} Now bring the page into the project's real code, with the file as the reference, and check the real result against it."), false)
        }
        Waited::Answered(Outcome::Closed) => (format!("The user closed {page} without sending any change. Do not show it again on your own: ask them what they want."), false),
        Waited::GaveUp => (format!("Nobody answered kindric's window about {page} in time: nothing was changed."), true),
        Waited::Cancelled => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-page-edit-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn only_an_html_file_that_exists_is_shown() {
        let root = folder("pages");
        fs::write(root.join("Page.HTML"), "<p>").unwrap();
        fs::write(root.join("notes.txt"), "x").unwrap();
        fs::create_dir(root.join("folder.html")).unwrap();
        assert_eq!(page_at(&root.join("Page.HTML")).unwrap(), fs::canonicalize(root.join("Page.HTML")).unwrap());
        assert!(page_at(&root.join("notes.txt")).unwrap_err().contains("shows an .html file"));
        assert!(page_at(&root.join("missing.html")).unwrap_err().contains("Write the page first"));
        assert!(page_at(&root.join("folder.html")).unwrap_err().contains("is not a file"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("notes.txt"), root.join("link.html")).unwrap();
            assert!(page_at(&root.join("link.html")).unwrap_err().contains("leads to"));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_window_gets_the_request_and_the_tool_the_changes() {
        let root = folder("answer");
        let request = Request { id: "1-2-0".into(), session_id: "aaaaaaaa-1111".into(), account: "louis".into(), asked_at: 1, path: "/p/page.html".into(), note: String::new() };
        asking::ask(&root, &request).unwrap();
        assert_eq!(live_pending(&root, SystemTime::now()), std::slice::from_ref(&request));
        // As the window writes it.
        let sent: Outcome = serde_json::from_str(r##"{"kind":"changes","changes":["#save: removed"],"note":""}"##).unwrap();
        answer(&root, &request.session_id, &request.id, &sent).unwrap();
        let waited = wait(&root, &request, Duration::from_secs(5), &AtomicBool::new(false), Duration::from_millis(10)).unwrap();
        assert_eq!(waited, Waited::Answered(Outcome::Changes { changes: vec!["#save: removed".into()], note: String::new() }));
        assert!(live_pending(&root, SystemTime::now()).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_session_is_told_what_to_do_next() {
        let path = Path::new("/p/page.html");
        let told = |outcome: Outcome| tool_text(path, &Waited::Answered(outcome)).unwrap();
        let changes = vec!["#save: text « Save » → « Keep »".to_string(), "#menu: removed".to_string()];
        let (text, error) = told(Outcome::Changes { changes: changes.clone(), note: " larger titles ".into() });
        assert!(!error);
        assert!(text.contains("call edit_page again with the same path"), "{text}");
        assert!(text.ends_with("\n1. #save: text « Save » → « Keep »\n2. #menu: removed\nThe user adds: larger titles"), "{text}");
        let (text, _) = told(Outcome::Approved { changes: Vec::new(), note: String::new() });
        assert!(text.starts_with("The user approved /p/page.html. Now bring the page into the project's real code"), "{text}");
        let (text, _) = told(Outcome::Approved { changes, note: String::new() });
        assert!(text.contains("First make these last changes") && text.contains("2. #menu: removed\nThen: Now bring"), "{text}");
        assert!(told(Outcome::Closed).0.contains("ask them what they want"));
        assert!(tool_text(path, &Waited::GaveUp).unwrap().1);
        assert_eq!(tool_text(path, &Waited::Cancelled), None);
    }
}
