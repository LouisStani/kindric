//! The user's own arrangement of the page, in `ui.json` next to `theme.json`: which pieces of
//! the page show, in what order. The user, or an agent for them, writes it; kindric only reads
//! it, at start and each time it changes (decisions 520-526). The pieces it may name are those of
//! `ui/pieces.json`, the one list the page and the skill also use (decisions 644-646).
//! docs/desktop.md lists what it takes.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const FILE: &str = "ui.json";

/// The pieces of the page, by zone: where each one is, what it is, its place without `ui.json`.
const PIECES: &str = include_str!("../ui/pieces.json");

/// What a piece may take.
const OPTIONS: [&str; 3] = ["shown", "order", "width"];

/// `order` goes from -ORDER_LIMIT to ORDER_LIMIT.
const ORDER_LIMIT: i64 = 99;

/// A piece of the page, as `ui/pieces.json` gives it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    /// The CSS selector of its elements.
    pub selector: String,
    /// Its place among the pieces of its zone without `ui.json`; none for a piece that sits in a
    /// fixed place (a column of a row), which can only hide.
    #[serde(default)]
    pub order: Option<i64>,
    /// The smallest and largest width it may take, in pixels; none for a piece of its own size.
    #[serde(default)]
    pub width: Option<[i64; 2]>,
    /// What it is, for the skill.
    pub what: String,
    /// It tells the user that something waits or went wrong: it moves, it never hides (645).
    #[serde(default)]
    pub protected: bool,
}

/// Zone, then piece, then what it is.
pub type Zones = BTreeMap<String, BTreeMap<String, Spec>>;

/// The pieces of `ui/pieces.json`. The file is part of kindric: a test reads it, so an error here
/// is a mistake in kindric itself.
pub fn zones() -> Result<Zones, String> {
    serde_json::from_str(PIECES).map_err(|error| format!("kindric's own list of the page's pieces is broken: {error}"))
}

/// The pieces of `zone` in their default order, those without one last, as `pieces.json` names
/// them.
pub fn in_order(pieces: &BTreeMap<String, Spec>) -> Vec<(&String, &Spec)> {
    let mut sorted: Vec<_> = pieces.iter().collect();
    sorted.sort_by_key(|(_, spec)| (spec.order.is_none(), spec.order));
    sorted
}

/// What applies to one piece.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Piece {
    pub selector: String,
    pub shown: bool,
    pub order: Option<i64>,
    /// Pixels; none keeps the page's own width.
    pub width: Option<i64>,
}

/// Every piece with what applies to it: the page sets them all, so a line removed from the file
/// gives the piece its default back.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Ui {
    pub zones: BTreeMap<String, BTreeMap<String, Piece>>,
}

impl Ui {
    fn defaults(zones: &Zones) -> Self {
        let zones = zones
            .iter()
            .map(|(zone, pieces)| {
                let pieces = pieces.iter().map(|(name, spec)| (name.clone(), Piece { selector: spec.selector.clone(), shown: true, order: spec.order, width: None })).collect();
                (zone.clone(), pieces)
            })
            .collect();
        Self { zones }
    }

    /// What applies to the piece `name` of `zone`, if kindric has it.
    #[cfg(test)]
    pub fn piece(&self, zone: &str, name: &str) -> Option<&Piece> {
        self.zones.get(zone)?.get(name)
    }
}

fn names<V>(map: &BTreeMap<String, V>) -> Vec<&str> {
    map.keys().map(String::as_str).collect()
}

fn unknown(what: &str, name: &str, known: &[&str]) -> String {
    format!("{FILE}: unknown {what} {name:?} (known: {})", known.join(", "))
}

fn object<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>, String> {
    value.as_object().ok_or_else(|| format!("{FILE}: {what} must be an object {{ … }}, not {value}"))
}

