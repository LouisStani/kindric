//! The workflows end to end: the real `kindric flow-service` and `kindric mcp`, on folders of
//! their own, with git, a bare repository as the remote, a small HTTP server, and
//! `examples/fake-tools.rs` as Claude Code and `gh`. Every kind of node, every way a run starts
//! (by hand, a pull request opened, a session's turn ended, a session's tool), a stop, a service
//! killed mid-step and started again, and the four tools of the sessions.
//!
//! `cargo test` builds the examples before it runs the tests; `cargo test --test flows_e2e` alone
//! does not: build the fake first with `cargo build -p kindric --example fake-tools`.
//!
//! On Windows the service finds its folders in the user's profile, whatever the environment
//! says: the test runs there only in CI (`CI` set), on a profile thrown away after.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use kindric_accounts::Paths;
use kindric_flows::blueprint::Blueprint;
use kindric_flows::launch::{self, Launch};
use kindric_flows::runs::{self, End, Run, StartedBy, StepState};
use kindric_flows::store;
use serde_json::{Value, json};

/// The session of the user that finishes a turn in the project.
const USER_SESSION: &str = "11111111-2222-4333-8444-555555555555";
/// Its process, as Claude Code's files name it.
const USER_PID: u32 = 4242;
/// The session that calls the tools.
const TOOL_SESSION: &str = "22222222-3333-4444-8555-666666666666";
/// What `gh pr create` answers (see `examples/fake-tools.rs`).
const PR_URL: &str = "https://github.com/kindric-tests/app/pull/12";
/// How long a run may take to show what is waited for: a pass of the service is 20 s.
const PATIENCE: Duration = Duration::from_secs(120);

/// Variables of the test's own environment that would reach the real sessions or the network.
const REMOVED: [&str; 12] = [
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "KINDRIC_FLOW_FOLDER",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "GIT_DIR",
];

/// The folders of one test, removed after it unless it failed.
struct World {
    top: PathBuf,
    home: PathBuf,
    root: PathBuf,
    project: PathBuf,
    origin: PathBuf,
    fake: PathBuf,
    path: OsString,
    service: Option<Child>,
    services: u32,
}

impl World {
    fn new() -> Self {
        let top = std::env::temp_dir().join(format!("kindric-flows-e2e-{}", std::process::id()));
        let _ = fs::remove_dir_all(&top);
        let home = top.join("home");
        let bin = top.join("bin");
        let fake = top.join("fake");
        for dir in [&home, &bin, &fake, &top.join("config"), &top.join("data")] {
            fs::create_dir_all(dir).expect("folder");
        }
        let paths = if cfg!(windows) {
            Paths::from_env().expect("the profile's folders")
        } else {
            Paths::from_roots(top.join("config"), top.join("data"), home.clone())
        };
        // The folders the refresher watches: there from the start, so it needs no fallback.
        for dir in ["sessions", "daemon", "jobs"] {
            fs::create_dir_all(paths.shared_root.join(dir)).expect("claude's folder");
        }
        fs::create_dir_all(&paths.config_dir).expect("accounts' folder");
        let root = store::root(&paths.kindric_data_dir().expect("data folder"));
        let fake_tools = fake_tools();
        let exe = std::env::consts::EXE_SUFFIX;
        for name in ["claude", "gh"] {
            fs::copy(&fake_tools, bin.join(format!("{name}{exe}"))).expect("fake tool");
        }
        let mut path = vec![bin];
        path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        let path = std::env::join_paths(path).expect("PATH");
        fs::write(
            top.join("gitconfig"),
            "[user]\n\tname = kindric e2e\n\temail = e2e@kindric.invalid\n[init]\n\tdefaultBranch = main\n",
        )
        .expect("git configuration");
        let world = Self {
            project: top.join("project"),
            origin: top.join("remote").join("kindric-tests").join("app.git"),
            top,
            home,
            root,
            fake,
            path,
            service: None,
            services: 0,
        };
        world.repositories();
        world
    }

