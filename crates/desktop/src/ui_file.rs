//! The user's own arrangement of the page, in `ui.json` next to `theme.json`: which pieces of
//! the bar show and in what order. The user, or an agent for them, writes it; kindric only reads
//! it, at start and each time it changes (decisions 520-526). docs/desktop.md lists what it takes.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use serde_json::{Map, Value};

pub const FILE: &str = "ui.json";

/// The zones of the page `ui.json` may change.
const ZONES: [&str; 1] = ["bar"];

/// The pieces of the bar, in the order they show without `ui.json`.
pub const BAR: [&str; 4] = ["overview", "tabs", "chips", "brand"];

/// What a piece takes.
const OPTIONS: [&str; 2] = ["shown", "order"];

/// `order` goes from -ORDER_LIMIT to ORDER_LIMIT: a piece without one keeps its place in `BAR`,
/// counted from 1.
const ORDER_LIMIT: i64 = 99;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Piece {
    pub shown: bool,
    pub order: i64,
}

/// Every piece with what applies to it: the page sets them all, so a line removed from the file
/// gives the piece its default back.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Ui {
    pub bar: BTreeMap<String, Piece>,
}

impl Default for Ui {
    fn default() -> Self {
        let bar = (1..).zip(BAR).map(|(order, name)| (name.to_string(), Piece { shown: true, order })).collect();
        Self { bar }
    }
}

fn unknown(what: &str, name: &str, known: &[&str]) -> String {
    format!("{FILE}: unknown {what} {name:?} (known: {})", known.join(", "))
}

fn object<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>, String> {
    value.as_object().ok_or_else(|| format!("{FILE}: {what} must be an object {{ … }}, not {value}"))
}

/// `ui.json` checked: a name kindric does not know, or a value of the wrong kind, refuses the
/// whole file and says what is known, so that whoever wrote it can fix it alone.
pub fn parse(json: &str) -> Result<Ui, String> {
    let root: Value = serde_json::from_str(json).map_err(|error| format!("{FILE}: {error}"))?;
    let mut ui = Ui::default();
    for (zone, pieces) in object(&root, "the file")? {
        if !ZONES.contains(&zone.as_str()) {
            return Err(unknown("zone", zone, &ZONES));
        }
        for (name, options) in object(pieces, zone)? {
            let piece = ui.bar.get_mut(name).ok_or_else(|| unknown(&format!("piece of {zone}"), name, &BAR))?;
            for (option, value) in object(options, &format!("{zone}.{name}"))? {
                match option.as_str() {
                    "shown" => piece.shown = value.as_bool().ok_or_else(|| format!("{FILE}: {zone}.{name}.shown must be true or false, not {value}"))?,
                    "order" => {
                        piece.order = value.as_i64().filter(|order| order.abs() <= ORDER_LIMIT).ok_or_else(|| {
                            format!("{FILE}: {zone}.{name}.order must be a whole number from -{ORDER_LIMIT} to {ORDER_LIMIT}, not {value}")
                        })?
                    },
                    _ => return Err(unknown(&format!("option of {zone}.{name}"), option, &OPTIONS)),
                }
            }
        }
    }
    Ok(ui)
}