/// `ui.json` checked: a name kindric does not know, a value of the wrong kind, or a piece that
/// tells the user something set to hide, refuses the whole file and says why, so that whoever
/// wrote it can fix it alone.
pub fn parse(json: &str) -> Result<Ui, String> {
    let zones = zones()?;
    let root: Value = serde_json::from_str(json).map_err(|error| format!("{FILE}: {error}"))?;
    let mut ui = Ui::defaults(&zones);
    for (zone, pieces) in object(&root, "the file")? {
        let specs = zones.get(zone).ok_or_else(|| unknown("zone", zone, &names(&zones)))?;
        for (name, options) in object(pieces, zone)? {
            let not_known = || unknown(&format!("piece of {zone}"), name, &in_order(specs).iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>());
            let spec = specs.get(name).ok_or_else(not_known)?;
            let piece = ui.zones.get_mut(zone).and_then(|pieces| pieces.get_mut(name)).ok_or_else(not_known)?;
            for (option, value) in object(options, &format!("{zone}.{name}"))? {
                match option.as_str() {
                    "shown" => {
                        piece.shown = value.as_bool().ok_or_else(|| format!("{FILE}: {zone}.{name}.shown must be true or false, not {value}"))?;
                        if spec.protected && !piece.shown {
                            return Err(format!("{FILE}: {zone}.{name} tells you that something waits for you or went wrong: it can move (\"order\") but not hide"));
                        }
                    },
                    "order" => {
                        if spec.order.is_none() {
                            return Err(format!("{FILE}: {zone}.{name} keeps its place (it can only hide): remove its \"order\""));
                        }
                        let order = value.as_i64().filter(|order| order.abs() <= ORDER_LIMIT).ok_or_else(|| {
                            format!("{FILE}: {zone}.{name}.order must be a whole number from -{ORDER_LIMIT} to {ORDER_LIMIT}, not {value}")
                        })?;
                        piece.order = Some(order);
                    },
                    "width" => {
                        let [least, most] = spec.width.ok_or_else(|| format!("{FILE}: {zone}.{name} has no width to set: remove its \"width\""))?;
                        let width = value
                            .as_i64()
                            .filter(|width| (least..=most).contains(width))
                            .ok_or_else(|| format!("{FILE}: {zone}.{name}.width must be a whole number of pixels from {least} to {most}, not {value}"))?;
                        piece.width = Some(width);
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
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Ui::defaults(&zones()?)),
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
        let piece = ui.piece("bar", name).unwrap();
        (piece.shown, piece.order.unwrap())
    }

    #[test]
    fn without_the_file_the_bar_is_as_it_was() {
        let ui = parse("{}").unwrap();
        assert_eq!(ui.zones["bar"].len(), 6);
        assert_eq!(piece(&ui, "overview"), (true, 1));
        assert_eq!(piece(&ui, "brand"), (true, 4));
        assert_eq!(piece(&ui, "update"), (true, 5));
        assert_eq!(piece(&ui, "status"), (true, 100));
        assert_eq!(ui.piece("bar", "tabs").unwrap().selector, "#tabs");
    }

    #[test]
    fn a_piece_is_hidden_or_moved_and_the_others_keep_their_place() {
        let ui = parse(r#"{"bar": {"overview": {"shown": false}, "brand": {"order": -1}}}"#).unwrap();
        assert_eq!(piece(&ui, "overview"), (false, 1));
        assert_eq!(piece(&ui, "brand"), (true, -1));
        assert_eq!(piece(&ui, "tabs"), (true, 2));
    }

    #[test]
    fn a_piece_that_tells_the_user_something_moves_but_never_hides() {
        let ui = parse(r#"{"bar": {"status": {"order": 0}}}"#).unwrap();
        assert_eq!(piece(&ui, "status"), (true, 0));
        assert!(parse(r#"{"bar": {"status": {"shown": true}}}"#).is_ok());
        let hidden = parse(r#"{"bar": {"status": {"shown": false}}}"#).unwrap_err();
        assert!(hidden.contains("bar.status") && hidden.contains("not hide"), "{hidden}");
    }

    #[test]
    fn a_piece_of_a_row_hides_but_keeps_its_place() {
        let ui = parse(r#"{"overview-row": {"account": {"shown": false}}}"#).unwrap();
        let account = ui.piece("overview-row", "account").unwrap();
        assert_eq!((account.shown, account.order), (false, None));
        let moved = parse(r#"{"overview-row": {"account": {"order": 1}}}"#).unwrap_err();
        assert!(moved.contains("overview-row.account keeps its place"), "{moved}");
    }

    #[test]
    fn a_width_only_for_a_piece_that_takes_one_and_within_its_limits() {
        let ui = parse(r#"{"overview": {"side": {"width": 200}}}"#).unwrap();
        assert_eq!(ui.piece("overview", "side").unwrap().width, Some(200));
        assert_eq!(parse("{}").unwrap().piece("overview", "side").unwrap().width, None);
        for json in [r#"{"overview": {"side": {"width": 159}}}"#, r#"{"overview": {"side": {"width": 601}}}"#, r#"{"overview": {"side": {"width": "200px"}}}"#] {
            let refused = parse(json).unwrap_err();
            assert!(refused.contains("from 160 to 600"), "{refused}");
        }
        let none = parse(r#"{"overview": {"hint": {"width": 300}}}"#).unwrap_err();
        assert!(none.contains("overview.hint has no width"), "{none}");
    }

    #[test]
    fn the_sessions_and_their_questions_never_hide() {
        let refused = parse(r#"{"overview": {"sessions": {"shown": false}}}"#).unwrap_err();
        assert!(refused.contains("not hide"), "{refused}");
        assert!(parse(r#"{"overview": {"sessions": {"order": -1}}}"#).is_ok());
    }

    #[test]
    fn an_unknown_name_is_refused_with_the_known_ones() {
        let zone = parse(r#"{"top": {}}"#).unwrap_err();
        assert!(zone.contains("\"top\"") && zone.contains("known: ") && zone.contains(" bar,"), "{zone}");
        let name = parse(r#"{"bar": {"overveiw": {"shown": false}}}"#).unwrap_err();
        assert!(name.contains("\"overveiw\"") && name.contains("overview, tabs, chips, brand, update, status"), "{name}");
        let option = parse(r#"{"bar": {"tabs": {"hidden": true}}}"#).unwrap_err();
        assert!(option.contains("\"hidden\"") && option.contains("shown, order, width"), "{option}");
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

    /// The page's files, where every selector of the list must be found.
    fn page_text() -> String {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut text = String::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if (name.ends_with(".js") && !name.ends_with(".test.js")) || name.ends_with(".html") {
                text.push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
        text
    }

    /// The `#id` and `.class` of a selector such as `.row-line > .dot, #tabs`.
    fn selector_tokens(selector: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        let mut current = String::new();
        for character in selector.chars() {
            if character == '#' || character == '.' {
                if current.len() > 1 {
                    tokens.push(std::mem::take(&mut current));
                }
                current = character.to_string();
            } else if !current.is_empty() && (character.is_ascii_alphanumeric() || character == '-' || character == '_') {
                current.push(character);
            } else if !current.is_empty() {
                if current.len() > 1 {
                    tokens.push(std::mem::take(&mut current));
                }
                current.clear();
            }
        }
        if current.len() > 1 {
            tokens.push(current);
        }
        tokens
    }

    #[test]
    fn every_piece_of_the_list_is_on_the_page() {
        let page = page_text();
        for (zone, pieces) in zones().unwrap() {
            assert!(!pieces.is_empty(), "{zone} has no piece");
            for (name, spec) in pieces {
                let selector = spec.selector.as_str();
                let tokens = selector_tokens(selector);
                if tokens.is_empty() {
                    // Elements only, such as `dialog h1`: each one must be in the page's HTML.
                    for tag in selector.split(|character: char| !character.is_ascii_alphanumeric()).filter(|tag| !tag.is_empty()) {
                        assert!(page.contains(&format!("<{tag}")), "{zone}.{name}: no <{tag}> on the page");
                    }
                }
                for token in tokens {
                    let found = match (token.strip_prefix('#'), token.strip_prefix('.')) {
                        (Some(id), _) => page.contains(&format!("id=\"{id}\"")),
                        (_, Some(class)) => page.contains(&format!("\"{class}")) || page.contains(&format!(" {class}\"")) || page.contains(&format!(" {class} ")) || page.contains(&format!(" {class}`")),
                        _ => false,
                    };
                    assert!(found, "{zone}.{name}: {token} of {selector} is not on the page");
                }
                assert!(!spec.what.is_empty() && spec.order.is_none_or(|order| order.abs() <= 100), "{zone}.{name}");
                if let Some([least, most]) = spec.width {
                    assert!(0 < least && least < most, "{zone}.{name}");
                }
            }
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
        assert!(!read(&dir).unwrap().piece("bar", "brand").unwrap().shown);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
