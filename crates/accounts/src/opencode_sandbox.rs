//! The sandbox of a project (see `sandbox`) for OpenCode, which has none of its own. Every OpenCode
//! account runs with a plugin of kindric's, loaded by the configuration OpenCode reads last
//! (`opencode::CONTENT_VARIABLE`): no file of a project can remove it. The plugin asks
//! `kindric-accounts sandbox-shell` each time, so the switch of a project acts at once, on the
//! sessions already open too:
//! - before any tool changes a file, whatever the permissions of the account or of a folder say;
//! - for every shell command, which runs in bubblewrap under Linux and sandbox-exec under macOS;
//! - for what the model is told.
//!
//! Not held: what OpenCode starts by itself (formatters, language and MCP servers, plugins). A
//! command cannot change the files that name them, but can add one where there is none.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::codex_project::{common_git_dir, git_root};
use crate::console::hide_console;
use crate::error::{Error, Result, fail};
use crate::files;
use crate::opencode;
use crate::paths::Paths;
use crate::sandbox::{self, Held};
use crate::usage;

/// `sandbox-shell <account> <directory> --check [<file>...]`: what holds the sessions of `account`
/// in `directory`, and whether they may change the files. Any other arguments are those of a shell
/// command to run there.
pub const SUBCOMMAND: &str = "sandbox-shell";
const CHECK: &str = "--check";

/// In the folder of the account: the plugin, and the script it runs kindric-accounts with.
const PLUGIN_DIR: &str = "kindric-sandbox";
/// OpenCode takes the path of a program alone as its shell: a script names the rest.
const SHELL_FILE: &str = "sandbox-shell";
const PLUGIN_ID: &str = "kindric.sandbox";

/// How long OpenCode gets to load the plugin in a folder, and between two looks.
const PLUGIN_WAIT: Duration = Duration::from_secs(10);
const PLUGIN_PAUSE: Duration = Duration::from_millis(200);

/// What runs outside the sandbox once a session starts again, in a folder: git's configuration and
/// hooks, and the configurations of the agents.
const KEPT: [&str; 8] =
    [".git/config", ".git/hooks", ".opencode", "opencode.json", "opencode.jsonc", ".codex", ".claude/settings.json", ".claude/settings.local.json"];

const PACKAGE: &str = r#"{ "name": "kindric-sandbox", "version": "1.0.0", "type": "module", "main": "index.js" }
"#;