/// `ui.json` in `dir`, checked; the defaults without the file.
pub fn read(dir: &Path) -> Result<Ui, String> {
    let path = dir.join(FILE);
    match std::fs::read_to_string(&path) {
        Ok(json) => parse(&json),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Ui::default()),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

/// The files whose changes the page follows: `ui.json`, and `ui.js` for its additions (`ui_code`).
const FOLLOWED: [&str; 2] = [FILE, crate::ui_code::FILE];

/// Whether `event` writes, replaces or removes a file of `FOLLOWED`. Reads are left out: notify reports them
/// too on Linux, and the page reading the file after each change would wake itself up forever.
fn touches_the_file(event: &Event) -> bool {
    let kind = event.kind;
    (kind.is_create() || kind.is_modify() || kind.is_remove()) && event.paths.iter().any(|path| path.file_name().is_some_and(|name| FOLLOWED.iter().any(|followed| name == *followed)))
}

/// The data directory watched for `ui.json`; `changes` gets one message per write.
pub struct Watch {
    _watcher: RecommendedWatcher,
    pub changes: Receiver<()>,
}

/// Watches `dir` alone, not what is under it: an editor that writes a copy then renames it over
/// `ui.json` is seen too. `dir` is created when kindric runs for the first time.
pub fn watch(dir: &Path) -> Result<Watch, String> {
    let failed = |error: &dyn std::fmt::Display| format!("{FILE} is read at start only, its changes are not seen: {error}");
    std::fs::create_dir_all(dir).map_err(|error| failed(&error))?;
    let (sender, changes) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if event.is_ok_and(|event| touches_the_file(&event)) {
            let _ = sender.send(());
        }
    })
    .map_err(|error| failed(&error))?;
    watcher.watch(dir, RecursiveMode::NonRecursive).map_err(|error| failed(&error))?;
    Ok(Watch { _watcher: watcher, changes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::EventKind;
    use notify::event::{AccessKind, CreateKind, ModifyKind, RemoveKind, RenameMode};
    use std::path::PathBuf;
    use std::time::Duration;

    fn piece(ui: &Ui, name: &str) -> (bool, i64) {
        let piece = &ui.bar[name];
        (piece.shown, piece.order)
    }

    #[test]
    fn without_the_file_the_bar_is_as_it_was() {
        let ui = Ui::default();
        assert_eq!(ui.bar.len(), BAR.len());
        assert_eq!(piece(&ui, "overview"), (true, 1));
        assert_eq!(piece(&ui, "brand"), (true, 4));
        assert_eq!(parse("{}").unwrap(), ui);
    }

    #[test]
    fn a_piece_is_hidden_or_moved_and_the_others_keep_their_place() {
        let ui = parse(r#"{"bar": {"overview": {"shown": false}, "brand": {"order": -1}}}"#).unwrap();
        assert_eq!(piece(&ui, "overview"), (false, 1));
        assert_eq!(piece(&ui, "brand"), (true, -1));
        assert_eq!(piece(&ui, "tabs"), (true, 2));
    }

    #[test]
    fn an_unknown_name_is_refused_with_the_known_ones() {
        let zone = parse(r#"{"top": {}}"#).unwrap_err();
        assert!(zone.contains("\"top\"") && zone.contains("known: bar"), "{zone}");
        let name = parse(r#"{"bar": {"overveiw": {"shown": false}}}"#).unwrap_err();
        assert!(name.contains("\"overveiw\"") && name.contains("overview, tabs, chips, brand"), "{name}");
        let option = parse(r#"{"bar": {"tabs": {"hidden": true}}}"#).unwrap_err();
        assert!(option.contains("\"hidden\"") && option.contains("shown, order"), "{option}");
    }

    #[test]
    fn a_value_of_the_wrong_kind_is_refused() {
        for json in [
            r#"{"bar": {"tabs": {"shown": "no"}}}"#,
            r#"{"bar": {"tabs": {"order": 1.5}}}"#,
            r#"{"bar": {"tabs": {"order": 100}}}"#,
            r#"{"bar": {"tabs": {"order": "1; display: none"}}}"#,
            r#"{"bar": ["tabs"]}"#,
            r#"{"bar": {"tabs": false}}"#,
            r#"["bar"]"#,
            "{broken",
        ] {
            assert!(parse(json).is_err(), "{json} was taken");
        }
        assert!(parse(r#"{"bar": {"tabs": {"order": -99}}}"#).is_ok());
    }

    #[test]
    fn the_pieces_are_those_of_the_page() {
        let page = include_str!("../ui/ui-file.js");
        for name in BAR {
            assert!(page.contains(&format!("{name}: \"#")), "ui-file.js does not place {name}");
        }
    }

    fn event(kind: EventKind, name: &str) -> Event {
        Event::new(kind).add_path(PathBuf::from("/data").join(name))
    }

    #[test]
    fn a_write_of_the_file_counts_and_a_read_or_another_file_does_not() {
        assert!(touches_the_file(&event(EventKind::Modify(ModifyKind::Any), FILE)));
        assert!(touches_the_file(&event(EventKind::Create(CreateKind::File), FILE)));
        assert!(touches_the_file(&event(EventKind::Remove(RemoveKind::File), FILE)));
        assert!(touches_the_file(&event(EventKind::Modify(ModifyKind::Name(RenameMode::To)), FILE)));
        assert!(touches_the_file(&event(EventKind::Modify(ModifyKind::Any), crate::ui_code::FILE)));
        assert!(!touches_the_file(&event(EventKind::Modify(ModifyKind::Any), "ui-approved.js")));
        assert!(!touches_the_file(&event(EventKind::Access(AccessKind::Read), FILE)));
        assert!(!touches_the_file(&event(EventKind::Modify(ModifyKind::Any), "settings.json")));
    }

    #[test]
    fn a_change_of_the_file_is_seen() {
        let dir = std::env::temp_dir().join(format!("kindric-ui-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let watch = watch(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        std::fs::write(dir.join(FILE), r#"{"bar": {"brand": {"shown": false}}}"#).unwrap();
        let seen = watch.changes.recv_timeout(Duration::from_secs(5));
        assert!(seen.is_ok(), "no change seen");
        assert!(!read(&dir).unwrap().bar["brand"].shown);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
