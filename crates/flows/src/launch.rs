//! Launches asked from outside the service (a session through kindric's tool, the page): each is
//! a file the service reads at its next pass, named by the id its run will have, so that whoever
//! asked knows it at once, to follow the run or stop it. The blueprint goes in it as it was when
//! the launch was asked: a run keeps the version it started with.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::blueprint::{Blueprint, Kind};
use crate::check;
use crate::files::{self, failed};
use crate::runs::{self, StartedBy};
use crate::store::Unreadable;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Launch {
    pub blueprint: Blueprint,
    /// The project folder the run works in.
    pub project: String,
    /// None: the account kindric picks in that project.
    #[serde(default)]
    pub account: Option<String>,
    #[serde(default)]
    pub node_accounts: BTreeMap<String, String>,
    pub started_by: StartedBy,
    /// Values of the Start node's inputs; an input not given is empty.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

fn launches_dir(root: &Path) -> PathBuf {
    root.join("launches")
}

/// The file of the launch of run `id`, asked or not.
pub(crate) fn file(root: &Path, id: &str) -> PathBuf {
    launches_dir(root).join(format!("{id}.json"))
}

/// What keeps `launch` from starting, in sentences the one who asked can act on; none when it can.
pub fn problems(launch: &Launch) -> Vec<String> {
    let blueprint = &launch.blueprint;
    let mut problems: Vec<String> = check::check(blueprint)
        .into_iter()
        .map(|problem| match problem.node {
            Some(node) => format!("« {node} »: {}", problem.message),
            None => problem.message,
        })
        .collect();
    if !Path::new(&launch.project).is_absolute() {
        problems.push(format!(
            "The project « {} » is not a full path: give the folder the run works in.",
            launch.project
        ));
    }
    let inputs: Vec<&str> = match blueprint.start().map(|start| &start.kind) {
        Some(Kind::Start { inputs, .. }) => {
            inputs.iter().map(|input| input.name.as_str()).collect()
        }
        _ => Vec::new(),
    };
    for name in launch.values.keys() {
        if !inputs.contains(&name.as_str()) {
            problems.push(if inputs.is_empty() {
                format!(
                    "« {name} » is not an input of « {} », which takes none.",
                    blueprint.name
                )
            } else {
                format!(
                    "« {name} » is not an input of « {} »: its inputs are {}.",
                    blueprint.name,
                    inputs.join(", ")
                )
            });
        }
    }
    for node in launch.node_accounts.keys() {
        if !matches!(
            blueprint.node(node).map(|node| &node.kind),
            Some(Kind::Agent { .. })
        ) {
            problems.push(format!(
                "« {node} » is not an agent of « {} »: only an agent takes an account.",
                blueprint.name
            ));
        }
    }
    problems
}

/// Asks the service to start `launch`; gives the id its run will have. Refused, with every
/// problem, when it could not start.
pub fn ask(root: &Path, launch: &Launch, now: i64) -> Result<String, String> {
    let problems = problems(launch);
    if !problems.is_empty() {
        return Err(format!(
            "« {} » cannot start: {}",
            launch.blueprint.name,
            problems.join(" ")
        ));
    }
    write(root, launch, now).map_err(|error| format!("The launch could not be asked: {error}"))
}

/// Writes the launch under the first free run id. The file appears whole and only if no other
/// launch took that id meanwhile: written aside, then linked to its name, which fails when the
/// name is taken.
fn write(root: &Path, launch: &Launch, now: i64) -> io::Result<String> {
    let dir = launches_dir(root);
    fs::create_dir_all(&dir).map_err(|error| failed("create", &dir, error))?;
    let text = serde_json::to_string_pretty(launch).map_err(io::Error::other)?;
    let aside = dir.join(format!(".asked-{}-{now}.tmp", std::process::id()));
    fs::write(&aside, text).map_err(|error| failed("write", &aside, error))?;
    let written = (|| {
        for _ in 0..100 {
            let id = runs::new_id(root, &launch.blueprint.id, now)?;
            let target = file(root, &id);
            match fs::hard_link(&aside, &target) {
                Ok(()) => return Ok(id),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(failed("write", &target, error)),
            }
        }
        Err(io::Error::other("no free run id"))
    })();
    let _ = fs::remove_file(&aside);
    written
}

/// The launches asked, the oldest id first: run id, launch, its file to remove once taken. And
/// the files that could not be read.
#[allow(clippy::type_complexity)]
pub fn asked(root: &Path) -> io::Result<(Vec<(String, Launch, PathBuf)>, Vec<Unreadable>)> {
    let mut launches = Vec::new();
    let mut unreadable = Vec::new();
    for file in files::json_files(&launches_dir(root))? {
        let Some(id) = file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_owned)
        else {
            continue;
        };
        match files::read_json::<Launch>(&file, "a launch") {
            Ok(launch) => launches.push((id, launch, file)),
            Err(error) => unreadable.push(Unreadable {
                file,
                error: error.to_string(),
            }),
        }
    }
    Ok((launches, unreadable))
}

/// Whether the launch of run `id` waits for the service.
pub fn is_waiting(root: &Path, id: &str) -> bool {
    crate::blueprint::is_valid_id(id) && file(root, id).exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::{Field, Node};

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("kindric-launch-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn launch(project: &Path) -> Launch {
        Launch {
            blueprint: Blueprint {
                id: "triage".into(),
                name: "Triage".into(),
                description: String::new(),
                nodes: vec![Node {
                    id: "start".into(),
                    title: "Start".into(),
                    kind: Kind::Start {
                        inputs: vec![Field {
                            name: "issue".into(),
                            description: String::new(),
                        }],
                        schedules: Vec::new(),
                        events: Vec::new(),
                    },
                    needs: Vec::new(),
                    x: 0.0,
                    y: 0.0,
                }],
                edges: Vec::new(),
            },
            project: project.display().to_string(),
            account: None,
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Session {
                session: "s1".into(),
            },
            values: BTreeMap::from([("issue".into(), "42".into())]),
        }
    }

    #[test]
    fn each_launch_has_its_own_run_id_at_once() {
        let folder = Folder::new("ids");
        let wanted = launch(&folder.0);
        let first = ask(&folder.0, &wanted, 100).expect("asked");
        let second = ask(&folder.0, &wanted, 100).expect("asked");
        assert_eq!(
            (first.as_str(), second.as_str()),
            ("triage-100", "triage-100-2")
        );
        assert!(is_waiting(&folder.0, &first));
        let (launches, unreadable) = asked(&folder.0).expect("listed");
        assert!(unreadable.is_empty());
        assert_eq!(launches.len(), 2);
        assert_eq!(launches[0].1, wanted);
        // Only the two launches are left in the folder.
        assert_eq!(
            fs::read_dir(launches_dir(&folder.0)).expect("dir").count(),
            2
        );
    }

    #[test]
    fn a_launch_that_cannot_start_is_refused_with_every_problem() {
        let folder = Folder::new("refused");
        let mut wanted = launch(Path::new("relative"));
        wanted.values.insert("other".into(), "x".into());
        wanted.node_accounts.insert("start".into(), "louis".into());
        let error = ask(&folder.0, &wanted, 100).expect_err("refused");
        assert!(error.contains("« relative » is not a full path"), "{error}");
        assert!(
            error.contains("« other » is not an input of « Triage »: its inputs are issue."),
            "{error}"
        );
        assert!(error.contains("« start » is not an agent"), "{error}");
        assert!(!launches_dir(&folder.0).exists());
    }
}
