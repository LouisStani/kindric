//! The user's own additions to the page, in `ui.js` next to `ui.json`: a module that runs in the
//! main window with all of kindric (decisions 523-525). The user, or an agent for them, writes it.
//! kindric runs only the version the user approved in kindric, kept in `ui-approved.js`, a copy
//! kindric alone writes (decision 638): an agent's change shows first, it does not run by surprise.

use std::path::Path;

use serde::Serialize;
use tauri::http::{Response, StatusCode, header};

pub const FILE: &str = "ui.js";

/// The copy of `ui.js` the user approved: what the page runs.
const APPROVED: &str = "ui-approved.js";

/// The protocol the page loads the approved copy from, at `/ui.js`.
pub const SCHEME: &str = "kdui";

/// Larger files are refused: an addition to the page, not a program.
const LARGEST: usize = 1024 * 1024;

/// What the page knows of `ui.js`.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Code {
    /// `ui.js` exists.
    pub written: bool,
    /// An approved copy runs: `ui.js` exists and some version of it was approved.
    pub runs: bool,
    /// `ui.js` differs from what was approved, or nothing was: the user is asked.
    pub waiting: bool,
    /// The text of `ui.js`, shown to the user when `waiting`.
    pub text: String,
    pub path: String,
}

fn read_text(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read(path) {
        Ok(bytes) if bytes.len() > LARGEST => Err(format!("{}: over {} KiB, not read", path.display(), LARGEST / 1024)),
        Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| format!("{}: not UTF-8 text", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

/// `ui.js` in `dir` and whether it waits for the user. A `ui.js` removed also takes its approval
/// away: written again later, even the same, it is shown before it runs.
pub fn read(dir: &Path) -> Result<Code, String> {
    let path = dir.join(FILE);
    let written = read_text(&path)?;
    if written.is_none() {
        forget(dir)?;
    }
    let approved = read_text(&dir.join(APPROVED))?;
    let waiting = written.as_ref().is_some_and(|text| approved.as_ref() != Some(text));
    Ok(Code {
        written: written.is_some(),
        runs: written.is_some() && approved.is_some(),
        waiting,
        text: if waiting { written.unwrap_or_default() } else { String::new() },
        path: path.display().to_string(),
    })
}

/// Approves `shown`, the text the user saw: refused when `ui.js` has changed since, so that what
/// runs is always what was shown.
pub fn approve(dir: &Path, shown: &str) -> Result<(), String> {
    let path = dir.join(FILE);
    match read_text(&path)? {
        Some(text) if text == shown => keep(dir, &text),
        Some(_) => Err(format!("{FILE} changed since it was shown: look at it again")),
        None => Err(format!("{FILE} is gone: nothing to approve")),
    }
}

/// Writes the approved copy whole or not at all: a copy cut short by a crash would run unseen.
fn keep(dir: &Path, text: &str) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("cannot keep the approved {FILE}: {error}");
    let draft = dir.join(format!("{APPROVED}.new"));
    std::fs::write(&draft, text).map_err(failed)?;
    std::fs::rename(&draft, dir.join(APPROVED)).map_err(failed)
}

fn forget(dir: &Path) -> Result<(), String> {
    match std::fs::remove_file(dir.join(APPROVED)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{FILE} was removed but its approval stays: {error}")),
    }
}

/// The answer to a request for `uri_path`: the approved copy at `/ui.js`, while `ui.js` exists.
/// Removing `ui.js` turns the additions off.
pub fn respond(dir: &Path, uri_path: &str) -> Response<Vec<u8>> {
    if uri_path.trim_start_matches('/') != FILE {
        return answer(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", format!("{uri_path}: only /{FILE} is served").into_bytes());
    }
    let text = read_text(&dir.join(FILE)).and_then(|written| match written {
        Some(_) => read_text(&dir.join(APPROVED)),
        None => Ok(None),
    });
    match text {
        Ok(Some(text)) => answer(StatusCode::OK, "text/javascript; charset=utf-8", text.into_bytes()),
        Ok(None) => answer(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", format!("no approved {FILE}").into_bytes()),
        Err(error) => answer(StatusCode::INTERNAL_SERVER_ERROR, "text/plain; charset=utf-8", error.into_bytes()),
    }
}

/// The answer when the data directory is not known.
pub fn failure(message: String) -> Response<Vec<u8>> {
    answer(StatusCode::INTERNAL_SERVER_ERROR, "text/plain; charset=utf-8", message.into_bytes())
}

fn answer(status: StatusCode, kind: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    let built = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, kind)
        .header(header::CACHE_CONTROL, "no-store")
        // A module is fetched with CORS, and the page's origin is not this protocol's.
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(body);
    built.unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kindric-ui-code-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn served(dir: &Path) -> (StatusCode, String) {
        let response = respond(dir, "/ui.js");
        (response.status(), String::from_utf8_lossy(response.body()).into_owned())
    }

    #[test]
    fn without_the_file_nothing_waits_or_runs() {
        let dir = folder("none");
        let code = read(&dir).unwrap();
        assert!(!code.written && !code.runs && !code.waiting);
        assert_eq!(served(&dir).0, StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_file_waits_and_runs_only_once_approved() {
        let dir = folder("new");
        std::fs::write(dir.join(FILE), "console.log(1)").unwrap();
        let code = read(&dir).unwrap();
        assert!(code.written && code.waiting && !code.runs);
        assert_eq!(code.text, "console.log(1)");
        assert_eq!(served(&dir).0, StatusCode::NOT_FOUND);
        approve(&dir, "console.log(1)").unwrap();
        assert!(!dir.join(format!("{APPROVED}.new")).exists(), "no draft left");
        let code = read(&dir).unwrap();
        assert!(code.runs && !code.waiting && code.text.is_empty());
        assert_eq!(served(&dir), (StatusCode::OK, "console.log(1)".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_change_waits_while_the_approved_version_still_runs() {
        let dir = folder("change");
        std::fs::write(dir.join(FILE), "one").unwrap();
        approve(&dir, "one").unwrap();
        std::fs::write(dir.join(FILE), "two").unwrap();
        let code = read(&dir).unwrap();
        assert!(code.waiting && code.runs);
        assert_eq!(code.text, "two");
        assert_eq!(served(&dir), (StatusCode::OK, "one".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_text_shown_is_approved() {
        let dir = folder("shown");
        std::fs::write(dir.join(FILE), "changed after").unwrap();
        assert!(approve(&dir, "shown").unwrap_err().contains("changed since"));
        assert_eq!(served(&dir).0, StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(approve(&dir, "shown").is_err());
    }

    #[test]
    fn removing_the_file_turns_the_additions_off() {
        let dir = folder("removed");
        std::fs::write(dir.join(FILE), "one").unwrap();
        approve(&dir, "one").unwrap();
        std::fs::remove_file(dir.join(FILE)).unwrap();
        assert!(!read(&dir).unwrap().runs);
        assert_eq!(served(&dir).0, StatusCode::NOT_FOUND);
        std::fs::write(dir.join(FILE), "one").unwrap();
        let code = read(&dir).unwrap();
        assert!(code.waiting && !code.runs, "written again, the same text is shown first");
        assert_eq!(served(&dir).0, StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_module_is_served() {
        let dir = folder("only");
        std::fs::write(dir.join(FILE), "one").unwrap();
        approve(&dir, "one").unwrap();
        for path in ["/ui-approved.js", "/ui.json", "/../ui.js", "/settings.json"] {
            assert_eq!(respond(&dir, path).status(), StatusCode::NOT_FOUND, "{path}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_large_file_is_refused() {
        let dir = folder("large");
        std::fs::write(dir.join(FILE), "x".repeat(LARGEST + 1)).unwrap();
        assert!(read(&dir).unwrap_err().contains("KiB"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