    /// A command of the test's world: its own home, folders, git configuration and tools.
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        for name in REMOVED {
            command.env_remove(name);
        }
        command
            .env("PATH", &self.path)
            .env("FAKE_TOOLS_DIR", &self.fake)
            .env("GIT_CONFIG_GLOBAL", self.top.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0");
        if cfg!(unix) {
            command
                .env("HOME", &self.home)
                .env("XDG_CONFIG_HOME", self.top.join("config"))
                .env("XDG_DATA_HOME", self.top.join("data"))
                .env("XDG_STATE_HOME", self.top.join("state"))
                .env("XDG_CACHE_HOME", self.top.join("cache"))
                // No notification reaches the desktop of the one who runs the tests.
                .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", self.top.join("no-bus").display()));
        }
        command
    }

    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let output = self.command("git").arg("-C").arg(dir).args(args).output().expect("git runs");
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// The project, with one commit, its remote, and the pull request #7 on the remote.
    fn repositories(&self) {
        fs::create_dir_all(&self.origin).expect("remote");
        self.git(&self.origin, &["init", "-q", "--bare"]);
        fs::create_dir_all(&self.project).expect("project");
        self.git(&self.project, &["init", "-q", "-b", "main"]);
        fs::write(self.project.join("README.md"), "e2e\n").expect("readme");
        self.git(&self.project, &["add", "README.md"]);
        self.git(&self.project, &["commit", "-q", "-m", "base"]);
        let origin = self.origin.to_string_lossy().into_owned();
        self.git(&self.project, &["remote", "add", "origin", &origin]);
        self.git(&self.project, &["push", "-q", "origin", "main"]);
        self.git(&self.project, &["checkout", "-q", "-b", "feature"]);
        fs::write(self.project.join("feature.txt"), "pr\n").expect("feature");
        self.git(&self.project, &["add", "feature.txt"]);
        self.git(&self.project, &["commit", "-q", "-m", "pr change"]);
        self.git(&self.project, &["push", "-q", "origin", "feature:refs/pull/7/head"]);
        self.git(&self.project, &["checkout", "-q", "main"]);
        self.git(&self.project, &["branch", "-q", "-D", "feature"]);
    }

    fn project(&self) -> String {
        self.project.to_string_lossy().into_owned()
    }

    fn start_service(&mut self) {
        self.services += 1;
        let log = File::create(self.top.join(format!("service-{}.log", self.services))).expect("log");
        let child = self
            .command(env!("CARGO_BIN_EXE_kindric"))
            .arg("flow-service")
            .current_dir(&self.top)
            .stdin(Stdio::null())
            .stdout(log.try_clone().expect("log"))
            .stderr(log)
            .spawn()
            .expect("the service starts");
        self.service = Some(child);
        self.until("the service holds its lock", || kindric_flows::lock::service_runs(&self.root).then_some(()));
    }

    /// Kills the service as a stop of the computer would: nothing is said to it.
    fn kill_service(&mut self) {
        if let Some(mut child) = self.service.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.until("the service's lock is free", || (!kindric_flows::lock::service_runs(&self.root)).then_some(()));
    }

    fn save(&self, blueprint: Value) {
        let blueprint: Blueprint = serde_json::from_value(blueprint).expect("a blueprint");
        store::save(&self.root, &blueprint).expect("saved");
    }

    fn launch(&self, blueprint: &str, values: &[(&str, &str)]) -> String {
        let blueprint = store::load(&self.root, blueprint).expect("the blueprint");
        let launch = Launch {
            blueprint,
            project: self.project(),
            account: Some("default".into()),
            node_accounts: BTreeMap::new(),
            started_by: StartedBy::Hand,
            values: values.iter().map(|(name, value)| ((*name).into(), (*value).into())).collect(),
        };
        launch::ask(&self.root, &launch, now()).expect("asked")
    }

    fn runs_of(&self, blueprint: &str) -> Vec<Run> {
        runs::list(&self.root).map(|(all, _)| all).unwrap_or_default().into_iter().filter(|run| run.blueprint.id == blueprint).collect()
    }

    fn run(&self, id: &str) -> Option<Run> {
        runs::load(&self.root, id).ok()
    }

    fn ended(&self, id: &str, end: End) -> Run {
        self.until(&format!("the run {id} ends {end:?}"), || self.run(id).filter(|run| run.ended.is_some_and(|ended| ended.end == end)))
    }

