//! Runs: one launch of a blueprint in a project, from its start to its end. A run keeps a copy
//! of the blueprint as it was when it started, so that changing the blueprint changes no run
//! already going. Runs never fail: they finish, or someone stops them. A run that ended is kept
//! 30 days, then removed.
//!
//! On disk: one JSON file each in `<root>/runs`.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::blueprint::{Blueprint, Branch, Kind, is_valid_id};
use crate::files;
use crate::store::Unreadable;

/// How long a run that ended is kept.
pub const KEEP_DAYS: i64 = 30;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    /// The blueprint as it was when the run started.
    pub blueprint: Blueprint,
    /// The project folder the run works in.
    pub project: String,
    /// The account chosen at launch; None: the one kindric would pick in that project.
    #[serde(default)]
    pub account: Option<String>,
    /// Accounts chosen at launch for some nodes, by node id.
    #[serde(default)]
    pub node_accounts: BTreeMap<String, String>,
    pub started_by: StartedBy,
    /// Values of the Start node's inputs.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
    /// Seconds since the Unix epoch.
    pub started: i64,
    #[serde(default)]
    pub ended: Option<Ended>,
    /// The run's own worktree of the project, once made; none when the project is in no git
    /// repository.
    #[serde(default)]
    pub worktree: Option<Worktree>,
    /// Each pass of each node, in the order they started.
    #[serde(default)]
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    pub path: String,
    /// The project folder inside it: the nodes work there.
    pub folder: String,
    /// The branch it is on: what the run commits stays there.
    pub branch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum StartedBy {
    /// Launched by hand in kindric's window.
    Hand,
    /// Launched by an agent through kindric's tool; the result goes back to its session.
    Session {
        session: String,
    },
    /// One of the Start node's schedules; `late` when it fell while the computer was off.
    Schedule {
        late: bool,
    },
    Event {
        what: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    pub at: i64,
    pub end: End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    Finished,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub node: String,
    /// 1 for the first pass of the node, then 2, 3… each time a loop or a missing field brings
    /// the run back to it.
    pub pass: u32,
    pub started: i64,
    /// Order of the run's events: each start and each end of a step takes the next number.
    #[serde(default)]
    pub seq: u64,
    pub state: StepState,
    /// The fields the node gave.
    #[serde(default)]
    pub gives: BTreeMap<String, String>,
    /// The agent session of an Agent node, to show its thread.
    #[serde(default)]
    pub session: Option<String>,
    /// The account an Agent node runs on.
    #[serde(default)]
    pub account: Option<String>,
    #[serde(default)]
    pub purpose: Purpose,
    /// The edge a condition took.
    #[serde(default)]
    pub branch: Option<Branch>,
    /// What an agent said it lacked to give its fields.
    #[serde(default)]
    pub missing: Option<Missing>,
}

/// Why a node runs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "for", rename_all = "snake_case")]
pub enum Purpose {
    /// The run reached it along the edges.
    #[default]
    Flow,
    /// `asker`, further on, lacks something this node can give: it is asked again, in its own
    /// session, and its edges do not fire.
    Answer { asker: String, ask: String },
    /// It lacked something; now it has what was asked for, or no node before it can give it.
    Again {
        ask: String,
        answered_by: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    /// The fields it lacks, when it named some.
    #[serde(default)]
    pub fields: Vec<String>,
    /// What it lacks, in its own words.
    pub ask: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum StepState {
    Running,
    /// The agent could not do its turn (its account at its limit, or it broke): the node goes on
    /// at `until`.
    Waiting {
        until: i64,
        why: String,
    },
    Done {
        at: i64,
        #[serde(default)]
        seq: u64,
    },
    /// Cut by a stop of the run, at `at`.
    Stopped {
        at: i64,
    },
}

impl Run {
    /// The folder the nodes work in: the project inside the run's worktree, else the project.
    pub fn folder(&self) -> &str {
        self.worktree
            .as_ref()
            .map_or(&self.project, |worktree| &worktree.folder)
    }

    pub fn is_going(&self) -> bool {
        self.ended.is_none()
    }

    /// The account an Agent node runs on: the one chosen for it at launch, else the one written
    /// in the blueprint, else the run's.
    pub fn account_for(&self, node: &str) -> Option<String> {
        if let Some(account) = self.node_accounts.get(node) {
            return Some(account.clone());
        }
        if let Some(Kind::Agent {
            account: Some(account),
            ..
        }) = self.blueprint.node(node).map(|node| &node.kind)
        {
            return Some(account.clone());
        }
        self.account.clone()
    }

    /// The number the next start or end of a step takes.
    pub fn next_seq(&self) -> u64 {
        self.steps
            .iter()
            .map(|step| match step.state {
                StepState::Done { seq, .. } => seq.max(step.seq),
                _ => step.seq,
            })
            .max()
            .map_or(1, |last| last + 1)
    }

    /// The last pass of `node`, if it ran.
    pub fn last_step(&self, node: &str) -> Option<&Step> {
        self.steps.iter().rev().find(|step| step.node == node)
    }
}

fn runs_dir(root: &Path) -> PathBuf {
    root.join("runs")
}

fn run_file(root: &Path, id: &str) -> io::Result<PathBuf> {
    if !is_valid_id(id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("« {id} » is not a run id"),
        ));
    }
    Ok(runs_dir(root).join(format!("{id}.json")))
}

fn stops_dir(root: &Path) -> PathBuf {
    root.join("stops")
}

/// Asks the service to stop the run `id`: at its next pass it kills what the run's steps started
/// and ends the run. Asking twice changes nothing.
pub fn ask_stop(root: &Path, id: &str) -> io::Result<()> {
    let run = load(root, id)?;
    if !run.is_going() {
        return Err(io::Error::other(format!("The run {id} already ended.")));
    }
    files::write_json(&stops_dir(root).join(format!("{id}.json")), &())
}

/// The runs a stop was asked for, and each one's file, to remove once it is stopped.
pub fn stops_asked(root: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    Ok(files::json_files(&stops_dir(root))?
        .into_iter()
        .filter_map(|file| {
            let id = file.file_stem()?.to_str()?.to_owned();
            Some((id, file))
        })
        .collect())
}

/// The branches of the runs' worktrees start with this.
pub const BRANCH_PREFIX: &str = "flow/";

/// Where the worktree of run `id` goes, out of the project, and the branch it is on.
pub fn worktree_place(root: &Path, id: &str) -> (PathBuf, String) {
    (
        root.join("worktrees").join(id),
        format!("{BRANCH_PREFIX}{id}"),
    )
}

/// An id no run has yet, nor a launch waiting: the blueprint's id and the time the run starts.
pub fn new_id(root: &Path, blueprint: &str, now: i64) -> io::Result<String> {
    let mut base = blueprint.chars().take(40).collect::<String>();
    base = base.trim_end_matches('-').to_owned();
    for number in 1u32.. {
        let id = if number == 1 {
            format!("{base}-{now}")
        } else {
            format!("{base}-{now}-{number}")
        };
        if !run_file(root, &id)?.exists() && !crate::launch::file(root, &id).exists() {
            return Ok(id);
        }
    }
    Err(io::Error::other("no free run id"))
}

pub fn save(root: &Path, run: &Run) -> io::Result<()> {
    files::write_json(&run_file(root, &run.id)?, run)
}

pub fn load(root: &Path, id: &str) -> io::Result<Run> {
    files::read_json(&run_file(root, id)?, "a run")
}

/// Every run, the latest started first, and the files that could not be read.
pub fn list(root: &Path) -> io::Result<(Vec<Run>, Vec<Unreadable>)> {
    let mut runs = Vec::new();
    let mut unreadable = Vec::new();
    for file in files::json_files(&runs_dir(root))? {
        match files::read_json::<Run>(&file, "a run") {
            Ok(run) => runs.push(run),
            Err(error) => unreadable.push(Unreadable {
                file,
                error: error.to_string(),
            }),
        }
    }
    runs.sort_by(|a, b| b.started.cmp(&a.started).then_with(|| b.id.cmp(&a.id)));
    Ok((runs, unreadable))
}

/// Removes the runs that ended more than [`KEEP_DAYS`] days before `now`, and gives them back so
/// that what they left (their worktrees) can go too. Runs still going are kept however old.
pub fn remove_old(root: &Path, now: i64) -> io::Result<Vec<Run>> {
    let limit = now - KEEP_DAYS * 24 * 3600;
    let mut removed = Vec::new();
    for run in list(root)?.0 {
        if run.ended.is_some_and(|ended| ended.at < limit) {
            files::remove(&run_file(root, &run.id)?)?;
            removed.push(run);
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::{Agent, Field, Node};
    use std::fs;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("kindric-runs-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn node(id: &str, kind: Kind) -> Node {
        Node {
            id: id.into(),
            title: id.into(),
            kind,
            needs: Vec::new(),
            x: 0.0,
            y: 0.0,
        }
    }

    fn agent(account: Option<&str>) -> Kind {
        Kind::Agent {
            agent: Agent::ClaudeCode,
            account: account.map(Into::into),
            prompt: "go".into(),
            gives: vec![Field {
                name: "out".into(),
                description: String::new(),
            }],
        }
    }

    fn run(id: &str, started: i64, ended: Option<i64>) -> Run {
        Run {
            id: id.into(),
            blueprint: Blueprint {
                id: "triage".into(),
                name: "Triage".into(),
                description: String::new(),
                nodes: vec![
                    node(
                        "start",
                        Kind::Start {
                            inputs: Vec::new(),
                            schedules: Vec::new(),
                            events: Vec::new(),
                        },
                    ),
                    node("plain", agent(None)),
                    node("fixed", agent(Some("pro"))),
                ],
                edges: Vec::new(),
            },
            project: "/p".into(),
            account: Some("lystriq".into()),
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Schedule { late: true },
            values: BTreeMap::new(),
            started,
            ended: ended.map(|at| Ended {
                at,
                end: End::Finished,
            }),
            worktree: None,
            steps: Vec::new(),
        }
    }

    const DAY: i64 = 24 * 3600;

    #[test]
    fn runs_come_back_latest_first() {
        let folder = Folder::new("list");
        save(&folder.0, &run("a", 100, None)).expect("saves");
        save(&folder.0, &run("b", 200, Some(300))).expect("saves");
        let (runs, unreadable) = list(&folder.0).expect("lists");
        assert!(unreadable.is_empty());
        assert_eq!(
            runs.iter().map(|run| run.id.as_str()).collect::<Vec<_>>(),
            vec!["b", "a"]
        );
        assert_eq!(
            load(&folder.0, "b").expect("loads"),
            run("b", 200, Some(300))
        );
    }

    #[test]
    fn ended_runs_go_after_thirty_days_and_going_ones_stay() {
        let folder = Folder::new("old");
        let now = 100 * DAY;
        save(&folder.0, &run("old", 0, Some(now - 31 * DAY))).expect("saves");
        save(&folder.0, &run("recent", 0, Some(now - 29 * DAY))).expect("saves");
        save(&folder.0, &run("going", 0, None)).expect("saves");
        let removed = remove_old(&folder.0, now).expect("removes");
        assert_eq!(
            removed
                .iter()
                .map(|run| run.id.as_str())
                .collect::<Vec<_>>(),
            vec!["old"]
        );
        let left: Vec<String> = list(&folder.0)
            .expect("lists")
            .0
            .into_iter()
            .map(|run| run.id)
            .collect();
        assert_eq!(left.len(), 2);
        assert!(left.contains(&"recent".to_owned()) && left.contains(&"going".to_owned()));
    }

    #[test]
    fn the_account_chosen_for_a_node_comes_first() {
        let mut run = run("a", 0, None);
        assert_eq!(run.account_for("plain").as_deref(), Some("lystriq"));
        assert_eq!(run.account_for("fixed").as_deref(), Some("pro"));
        run.node_accounts.insert("fixed".into(), "joe".into());
        assert_eq!(run.account_for("fixed").as_deref(), Some("joe"));
    }

    #[test]
    fn new_ids_are_free_and_valid() {
        let folder = Folder::new("ids");
        let long = "a".repeat(64);
        let id = new_id(&folder.0, &long, 1_800_000_000).expect("id");
        assert!(is_valid_id(&id), "{id}");
        save(&folder.0, &run(&id, 0, None)).expect("saves");
        let second = new_id(&folder.0, &long, 1_800_000_000).expect("id");
        assert_eq!(second, format!("{id}-2"));
        assert!(load(&folder.0, "../x").is_err());
    }

    #[test]
    fn json_of_a_step() {
        let step = Step {
            node: "fix".into(),
            pass: 2,
            started: 10,
            seq: 3,
            state: StepState::Waiting {
                until: 20,
                why: "account louis at its limit".into(),
            },
            gives: BTreeMap::new(),
            session: None,
            account: Some("louis".into()),
            purpose: Purpose::Flow,
            branch: None,
            missing: None,
        };
        let json = serde_json::to_value(&step).expect("json");
        assert_eq!(json["state"]["state"], "waiting");
        assert_eq!(serde_json::from_value::<Step>(json).expect("reads"), step);
    }

    #[test]
    fn the_nodes_work_in_the_worktree_when_there_is_one() {
        let mut run = run("r-1", 1, None);
        assert_eq!(run.folder(), run.project);
        let (path, branch) = worktree_place(Path::new("/data/flows"), &run.id);
        assert_eq!(
            path,
            Path::new("/data/flows").join("worktrees").join(&run.id)
        );
        assert_eq!(branch, format!("flow/{}", run.id));
        run.worktree = Some(Worktree {
            path: "/w".into(),
            folder: "/w/sub".into(),
            branch,
        });
        assert_eq!(run.folder(), "/w/sub");
    }
}
