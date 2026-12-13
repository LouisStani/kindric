//! Blueprints on disk: one JSON file each in `<root>/blueprints`, shared by every project.
//! Writes go to a temporary file first, so a crash never leaves half a blueprint.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::blueprint::{Blueprint, is_valid_id};

/// `<data dir>/flows`: kindric's folder for workflows.
pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("flows")
}

fn blueprints_dir(root: &Path) -> PathBuf {
    root.join("blueprints")
}

fn blueprint_file(root: &Path, id: &str) -> io::Result<PathBuf> {
    if !is_valid_id(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("« {id} » is not a blueprint id: lowercase letters, digits, - and _ only"),
        ));
    }
    Ok(blueprints_dir(root).join(format!("{id}.json")))
}

/// A blueprint file that could not be read, kept apart so that one bad file hides no other.
#[derive(Debug)]
pub struct Unreadable {
    pub file: PathBuf,
    pub error: String,
}

/// Every blueprint, sorted by name, and the files that could not be read.
pub fn list(root: &Path) -> io::Result<(Vec<Blueprint>, Vec<Unreadable>)> {
    let dir = blueprints_dir(root);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((Vec::new(), Vec::new()));
        }
        Err(error) => {
            return Err(io::Error::new(
                error.kind(),
                format!("cannot read {}: {error}", dir.display()),
            ));
        }
    };
    let mut blueprints = Vec::new();
    let mut unreadable = Vec::new();
    for entry in entries {
        let file = entry?.path();
        if file.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        match read(&file) {
            Ok(blueprint) => blueprints.push(blueprint),
            Err(error) => unreadable.push(Unreadable {
                file,
                error: error.to_string(),
            }),
        }
    }
    blueprints.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok((blueprints, unreadable))
}

pub fn load(root: &Path, id: &str) -> io::Result<Blueprint> {
    read(&blueprint_file(root, id)?)
}

fn read(file: &Path) -> io::Result<Blueprint> {
    let text = fs::read_to_string(file).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot read {}: {error}", file.display()),
        )
    })?;
    let blueprint: Blueprint = serde_json::from_str(&text).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a blueprint: {error}", file.display()),
        )
    })?;
    let expected = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    if blueprint.id != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{} holds the blueprint « {} »: rename the file {}.json",
                file.display(),
                blueprint.id,
                blueprint.id
            ),
        ));
    }
    Ok(blueprint)
}

/// Writes `blueprint`, replacing the one with the same id.
pub fn save(root: &Path, blueprint: &Blueprint) -> io::Result<()> {
    let file = blueprint_file(root, &blueprint.id)?;
    let dir = blueprints_dir(root);
    fs::create_dir_all(&dir).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot create {}: {error}", dir.display()),
        )
    })?;
    let text = serde_json::to_string_pretty(blueprint).map_err(io::Error::other)?;
    let temporary = dir.join(format!(".{}.json.tmp", blueprint.id));
    fs::write(&temporary, text).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot write {}: {error}", temporary.display()),
        )
    })?;
    fs::rename(&temporary, &file).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot write {}: {error}", file.display()),
        )
    })
}

pub fn delete(root: &Path, id: &str) -> io::Result<()> {
    let file = blueprint_file(root, id)?;
    fs::remove_file(&file).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot remove {}: {error}", file.display()),
        )
    })
}

/// An id made from `name` that no blueprint has yet: « Sentry triage → PR » gives
/// `sentry-triage-pr`, then `sentry-triage-pr-2`.
pub fn new_id(root: &Path, name: &str) -> io::Result<String> {
    let mut base = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            base.push(c);
        } else if !base.is_empty() && !base.ends_with('-') {
            base.push('-');
        }
    }
    let mut base = base.trim_end_matches('-').to_owned();
    base.truncate(48);
    let base = base.trim_end_matches('-');
    let base = if base.is_empty() { "workflow" } else { base };
    for number in 1u32.. {
        let id = if number == 1 {
            base.to_owned()
        } else {
            format!("{base}-{number}")
        };
        if !blueprint_file(root, &id)?.exists() {
            return Ok(id);
        }
    }
    Err(io::Error::other("no free blueprint id"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::{Field, Kind, Node};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("kindric-flows-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample(id: &str, name: &str) -> Blueprint {
        Blueprint {
            id: id.into(),
            name: name.into(),
            description: String::new(),
            nodes: vec![Node {
                id: "start".into(),
                title: "Start".into(),
                kind: Kind::Start {
                    schedules: Vec::new(),
                    inputs: vec![Field {
                        name: "x".into(),
                        description: String::new(),
                    }],
                },
                needs: Vec::new(),
                x: 0.0,
                y: 0.0,
            }],
            edges: Vec::new(),
        }
    }

    #[test]
    fn saved_blueprints_come_back_sorted_by_name() {
        let folder = Folder::new("save");
        save(&folder.0, &sample("b", "beta")).expect("saves");
        save(&folder.0, &sample("a", "Alpha")).expect("saves");
        let (found, unreadable) = list(&folder.0).expect("lists");
        assert!(unreadable.is_empty());
        assert_eq!(
            found.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
            vec!["a", "b"]
        );
        assert_eq!(load(&folder.0, "b").expect("loads"), sample("b", "beta"));
        delete(&folder.0, "b").expect("deletes");
        assert_eq!(list(&folder.0).expect("lists").0.len(), 1);
    }

    #[test]
    fn no_folder_yet_is_no_blueprint() {
        let folder = Folder::new("empty");
        assert!(list(&folder.0).expect("lists").0.is_empty());
    }

    #[test]
    fn a_bad_file_hides_no_other() {
        let folder = Folder::new("bad");
        save(&folder.0, &sample("good", "Good")).expect("saves");
        fs::write(blueprints_dir(&folder.0).join("bad.json"), "{").expect("writes");
        fs::write(
            blueprints_dir(&folder.0).join("other.json"),
            serde_json::to_string(&sample("good", "Good")).expect("json"),
        )
        .expect("writes");
        let (found, unreadable) = list(&folder.0).expect("lists");
        assert_eq!(found.len(), 1);
        assert_eq!(unreadable.len(), 2);
        assert!(
            unreadable
                .iter()
                .any(|u| u.error.contains("rename the file good.json")),
            "{unreadable:?}"
        );
    }

    #[test]
    fn ids_that_could_leave_the_folder_are_refused() {
        let folder = Folder::new("ids");
        assert!(load(&folder.0, "../secrets").is_err());
        assert!(save(&folder.0, &sample("../x", "x")).is_err());
    }

    #[test]
    fn new_ids_come_from_the_name() {
        let folder = Folder::new("new-id");
        assert_eq!(
            new_id(&folder.0, "Sentry triage → PR").expect("id"),
            "sentry-triage-pr"
        );
        save(&folder.0, &sample("sentry-triage-pr", "x")).expect("saves");
        assert_eq!(
            new_id(&folder.0, "Sentry triage → PR").expect("id"),
            "sentry-triage-pr-2"
        );
        assert_eq!(new_id(&folder.0, "→").expect("id"), "workflow");
    }
}