    /// The calls the fake tools kept.
    fn calls(&self) -> Vec<Value> {
        fs::read_to_string(self.fake.join("calls.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    fn called(&self, program: &str, first: &str) -> Vec<Value> {
        self.calls().into_iter().filter(|call| call["program"] == program && call["args"][0] == first).collect()
    }

    /// Waits for `found` to give something; fails with what the service said and the runs.
    fn until<T>(&self, what: &str, mut found: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(value) = found() {
                return value;
            }
            if start.elapsed() > PATIENCE {
                panic!("{what}: not after {PATIENCE:?}\n{}", self.report());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn report(&self) -> String {
        let mut said = String::new();
        for service in 1..=self.services {
            let log = fs::read_to_string(self.top.join(format!("service-{service}.log"))).unwrap_or_default();
            said += &format!("--- service {service}:\n{log}\n");
        }
        for run in runs::list(&self.root).map(|(all, _)| all).unwrap_or_default() {
            said += &format!("--- run {}: {:?}\n", run.id, run.ended);
            for step in &run.steps {
                said += &format!("  {} pass {}: {:?} {:?}\n", step.node, step.pass, step.state, step.gives);
            }
        }
        said += &format!("--- calls:\n{}\n", fs::read_to_string(self.fake.join("calls.jsonl")).unwrap_or_default());
        said
    }

    /// What the user's session looks like to `claude agents --json` and in its file.
    fn user_session(&self, status: &str) {
        let agents = json!([{
            "id": "a1b2c3d4", "sessionId": USER_SESSION, "name": "user session",
            "kind": "background", "status": status, "pid": USER_PID, "cwd": self.project(),
        }]);
        fs::write(self.fake.join("agents.json"), agents.to_string()).expect("agents");
        let paths = if cfg!(windows) { Paths::from_env().expect("profile") } else { Paths::from_roots(self.top.join("config"), self.top.join("data"), self.home.clone()) };
        let file = json!({ "status": status, "sessionId": USER_SESSION, "pid": USER_PID });
        fs::write(paths.shared_root.join("sessions").join(format!("{USER_PID}.json")), file.to_string()).expect("session file");
    }
}

impl Drop for World {
    fn drop(&mut self) {
        if let Some(mut child) = self.service.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if std::thread::panicking() {
            eprintln!("the test's folders are kept in {}", self.top.display());
        } else {
            let _ = fs::remove_dir_all(&self.top);
        }
    }
}

/// `examples/fake-tools.rs`, built by `cargo test` into the profile's `examples/` folder. The test
/// itself is in `<profile>/deps/` with cargo up to 1.99, in `<profile>/build/kindric/<hash>/out/`
/// from 1.100 on: the profile's folder is the first parent that holds the example.
fn fake_tools() -> PathBuf {
    let exe = std::env::current_exe().expect("the test's path");
    let name = format!("fake-tools{}", std::env::consts::EXE_SUFFIX);
    let found = exe.ancestors().skip(1).map(|folder| folder.join("examples").join(&name)).find(|fake| fake.is_file());
    found.unwrap_or_else(|| panic!("examples/{name} is not built beside {}: cargo build -p kindric --example fake-tools", exe.display()))
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

fn canonical(path: impl AsRef<Path>) -> PathBuf {
    fs::canonicalize(path.as_ref()).unwrap_or_else(|_| path.as_ref().to_path_buf())
}

/// What the passes of `node` gave, in order.
fn gives(run: &Run, node: &str) -> Vec<BTreeMap<String, String>> {
    run.steps.iter().filter(|step| step.node == node && matches!(step.state, StepState::Done { .. })).map(|step| step.gives.clone()).collect()
}

/// An HTTP server that answers `fine` and keeps the lines of the requests.
fn http_server() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("address").port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut request = Vec::new();
            let mut byte = [0; 1];
            while !request.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|read| read == 1) {
                request.push(byte[0]);
            }
            let text = String::from_utf8_lossy(&request);
            kept.lock().expect("requests").push(text.lines().next().unwrap_or_default().to_owned());
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\nfine");
        }
    });
    (port, asked)
}

