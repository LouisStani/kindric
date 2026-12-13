//! Starts of a blueprint on an event: a session of a project that finished a turn, or a pull
//! request opened in a project's repository. The event fills the Start node's inputs that bear
//! the names of its fields; the listener's own values fill the others.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One sentence that says what happened, given by every event: what 1.0 gave as `{{input}}`.
pub const SAID: &str = "input";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listen {
    pub on: Event,
    /// The project whose sessions or pull requests start a run, and the folder the run works in.
    pub project: String,
    /// None: the account kindric would pick for a session in that project.
    #[serde(default)]
    pub account: Option<String>,
    /// Values of the Start node's inputs the event does not give.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// A session working in the project finished a turn.
    SessionDone,
    /// A pull request was opened in the project's repository.
    PrOpened,
}

impl Event {
    /// The fields this event gives.
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Event::SessionDone => &[SAID, "session", "folder", "reply"],
            Event::PrOpened => &[SAID, "number", "title", "branch", "url"],
        }
    }

    /// How the page and the problems name it.
    pub fn label(self) -> &'static str {
        match self {
            Event::SessionDone => "a session finished a turn",
            Event::PrOpened => "a pull request was opened",
        }
    }
}

/// What is wrong with the listener `listen`, number `which` (from 1) of a Start node whose inputs
/// are `inputs`, in sentences the user can act on.
pub fn problems(which: usize, listen: &Listen, inputs: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    if listen.project.trim().is_empty() {
        found.push(format!("Event {which} has no project to listen to."));
    }
    let given = listen.on.fields();
    for input in inputs {
        if !given.contains(input) && !listen.values.contains_key(*input) {
            found.push(format!("Event {which} gives no value for « {input} »."));
        }
    }
    for name in listen.values.keys() {
        if given.contains(&name.as_str()) {
            found.push(format!(
                "Event {which} gives « {name} » itself: when {}, it is filled from what happened.",
                listen.on.label()
            ));
        } else if !inputs.contains(&name.as_str()) {
            found.push(format!(
                "Event {which} gives « {name} », which is not an input of Start."
            ));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen(on: Event, project: &str, values: &[(&str, &str)]) -> Listen {
        Listen {
            on,
            project: project.into(),
            account: None,
            values: values
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect(),
        }
    }

    #[test]
    fn the_event_and_the_values_fill_every_input() {
        let pr = listen(Event::PrOpened, "~/api", &[("goal", "review")]);
        assert_eq!(problems(1, &pr, &["url", "goal"]), Vec::<String>::new());
        assert_eq!(
            problems(1, &pr, &["url", "goal", "reply"]),
            vec!["Event 1 gives no value for « reply »."],
            "reply is a field of a session's turn, not of a pull request"
        );
        let turn = listen(Event::SessionDone, " ", &[("reply", "x"), ("other", "1")]);
        assert_eq!(
            problems(2, &turn, &["reply"]),
            vec![
                "Event 2 has no project to listen to.",
                "Event 2 gives « other », which is not an input of Start.",
                "Event 2 gives « reply » itself: when a session finished a turn, it is filled from what happened.",
            ]
        );
    }

    #[test]
    fn a_listener_reads_as_its_json() {
        let text = r#"{"on":"session_done","project":"~/web","values":{"goal":"check"}}"#;
        let read: Listen = serde_json::from_str(text).unwrap();
        assert_eq!(
            read,
            listen(Event::SessionDone, "~/web", &[("goal", "check")])
        );
        let back = serde_json::to_value(listen(Event::PrOpened, "~/p", &[])).unwrap();
        assert_eq!(back["on"], "pr_opened");
    }
}