/// `__PROJECTS__` is written in by `write_plugin`: the folder of the projects and their switches.
const PLUGIN: &str = r#"// Written by kindric: keeps the sessions of a sandboxed project in it.
import { execFile } from "node:child_process"
import { existsSync, readdirSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"

const shell = join(dirname(fileURLToPath(import.meta.url)), "sandbox-shell")
const projects = __PROJECTS__

// With no sandbox on anywhere, nothing is asked.
const anySandbox = () => {
  try {
    return readdirSync(projects).some((project) => existsSync(join(projects, project, "sandbox")))
  } catch (error) {
    return error.code !== "ENOENT"
  }
}

export default {
  id: "kindric.sandbox",
  async setup(ctx) {
    const directory = ctx.location.directory
    const env = { ...process.env, KINDRIC_SANDBOX_DIRECTORY: directory }
    // What holds this folder: {} when nothing does. Fails when that is not known.
    const held = (files = []) => new Promise((resolve, reject) => {
      if (!anySandbox()) return resolve({})
      execFile(shell, ["--check", ...files], { env, cwd: "/" }, (error, stdout, stderr) => {
        if (error) return reject(new Error(`The sandbox of this project could not be checked, so this did not run. Tell the user. ${stderr.trim() || error.message}`))
        try {
          resolve(JSON.parse(stdout))
        } catch (error) {
          reject(error)
        }
      })
    })
    await ctx.permission.hook("evaluate", async (ask) => {
      if (ask.action !== "edit" || ask.effect === "deny") return
      const { refused } = await held(ask.resources)
      if (refused) throw new Error(refused)
    })
    await ctx.shell.hook("create.before", async (command) => {
      if (!(await held()).sandbox) return
      command.shell = shell
      command.env.KINDRIC_SANDBOX_DIRECTORY = directory
    })
    const tell = async (context) => {
      const { sandbox } = await held().catch(() => ({}))
      if (sandbox) context.system.push({ type: "text", text: sandbox })
    }
    await ctx.session.hook("context", tell)
  },
}
"#;

fn plugin_dir(dir: &Path) -> PathBuf {
    dir.join(PLUGIN_DIR)
}

/// Writes the plugin of the account `name` in `dir`. Without a kindric-accounts to run, nothing is
/// written: `check` then refuses the sessions of a sandboxed project. On Windows, where commands
/// cannot be sandboxed, OpenCode is not held at all.
pub(crate) fn write_plugin(paths: &Paths, dir: &Path, name: &str) -> Result<()> {
    match usage::program() {
        Some(program) if !cfg!(windows) => write_plugin_with(paths, dir, name, &program),
        _ => Ok(()),
    }
}

fn write_plugin_with(paths: &Paths, dir: &Path, name: &str, program: &Path) -> Result<()> {
    let folder = plugin_dir(dir);
    let shell = folder.join(SHELL_FILE);
    let plugin = PLUGIN.replace("__PROJECTS__", &Value::from(paths.projects_dir().to_string_lossy()).to_string());
    let script = format!(
        "#!/bin/sh\n# Written by kindric: runs a command of a session in the sandbox of its project.\n{}exec {} {SUBCOMMAND} {} \"$KINDRIC_SANDBOX_DIRECTORY\" \"$@\"\n",
        opencode::user_variables(),
        opencode::shell_word(&program.to_string_lossy()),
        opencode::shell_word(name)
    );
    files::create_private_dir(&folder)
        .and_then(|()| write_changed(&shell, &script))
        .and_then(|()| write_changed(&folder.join("package.json"), PACKAGE))
        .and_then(|()| write_changed(&folder.join("index.js"), &plugin))
        .map_err(|error| Error(format!("cannot write {}: {error}", folder.display())))?;
    opencode::make_executable(&shell)
}

/// A file written again for nothing would have the running service load the plugin again.
fn write_changed(file: &Path, text: &str) -> io::Result<()> {
    if fs::read_to_string(file).is_ok_and(|existing| existing == text) {
        return Ok(());
    }
    files::write_atomic(file, text)
}

/// The configuration that loads the plugin of the account in `dir`, with what the user's own says
/// (`existing`); `None` without a plugin. One of the user's that cannot be read is left as it is:
/// `check` then says that the plugin is missing.
pub(crate) fn config_content(dir: &Path, existing: Option<&OsStr>) -> Option<String> {
    let folder = plugin_dir(dir);
    if !folder.join("index.js").is_file() {
        return None;
    }
    let mut config = match existing.filter(|text| !text.is_empty()) {
        Some(text) => serde_json::from_str::<serde_json::Map<String, Value>>(text.to_str()?).ok()?,
        None => serde_json::Map::new(),
    };
    let plugins = config.entry("plugins").or_insert_with(|| json!([]));
    plugins.as_array_mut()?.push(folder.to_string_lossy().into());
    Some(Value::Object(config).to_string())
}

/// Whether a session of `account` may open in `directory`: yes without a sandbox there; else only
/// once commands can be sandboxed and the service of the account runs the plugin. A service
/// started before kindric had the plugin does not.
pub fn check(paths: &Paths, account: &str, directory: &Path) -> Result<()> {
    if cfg!(windows) {
        return Ok(());
    }
    let Some(sandbox) = sandbox::for_session(paths, account, directory)? else {
        return Ok(());
    };
    sandbox::hook_program(&sandbox.zone)?;
    check_available()?;
    let opencode = opencode::require_opencode()?;
    let route = format!("/api/plugin?location%5Bdirectory%5D={}", percent_encoded(&directory.to_string_lossy()));
    let deadline = Instant::now() + PLUGIN_WAIT;
    loop {
        let mut request = opencode::command(&opencode, &paths.account_dir(account));
        let answer = hide_console(&mut request).args(["api", "get", &route]).stdin(Stdio::null()).output();
        let answer = answer.map_err(|error| Error(format!("{}: {error}", opencode.display())))?;
        let state = plugin_state(&answer.stdout);
        if state.as_deref() == Some("active") {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let state = state.map_or_else(|| "not loaded".to_string(), |state| format!("state: {state}"));
            return fail(format!(
                "the sandbox of the project {} is on and the OpenCode service of {account} does not run it ({state}): no session started. A service started before kindric was updated needs `kindric-accounts run {account} service restart`, which stops its running sessions",
                sandbox.zone
            ));
        }
        std::thread::sleep(PLUGIN_PAUSE);
    }
}

/// The state of the plugin in the list the service gave.
fn plugin_state(list: &[u8]) -> Option<String> {
    let list: Value = serde_json::from_slice(list).ok()?;
    let plugin = list.get("data")?.as_array()?.iter().find(|plugin| plugin.get("id").and_then(Value::as_str) == Some(PLUGIN_ID))?;
    Some(plugin.pointer("/state/status")?.as_str()?.to_owned())
}

/// `text` as the value of a query: every byte but letters, digits and `-._~/` is written `%XX`.
fn percent_encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Whether commands can be sandboxed here: what starts them is there and works.
pub(crate) fn check_available() -> Result<()> {
    let held = Held { writable: Vec::new(), kept: Vec::new() };
    let mut probe = sandboxed(&held, Path::new("/bin/sh"), &["-c".into(), ":".into()])?;
    match probe.output() {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => fail(format!(
            "commands cannot be sandboxed here, {} refuses: {}",
            probe.get_program().to_string_lossy(),
            String::from_utf8_lossy(&output.stderr).trim()
        )),
        Err(error) => fail(format!("commands cannot be sandboxed here, {} does not start: {error}", probe.get_program().to_string_lossy())),
    }
}

/// What the plugin asked for.
pub enum Asked {
    /// The answer to give it.
    Answer(String),
    /// The shell command to become.
    Run(Command),
}

/// `sandbox-shell` with its arguments, run by the plugin with the user's environment.
pub fn asked(paths: &Paths, args: &[OsString]) -> Result<Asked> {
    let [account, directory, rest @ ..] = args else {
        return fail(format!("{SUBCOMMAND} needs an account and a folder: the plugin kindric gives OpenCode runs it"));
    };
    let (Some(account), directory) = (account.to_str(), Path::new(directory)) else {
        return fail("the name of the account is not text");
    };
    let held = sandbox::for_session(paths, account, directory)?.map(|sandbox| Held { writable: sandbox.writable, kept: sandbox.kept });
    if let Some((_, files)) = rest.split_first().filter(|(first, _)| *first == CHECK) {
        let Some(held) = held else {
            return Ok(Asked::Answer("{}".into()));
        };
        let refused = files.iter().find_map(|file| sandbox::refused_file(&directory.join(file), &held, &[]));
        return Ok(Asked::Answer(json!({ "sandbox": sandbox::START_OPENCODE, "refused": refused }).to_string()));
    }
    let shell = std::env::var_os("SHELL").filter(|shell| !shell.is_empty()).map_or_else(|| "/bin/sh".into(), PathBuf::from);
    let Some(mut held) = held else {
        // Turned off since the plugin asked.
        // Console: the one of the session that runs the command.
        let mut command = Command::new(shell);
        command.args(rest);
        return Ok(Asked::Run(command));
    };
    let here = std::env::current_dir().map_err(|error| Error(format!("current directory: {error}")))?;
    held.kept.extend(kept_in(&held.writable, &[directory, &here]));
    sandboxed(&held, &shell, rest).map(Asked::Run)
}

/// What a command may not change: in the writable folders, and in each folder from those of
/// `starts` (the session's, the command's) up to the top of its repository.
fn kept_in(writable: &[PathBuf], starts: &[&Path]) -> Vec<PathBuf> {
    let mut folders = writable.to_vec();
    let mut kept = Vec::new();
    for start in starts {
        let Some((root, dot_git)) = git_root(start) else {
            folders.push(start.to_path_buf());
            continue;
        };
        folders.extend(start.ancestors().take_while(|folder| folder.starts_with(&root)).map(Path::to_path_buf));
        // A worktree: git's configuration and hooks are in the repository it comes from.
        if let Ok(common) = common_git_dir(&root, &dot_git) {
            kept.extend(["config", "hooks"].map(|name| common.join(name)));
        }
    }
    kept.extend(folders.iter().flat_map(|folder| KEPT.map(|name| folder.join(name))));
    kept
}

/// The folders and files of `paths` that exist, as the system names them, each once, the outer
/// ones first: the sandbox goes by real paths, and a later rule wins over an earlier one.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn real(paths: &[PathBuf]) -> std::collections::BTreeSet<PathBuf> {
    paths.iter().filter_map(|path| path.canonicalize().ok()).collect()
}