/// `kindric mcp` as Claude Code starts it for a session working in the project.
struct Mcp {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start(world: &World) -> Self {
        let mut child = world
            .command(env!("CARGO_BIN_EXE_kindric"))
            .arg("mcp")
            .env("CLAUDE_CODE_SESSION_ID", TOOL_SESSION)
            .current_dir(&world.project)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("kindric mcp starts");
        let input = child.stdin.take().expect("stdin");
        let output = BufReader::new(child.stdout.take().expect("stdout"));
        let mut mcp = Self { child, input, output, next: 1 };
        let init = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "e2e", "version": "1" } });
        mcp.ask("initialize", init);
        mcp.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        mcp
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.input, "{message}").expect("sent");
        self.input.flush().expect("flushed");
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).expect("read") > 0, "kindric mcp ended");
            let Ok(answer) = serde_json::from_str::<Value>(&line) else { continue };
            if answer["id"] == id {
                return answer;
            }
        }
    }

    /// The text a tool answers, and whether it is an error.
    fn call(&mut self, tool: &str, arguments: Value) -> (String, bool) {
        let answer = self.ask("tools/call", json!({ "name": tool, "arguments": arguments }));
        let result = &answer["result"];
        let text = result["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{tool}: {answer}")).to_owned();
        (text, result["isError"] == true)
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn command(id: &str, command: &str, needs: &[&str]) -> Value {
    json!({ "id": id, "title": id, "kind": "command", "command": command, "needs": needs_of(needs) })
}

fn needs_of(names: &[&str]) -> Value {
    names.iter().map(|name| json!({ "name": name })).collect()
}

fn edge(from: &str, to: &str) -> Value {
    json!({ "from": from, "to": to })
}

fn branch(from: &str, to: &str, which: &str) -> Value {
    json!({ "from": from, "to": to, "branch": which })
}

/// One run through every kind of node: a command, a condition, an API request, an agent that
/// loops once in its own session, Git that commits, pushes and opens a pull request, and a
/// notification of it.
fn chain(port: u16) -> Value {
    json!({
        "id": "chain", "name": "Chain",
        "nodes": [
            { "id": "start", "title": "Start", "kind": "start", "inputs": [{ "name": "name" }] },
            command("say", "echo {name}", &["name"]),
            { "id": "ok", "title": "ok?", "kind": "condition",
              "test": { "field": "exit_code", "op": "equals", "value": "0" }, "needs": needs_of(&["exit_code"]) },
            { "id": "wrong", "title": "wrong", "kind": "notify", "heading": "wrong", "body": "" },
            command("write", "echo done > done.txt", &[]),
            { "id": "api", "title": "api", "kind": "api", "method": "GET",
              "url": format!("http://127.0.0.1:{port}/check?name={{name}}"), "needs": needs_of(&["name"]) },
            { "id": "fix", "title": "fix", "kind": "agent", "agent": "claude_code",
              "prompt": "The API said {body}.\nfake-gives: {\"turn\": \"%TURN%\", \"summary\": \"checked {name}\"}",
              "gives": [{ "name": "turn" }, { "name": "summary" }], "needs": needs_of(&["body", "name"]) },
            { "id": "twice", "title": "twice?", "kind": "condition",
              "test": { "field": "turn", "op": "equals", "value": "2" }, "needs": needs_of(&["turn"]) },
            { "id": "git", "title": "git", "kind": "git", "commit": { "message": "{summary}" }, "push": true,
              "pull_request": { "title": "{summary}", "body": "e2e" }, "needs": needs_of(&["summary"]) },
            { "id": "note", "title": "note", "kind": "notify", "heading": "{pr_url}", "body": "", "needs": needs_of(&["pr_url"]) }
        ],
        "edges": [
            edge("start", "say"), edge("say", "ok"),
            branch("ok", "write", "yes"), branch("ok", "wrong", "no"),
            edge("write", "api"), edge("api", "fix"), edge("fix", "twice"),
            branch("twice", "git", "yes"), branch("twice", "fix", "no"),
            edge("git", "note")
        ]
    })
}

fn simple(id: &str, name: &str, nodes: Vec<Value>, events: Value, inputs: &[&str]) -> Value {
    let mut all = vec![json!({ "id": "start", "title": "Start", "kind": "start",
        "inputs": needs_of(inputs), "events": events })];
    let mut edges = Vec::new();
    let mut before = "start".to_owned();
    for node in nodes {
        let id = node["id"].as_str().expect("id").to_owned();
        edges.push(edge(&before, &id));
        before = id;
        all.push(node);
    }
    json!({ "id": id, "name": name, "nodes": all, "edges": edges })
}

