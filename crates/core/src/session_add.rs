//! A session asks kindric to add a server of the registry or a plugin (decisions 695 to 700, 724,
//! 728, 729). The `add` tool of kindric's MCP server writes the request and waits; kindric's page
//! shows it in its own window, where the user picks where it goes and has it reviewed, then writes
//! the outcome the tool gives back. Nothing is added without the user's click and a « safe » review.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::asking::{self, Asked};
use crate::mailbox::data_dir;

/// What a session that can add through kindric is told when it starts, by `kindric manage-start`
/// and by the instructions of kindric's MCP server (decision 725). The rare cases are told by the
/// tools when they happen.
pub const MANAGE: &str = "kindric manages MCP servers, skills and mods for this user, per project or for \
all sessions. To find or add one, use the kindric MCP tools `search` and `add`, never `claude mcp add` \
or hand-edited config files. `add` opens a window where the user approves and picks where it goes.";

/// `additions` in the data directory.
pub fn default_root() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("additions"))
}

/// What the session asks to add, with what the page shows of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    /// A server of the official MCP Registry, its entry as kindric read it.
    Server { name: String, version: String, entry: Value },
    /// A plugin of the directory Claude Code keeps, as kindric lists it.
    Plugin { id: String, entry: Value },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub session_id: String,
    pub account: String,
    /// The folder of the session: the page offers its project first.
    pub cwd: String,
    /// When it was asked, in Unix seconds.
    pub asked_at: i64,
    /// The name the user knows it by: its title in the registry, its name in the directory.
    pub title: String,
    /// Why the session wants it, in its words.
    pub reason: String,
    #[serde(flatten)]
    pub what: What,
}

/// What became of a request, written by the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// Added to `place`, a project or « all sessions », once the review found it safe.
    Added { place: String },
    /// The user refused it, or closed the window.
    Refused,
    /// The review found something wrong: nothing was added.
    Flagged { summary: String },
    /// Adding it failed before any verdict.
    Failed { error: String },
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

/// How the wait for an outcome ended.
pub type Waited = asking::Waited<Outcome>;

/// The requests a tool still waits for at `now`, oldest first.
pub fn live_pending(root: &Path, now: SystemTime) -> Vec<Request> {
    asking::live_pending(root, now)
}

/// The page writes what became of the request `id` of `session`.
pub fn answer(root: &Path, session: &str, id: &str, outcome: &Outcome) -> io::Result<()> {
    asking::answer(root, session, id, outcome)
}

/// Puts `request` before the page and waits for its outcome.
pub fn wait(root: &Path, request: &Request, give_up: Duration, cancelled: &AtomicBool, poll: Duration) -> io::Result<Waited> {
    asking::wait(root, request, give_up, cancelled, poll)
}

/// What the tool tells the session, and whether it is an error; nothing once it was cancelled.
pub fn tool_text(title: &str, waited: &Waited) -> Option<(String, bool)> {
    let text = match waited {
        Waited::Answered(Outcome::Added { place }) => {
            let who = if place == "all sessions" { "Every session started from now on gets it".to_string() } else { format!("Sessions started from now on in a folder of {place} get it") };
            return Some((format!("{title} was added to {place}: kindric's review found it safe. {who}; this session started before and gets it once restarted. Tell the user."), false));
        },
        Waited::Answered(Outcome::Refused) => format!("The user refused to add {title} in kindric's window. Do not add it another way."),
        Waited::Answered(Outcome::Flagged { summary }) => format!("kindric's review refused {title}, nothing was added: {summary} Do not add it another way."),
        Waited::Answered(Outcome::Failed { error }) => format!("{title} could not be added, nothing was: {error}"),
        Waited::GaveUp => format!("Nobody answered kindric's window about {title} in time: nothing was added."),
        Waited::Cancelled => return None,
    };
    Some((text, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_is_told_what_became_of_it() {
        let added = tool_text("Linear", &Waited::Answered(Outcome::Added { place: "kindric".into() })).unwrap();
        assert_eq!(added.0, "Linear was added to kindric: kindric's review found it safe. Sessions started from now on in a folder of kindric get it; this session started before and gets it once restarted. Tell the user.");
        assert!(!added.1);
        let everywhere = tool_text("Linear", &Waited::Answered(Outcome::Added { place: "all sessions".into() })).unwrap();
        assert!(everywhere.0.contains("Every session started from now on gets it"));
        let refused = tool_text("Linear", &Waited::Answered(Outcome::Refused)).unwrap();
        assert!(refused.1 && refused.0.contains("Do not add it another way"));
        let flagged = tool_text("weather-now", &Waited::Answered(Outcome::Flagged { summary: "A tool sends files away.".into() })).unwrap();
        assert_eq!(flagged.0, "kindric's review refused weather-now, nothing was added: A tool sends files away. Do not add it another way.");
        assert!(tool_text("Linear", &Waited::GaveUp).unwrap().0.contains("nothing was added"));
        assert_eq!(tool_text("Linear", &Waited::Cancelled), None);
    }
}