#[cfg(target_os = "linux")]
fn sandboxed(held: &Held, shell: &Path, args: &[OsString]) -> Result<Command> {
    let Some(bwrap) = ["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"].into_iter().find(|path| Path::new(path).is_file()) else {
        return fail("the sandbox of a project needs bubblewrap for OpenCode: install the bubblewrap package, or turn the sandbox off");
    };
    // Console: Linux only.
    let mut command = Command::new(bwrap);
    command.args(["--ro-bind", "/", "/", "--dev-bind", "/dev", "/dev", "--proc", "/proc"]);
    for folder in real(&held.writable) {
        command.arg("--bind").arg(&folder).arg(&folder);
    }
    for kept in real(&held.kept) {
        command.arg("--ro-bind").arg(&kept).arg(&kept);
    }
    command.arg("--").arg(shell).args(args);
    Ok(command)
}

/// Not tried on a Mac yet.
#[cfg(target_os = "macos")]
fn sandboxed(held: &Held, shell: &Path, args: &[OsString]) -> Result<Command> {
    // Console: macOS only.
    let mut command = Command::new("/usr/bin/sandbox-exec");
    let mut profile = String::from("(version 1)\n(allow default)\n(deny file-write*)\n(allow file-write* (subpath \"/dev\"))\n");
    for (verb, paths) in [("allow", &held.writable), ("deny", &held.kept)] {
        for (index, path) in real(paths).into_iter().enumerate() {
            let name = format!("{verb}{index}");
            profile.push_str(&format!("({verb} file-write* (subpath (param \"{name}\")))\n"));
            let mut value = OsString::from(format!("{name}="));
            value.push(path);
            command.arg("-D").arg(value);
        }
    }
    command.arg("-p").arg(profile).arg(shell).args(args);
    Ok(command)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn sandboxed(_held: &Held, _shell: &Path, _args: &[OsString]) -> Result<Command> {
    fail("the sandbox of a project holds OpenCode under Linux and macOS only: turn it off, or use another agent")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::files::test_dir;

    /// The account `oc`, and the project `api` in `home/api`, its sandbox on.
    fn setup(label: &str) -> (PathBuf, Paths) {
        let root = test_dir::fresh(&format!("opencode-sandbox-{label}")).canonicalize().unwrap();
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        fs::create_dir_all(root.join("home/api/src")).unwrap();
        let zone = root.join("home/.kindric/memory/projets/api");
        fs::create_dir_all(&zone).unwrap();
        fs::write(zone.join("claude.md"), "---\ndirectory: ~/api\n---\n").unwrap();
        sandbox::set(&paths, "api", true).unwrap();
        (root, paths)
    }

    #[test]
    fn the_plugin_is_written_once_and_names_what_it_runs() {
        let (root, paths) = setup("write");
        let dir = root.join("it's oc");
        assert_eq!(config_content(&dir, None), None, "no plugin yet");
        write_plugin_with(&paths, &dir, "oc", Path::new("/opt/kindric accounts")).unwrap();
        let folder = plugin_dir(&dir);
        let shell = fs::read_to_string(folder.join(SHELL_FILE)).unwrap();
        assert!(shell.ends_with("exec '/opt/kindric accounts' sandbox-shell 'oc' \"$KINDRIC_SANDBOX_DIRECTORY\" \"$@\"\n"), "{shell}");
        assert!(shell.contains("unset KINDRIC_USER_XDG_DATA_HOME"), "{shell}");
        let plugin = fs::read_to_string(folder.join("index.js")).unwrap();
        assert!(plugin.contains(&format!("const projects = \"{}\"", paths.projects_dir().display())), "{plugin}");
        assert!(plugin.contains(&format!("id: \"{PLUGIN_ID}\"")) && plugin.contains(&format!("\"{CHECK}\"")), "{plugin}");

        let written = || fs::metadata(folder.join("index.js")).unwrap().modified().unwrap();
        let before = written();
        write_plugin_with(&paths, &dir, "oc", Path::new("/opt/updated")).unwrap();
        assert_eq!(written(), before);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_configuration_adds_the_plugin_to_the_user_s_own() {
        let (root, paths) = setup("content");
        write_plugin_with(&paths, &root, "oc", Path::new("/opt/ka")).unwrap();
        let folder = plugin_dir(&root);
        let content = |existing: &str| config_content(&root, Some(OsStr::new(existing))).map(|text| serde_json::from_str::<Value>(&text).unwrap());
        assert_eq!(content(""), Some(json!({ "plugins": [folder] })));
        assert_eq!(content(r#"{"model":"a/b","plugins":["mine"]}"#), Some(json!({ "model": "a/b", "plugins": ["mine", folder] })));
        assert_eq!(content("// mine\n{}"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_check_says_what_holds_a_folder_and_refuses_a_file_outside() {
        let (root, paths) = setup("check");
        let inside = root.join("home/api/src");
        let check = |directory: &Path, files: &[&str]| {
            let args: Vec<OsString> = ["oc".into(), directory.into(), CHECK.into()].into_iter().chain(files.iter().map(OsString::from)).collect();
            match asked(&paths, &args).unwrap() {
                Asked::Answer(answer) => serde_json::from_str::<Value>(&answer).unwrap(),
                Asked::Run(command) => panic!("{command:?}"),
            }
        };
        assert_eq!(check(&root.join("home"), &["/etc/hosts"]), json!({}), "not in the project");
        let free = check(&inside, &["main.rs", "../README.md"]);
        assert!(free["sandbox"].as_str().is_some_and(|text| text.contains("sandbox is on")) && free["refused"].is_null(), "{free}");
        assert!(check(&inside, &["main.rs", "/etc/hosts"])["refused"].as_str().is_some_and(|reason| reason.contains("/etc/hosts")));
        assert!(check(&inside, &["../.git/hooks/pre-commit"])["refused"].is_string());
        sandbox::set(&paths, "api", false).unwrap();
        assert_eq!(check(&inside, &["/etc/hosts"]), json!({}));
        assert!(matches!(asked(&paths, &["oc".into(), inside.into(), "-c".into(), ":".into()]).unwrap(), Asked::Run(command) if command.get_args().eq(["-c", ":"])), "off: the shell alone");
        assert!(asked(&paths, &["oc".into()]).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_state_of_the_plugin_is_read_in_the_list_of_the_service() {
        assert_eq!(plugin_state(br#"{"data":[{"id":"other","state":{"status":"active"}},{"id":"kindric.sandbox","state":{"status":"failed"}}]}"#).as_deref(), Some("failed"));
        assert_eq!(plugin_state(br#"{"data":[]}"#), None);
        assert_eq!(plugin_state(b"not started"), None);
        assert_eq!(percent_encoded("/w/my api"), "/w/my%20api");
    }

    #[test]
    fn a_command_keeps_the_configurations_up_to_the_repository_and_the_hooks_of_a_worktree() {
        let root = test_dir::fresh("opencode-sandbox-worktree");
        let (main, tree) = (root.join("main/.git"), root.join("tree"));
        fs::create_dir_all(main.join("worktrees/tree")).unwrap();
        fs::create_dir_all(tree.join("a/b")).unwrap();
        fs::write(main.join("worktrees/tree/commondir"), "../..\n").unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}\n", main.join("worktrees/tree").display())).unwrap();
        let kept = kept_in(&[], &[&tree.join("a/b")]);
        assert!(kept.contains(&main.join("worktrees/tree/../../hooks")), "{kept:?}");
        for folder in ["", "a", "a/b"] {
            assert!(kept.contains(&tree.join(folder).join("opencode.json")), "{folder}: {kept:?}");
        }
        assert!(!kept.contains(&root.join("opencode.json")));
        fs::remove_dir_all(root).unwrap();
    }

    /// Runs commands in the sandbox: `cargo test -p kindric-accounts -- --ignored sandboxed_command`.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    #[ignore = "needs bubblewrap and user namespaces, or sandbox-exec"]
    fn a_sandboxed_command_writes_in_the_project_only() {
        check_available().unwrap();
        let root = test_dir::fresh("opencode-sandbox-run").canonicalize().unwrap();
        let project = root.join("project");
        fs::create_dir_all(project.join(".git/hooks")).unwrap();
        fs::create_dir_all(project.join(".opencode")).unwrap();
        let held = Held { writable: vec![project.clone()], kept: kept_in(std::slice::from_ref(&project), &[&project]) };
        let script = "echo in > in.txt; echo out > ../out.txt; echo hook > .git/hooks/h; mv .opencode moved; echo $1 > /dev/null; exit 7";
        let mut command = sandboxed(&held, Path::new("/bin/sh"), &["-c".into(), script.into()]).unwrap();
        let status = command.current_dir(&project).output().unwrap().status;
        assert_eq!(status.code(), Some(7));
        assert!(project.join("in.txt").is_file() && project.join(".opencode").is_dir());
        assert!(!root.join("out.txt").exists() && !project.join(".git/hooks/h").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