#[test]
fn the_service_runs_every_node_trigger_stop_restart_and_tool() {
    if cfg!(windows) && std::env::var_os("CI").is_none() {
        eprintln!("skipped: on Windows the service would use the real profile; it runs in CI only");
        return;
    }
    let mut world = World::new();
    let (port, requests) = http_server();
    let project = world.project();
    world.save(chain(port));
    world.save(simple("slow", "Slow", vec![command("wait", "sleep 60", &[])], json!([]), &[]));
    world.save(simple("restart", "Restart", vec![command("pause", "sleep 5", &[]), command("after", "echo after", &[])], json!([]), &[]));
    world.save(simple("echo", "Echo", vec![command("say", "echo from-a-tool", &[])], json!([]), &[]));
    world.save(simple(
        "on-pr",
        "On PR",
        vec![command("log", "git log -1 --format=%s", &[])],
        json!([{ "on": "pr_opened", "project": project }]),
        &["number"],
    ));
    world.save(simple(
        "on-turn",
        "On turn",
        vec![command("who", "echo {session}", &["session"])],
        json!([{ "on": "session_done", "project": project }]),
        &["session"],
    ));

    // By hand, a pull request, a turn, a stop.
    let chained = world.launch("chain", &[("name", "world")]);
    let slow = world.launch("slow", &[]);
    world.user_session("busy");
    world.start_service();

    world.until("gh is asked for the pull requests", || (!world.called("gh", "pr").is_empty()).then_some(()));
    world.until("the pull requests seen are kept", || world.root.join("events.json").is_file().then_some(()));
    let prs = json!([{ "number": 7, "title": "A change", "headRefName": "feature", "url": "https://github.com/kindric-tests/app/pull/7" }]);
    fs::write(world.fake.join("prs.json"), prs.to_string()).expect("prs");
    // Asked again at the next pass instead of in 5 minutes.
    let mut seen: Value = serde_json::from_str(&fs::read_to_string(world.root.join("events.json")).expect("events")).expect("json");
    for (_, project) in seen["pull_requests"].as_object_mut().expect("by project") {
        project["asked_at"] = json!(0);
    }
    fs::write(world.root.join("events.json"), seen.to_string()).expect("events");

    world.until("the sessions are listed", || (!world.called("claude", "agents").is_empty()).then_some(()));
    std::thread::sleep(Duration::from_secs(1));
    world.user_session("idle");

    world.until("the slow command runs", || world.run(&slow).filter(|run| run.steps.iter().any(|step| step.node == "wait" && step.state == StepState::Running)));
    runs::ask_stop(&world.root, &slow).expect("stop asked");
    let stopped = world.ended(&slow, End::Stopped);
    assert!(gives(&stopped, "wait").is_empty(), "the command did not end by itself");

    let run = world.ended(&chained, End::Finished);
    let said = &gives(&run, "say")[0];
    assert_eq!(said["exit_code"], "0");
    assert!(said["output"].contains("world"), "{said:?}");
    assert!(gives(&run, "wrong").is_empty(), "the no branch was skipped");
    let api = &gives(&run, "api")[0];
    assert_eq!((api["status"].as_str(), api["body"].as_str()), ("200", "fine"));
    assert!(requests.lock().expect("requests").iter().any(|line| line.starts_with("GET /check?name=world ")), "{requests:?}");
    let fixed = gives(&run, "fix");
    assert_eq!(fixed.len(), 2, "the loop ran the agent twice");
    assert_eq!((fixed[0]["turn"].as_str(), fixed[1]["turn"].as_str()), ("1", "2"));
    assert_eq!(fixed[1]["summary"], "checked world");
    let turns = world.called("claude", "-p");
    let turns: Vec<&Value> = turns.iter().filter(|call| run.steps.iter().any(|step| step.session.as_deref() == call["session"].as_str())).collect();
    assert_eq!(turns.len(), 2, "{turns:?}");
    let resumed: Vec<&str> = turns[1]["args"].as_array().expect("args").iter().filter_map(Value::as_str).collect();
    assert!(resumed.windows(2).any(|pair| pair[0] == "--resume" && Some(pair[1]) == turns[0]["session"].as_str()), "{resumed:?}");
    let worktree = run.worktree.clone().expect("a worktree");
    assert_eq!(canonical(turns[0]["folder"].as_str().expect("folder")), canonical(&worktree.folder));
    let git = &gives(&run, "git")[0];
    assert_eq!(git["error"], "", "{git:?}");
    assert_eq!(git["pr_url"], PR_URL);
    assert_eq!(git["branch"], format!("flow/{chained}"));
    let origin = world.origin.clone();
    assert_eq!(world.git(&origin, &["rev-parse", &format!("refs/heads/flow/{chained}")]), git["commit"]);
    assert!(world.git(&origin, &["show", "--name-only", "--format=%s", &git["commit"]]).contains("done.txt"));
    let created = world.called("gh", "pr").into_iter().find(|call| call["args"][1] == "create").expect("gh pr create");
    assert!(created["args"].as_array().expect("args").iter().any(|arg| arg == "checked world"), "{created}");
    let note = &gives(&run, "note")[0];
    if cfg!(target_os = "linux") {
        assert_ne!(note["error"], "", "no desktop to show it on: the node says why");
    }
    assert!(note.contains_key("error"));

    let pr = world.until("a run starts on the pull request", || world.runs_of("on-pr").into_iter().next());
    let pr = world.ended(&pr.id, End::Finished);
    assert!(matches!(&pr.started_by, StartedBy::Event { what } if what.contains("#7")), "{:?}", pr.started_by);
    assert_eq!(pr.values["number"], "7");
    assert!(gives(&pr, "log")[0]["output"].contains("pr change"), "the worktree starts from the pull request");

    let turn = world.until("a run starts on the session's turn", || world.runs_of("on-turn").into_iter().next());
    let turn = world.ended(&turn.id, End::Finished);
    // kindric's key of the session: its account, then the id `claude agents` gives it.
    assert_eq!(gives(&turn, "who")[0]["output"].trim(), "default/a1b2c3d4");
    assert_eq!(world.runs_of("on-turn").len(), 1, "the sessions of the runs start nothing");
    world.kill_service();

    // A step cut by the end of the service runs again when it starts.
    let restarted = world.launch("restart", &[]);
    world.start_service();
    world.until("the pause runs", || world.run(&restarted).filter(|run| run.steps.iter().any(|step| step.node == "pause" && step.state == StepState::Running)));
    world.kill_service();
    assert!(world.run(&restarted).expect("the run").is_going());

    // The tools of a session, while no service runs and once it does.
    let mut mcp = Mcp::start(&world);
    let (listed, error) = mcp.call("list_workflows", json!({}));
    assert!(!error && listed.contains("Chain") && listed.contains("Echo"), "{listed}");
    let (said, error) = mcp.call("run_workflow", json!({ "workflow": "Echo" }));
    assert!(!error && said.contains("service is not running"), "{said}");
    let echo = launch::asked(&world.root).expect("asked").0.into_iter().find(|(_, launch, _)| launch.blueprint.id == "echo").expect("echo asked").0;
    let (said, error) = mcp.call("run_workflow", json!({ "workflow": "slow" }));
    assert!(!error, "{said}");
    let slow = launch::asked(&world.root).expect("asked").0.into_iter().find(|(_, launch, _)| launch.blueprint.id == "slow").expect("slow asked").0;
    let (said, _) = mcp.call("read_run", json!({ "id": echo }));
    assert!(said.contains("not running"), "{said}");

    world.start_service();
    let run = world.ended(&restarted, End::Finished);
    assert!(gives(&run, "after")[0]["output"].contains("after"));
    let run = world.ended(&echo, End::Finished);
    assert!(matches!(&run.started_by, StartedBy::Session { session } if session == TOOL_SESSION));
    let (said, error) = mcp.call("read_run", json!({ "id": echo }));
    assert!(!error && said.contains("from-a-tool"), "{said}");
    world.until("the slow run runs", || world.run(&slow).filter(|run| run.steps.iter().any(|step| step.state == StepState::Running)));
    let (said, error) = mcp.call("stop_workflow", json!({ "id": slow }));
    assert!(!error && said.contains("stops"), "{said}");
    world.ended(&slow, End::Stopped);
    let (said, _) = mcp.call("read_run", json!({}));
    assert!(said.contains(&echo) && said.contains(&slow), "{said}");
}
