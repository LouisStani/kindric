//! Installing a package of the registry before its review (decision 652): npm or PyPI, at one
//! version, into a folder of its own in kindric's data, with no install script run and nothing
//! newer than a minimum age, the package or any of its dependencies. Nothing of it runs here: what
//! is installed is only read, then reviewed.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use kindric_accounts::Paths;
use kindric_accounts::console::hide_console;
use serde_json::Value;

use crate::away::now;
use crate::changes::iso;
use crate::known_malware::Ecosystem;

/// Written last in the folder of a package, with the minimum age it was installed with: a folder
/// without it is what an interrupted installation left, installed again; one installed with a
/// smaller age than asked now is installed again too.
const DONE: &str = ".kindric-installed";

/// What an installation gave: where, the command a session starts the server with, and every
/// package it holds with its version, the one asked for first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub dir: PathBuf,
    pub command: Vec<String>,
    pub packages: Vec<(String, String)>,
}

fn other(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

/// `@scope/name` → `@scope_name`: a part of a path.
fn folder_name(name: &str, version: &str) -> String {
    format!("{name}@{version}").chars().map(|letter| if letter.is_ascii_alphanumeric() || "-_.@".contains(letter) { letter } else { '_' }).collect()
}

fn registry_dir(paths: &Paths) -> io::Result<PathBuf> {
    paths.kindric_data_dir().map(|data| data.join("registry")).ok_or_else(|| other("kindric has no data folder"))
}

fn packages_dir(paths: &Paths) -> io::Result<PathBuf> {
    registry_dir(paths).map(|registry| registry.join("packages"))
}

/// Where uv keeps the Python of the servers kindric installs (decision 661): kindric's own, so
/// that removing a Python elsewhere does not stop them.
pub fn python_dir(paths: &Paths) -> io::Result<PathBuf> {
    registry_dir(paths).map(|registry| registry.join("python"))
}

/// Installs `name` at `version`, every package of it at least `min_age_days` old. Installed once:
/// the same version asked again, with no larger age, is read from its folder.
pub fn install(paths: &Paths, ecosystem: Ecosystem, name: &str, version: &str, min_age_days: u32) -> io::Result<Installed> {
    let root = packages_dir(paths)?;
    let kind = match ecosystem {
        Ecosystem::Npm => "npm",
        Ecosystem::Pypi => "pypi",
    };
    let dir = root.join(kind).join(folder_name(name, version));
    let caches = root.join("caches");
    let done_with = fs::read_to_string(dir.join(DONE)).ok().and_then(|text| text.trim().parse::<u32>().ok());
    if done_with.is_none_or(|age| age < min_age_days) {
        if dir.exists() {
            fs::remove_dir_all(&dir)?;
        }
        fs::create_dir_all(&dir)?;
        let installed = match ecosystem {
            Ecosystem::Npm => npm_install(&dir, &caches.join("npm"), name, version, min_age_days),
            Ecosystem::Pypi => uv_install(&dir, &caches.join("uv"), &python_dir(paths)?, name, version, min_age_days),
        };
        if let Err(error) = installed {
            let _ = fs::remove_dir_all(&dir);
            return Err(error);
        }
        fs::write(dir.join(DONE), format!("{min_age_days}\n"))?;
    }
    match ecosystem {
        Ecosystem::Npm => npm_installed(&dir, name, version),
        Ecosystem::Pypi => uv_installed(&dir, name, version),
    }
}

/// Runs `program` with `args`; its output when it succeeded, else what it said. A program missing
/// from the machine is named with how to get it.
fn run(program: &str, args: &[&str], dir: &Path, missing: &str) -> io::Result<Output> {
    run_with(program, args, &[], dir, missing)
}

fn run_with(program: &str, args: &[&str], envs: &[(&str, &Path)], dir: &Path, missing: &str) -> io::Result<Output> {
    let output = hide_console(&mut Command::new(program)).args(args).envs(envs.iter().copied()).current_dir(dir).output().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound { other(format!("{program} is needed to add this package: {missing}")) } else { other(format!("{program} did not start: {error}")) }
    })?;
    if output.status.success() { Ok(output) } else { Err(other(failure(program, &String::from_utf8_lossy(&output.stderr)))) }
}

/// What npm or uv said when it refused, in one line: « too recent » said plainly.
fn failure(program: &str, said: &str) -> String {
    if said.contains("with a date before") || said.contains("filtered by `exclude-newer`") {
        return "it, or one of its dependencies, is too recent: kindric only installs what has been published long enough to be looked at".into();
    }
    let line = said.lines().map(str::trim).find(|line| line.contains("error")).or_else(|| said.lines().map(str::trim).find(|line| !line.is_empty())).unwrap_or("no reason given");
    format!("{program} refused: {line}")
}

/// The age goes as `--before <date>`, which every npm reads; `--min-release-age` only exists from
/// npm 11.10, and an older npm would skip it with a warning `--loglevel error` hides.
fn npm_install(dir: &Path, cache: &Path, name: &str, version: &str, min_age_days: u32) -> io::Result<()> {
    let wanted = format!("{name}@{version}");
    let (prefix, cache, before) = (dir.to_string_lossy(), cache.to_string_lossy(), iso(now() - i64::from(min_age_days) * 86_400));
    let args = ["install", &wanted, "--prefix", &prefix, "--cache", &cache, "--ignore-scripts", "--before", &before, "--no-audit", "--no-fund", "--no-update-notifier", "--loglevel", "error"];
    run(NPM, &args, dir, "install Node.js, which brings npm").map(|_| ())
}

#[cfg(not(windows))]
const NPM: &str = "npm";
#[cfg(windows)]
const NPM: &str = "npm.cmd";

/// Every package of `package-lock.json`, the one asked for first, and the file its `bin` names.
fn npm_installed(dir: &Path, name: &str, version: &str) -> io::Result<Installed> {
    let lock: Value = read_json(&dir.join("package-lock.json"))?;
    let package_dir = dir.join("node_modules").join(name);
    let manifest: Value = read_json(&package_dir.join("package.json"))?;
    let start = bin_of(&manifest, name).ok_or_else(|| other(format!("{name} names no program to start in its package.json")))?;
    let start = package_dir.join(start);
    Ok(Installed {
        dir: dir.to_path_buf(),
        command: vec!["node".into(), start.to_string_lossy().into_owned()],
        packages: lock_packages(&lock, name, version),
    })
}

fn read_json(file: &Path) -> io::Result<Value> {
    let text = fs::read_to_string(file).map_err(|error| other(format!("{}: {error}", file.display())))?;
    serde_json::from_str(&text).map_err(|error| other(format!("{}: {error}", file.display())))
}

/// The program `bin` names: the only one, or the one named as the package without its scope.
fn bin_of(manifest: &Value, name: &str) -> Option<String> {
    match manifest.get("bin")? {
        Value::String(path) => Some(path.clone()),
        Value::Object(programs) => {
            let short = name.rsplit('/').next().unwrap_or(name);
            let only = (programs.len() == 1).then(|| programs.values().next()).flatten();
            only.or_else(|| programs.get(short)).and_then(Value::as_str).map(str::to_owned)
        },
        _ => None,
    }
}

/// `packages` of a lock file: `node_modules/a/node_modules/@b/c` is `@b/c`. A dependency installed
/// under another name (`"a": "npm:b@1.0.0"`) is listed under both: the list of malicious packages
/// knows it by its own name, `name` in its entry.
fn lock_packages(lock: &Value, name: &str, version: &str) -> Vec<(String, String)> {
    let mut packages = vec![(name.to_string(), version.to_string())];
    for (path, entry) in lock.get("packages").and_then(Value::as_object).into_iter().flatten() {
        let Some(found) = path.rsplit_once("node_modules/").map(|(_, found)| found) else { continue };
        let Some(found_version) = entry.get("version").and_then(Value::as_str) else { continue };
        let own = entry.get("name").and_then(Value::as_str).filter(|own| *own != found);
        for found in std::iter::once(found).chain(own) {
            if (found, found_version) != (name, version) {
                packages.push((found.to_string(), found_version.to_string()));
            }
        }
    }
    packages
}

/// The environment is made with a Python uv keeps in `python` (downloaded the first time), and its
/// files are compiled as they are installed: running the server writes nothing in what was read.
fn uv_install(dir: &Path, cache: &Path, python: &Path, name: &str, version: &str, min_age_days: u32) -> io::Result<()> {
    let (venv, cache) = (dir.join("venv"), cache.to_string_lossy().into_owned());
    let missing = "install it from https://docs.astral.sh/uv/";
    run_with("uv", &["venv", &venv.to_string_lossy(), "--cache-dir", &cache, "--managed-python", "--quiet"], &[("UV_PYTHON_INSTALL_DIR", python)], dir, missing)?;
    let wanted = format!("{name}=={version}");
    let before = iso(now() - i64::from(min_age_days) * 86_400);
    let python = venv_python(&venv);
    let args = ["pip", "install", &wanted, "--python", &python.to_string_lossy(), "--only-binary", ":all:", "--exclude-newer", &before, "--cache-dir", &cache, "--compile-bytecode", "--quiet"];
    run("uv", &args, dir, missing).map(|_| ())
}

#[cfg(not(windows))]
fn venv_python(venv: &Path) -> PathBuf {
    venv.join("bin").join("python")
}

#[cfg(windows)]
fn venv_python(venv: &Path) -> PathBuf {
    venv.join("Scripts").join("python.exe")
}

#[cfg(not(windows))]
fn venv_program(venv: &Path, program: &str) -> PathBuf {
    venv.join("bin").join(program)
}

#[cfg(windows)]
fn venv_program(venv: &Path, program: &str) -> PathBuf {
    venv.join("Scripts").join(format!("{program}.exe"))
}

/// The packages of the environment as uv lists them, and the program the package asked for
/// declares in its `entry_points.txt`.
fn uv_installed(dir: &Path, name: &str, version: &str) -> io::Result<Installed> {
    let venv = dir.join("venv");
    let python = venv_python(&venv);
    let listed = run("uv", &["pip", "freeze", "--python", &python.to_string_lossy()], dir, "install it from https://docs.astral.sh/uv/")?;
    let packages = freeze_packages(&String::from_utf8_lossy(&listed.stdout), name, version);
    let points = entry_points(&venv, name)?;
    let program = console_script(&points, name).ok_or_else(|| other(format!("{name} names no program to start in its entry_points.txt")))?;
    Ok(Installed { dir: dir.to_path_buf(), command: vec![venv_program(&venv, &program).to_string_lossy().into_owned()], packages })
}

/// `name==version` lines of `uv pip freeze`, the package asked for first.
fn freeze_packages(listed: &str, name: &str, version: &str) -> Vec<(String, String)> {
    let mut packages = vec![(name.to_string(), version.to_string())];
    let asked = pep503(name);
    for (found, found_version) in listed.lines().filter_map(|line| line.trim().split_once("==")) {
        if pep503(found) != asked {
            packages.push((found.to_string(), found_version.to_string()));
        }
    }
    packages
}

pub(crate) fn pep503(name: &str) -> String {
    let mut out = String::new();
    for letter in name.to_lowercase().chars() {
        if "-_.".contains(letter) {
            if !out.ends_with('-') {
                out.push('-');
            }
        } else {
            out.push(letter);
        }
    }
    out
}

/// The `entry_points.txt` of the package `name` in the environment `venv`.
fn entry_points(venv: &Path, name: &str) -> io::Result<String> {
    let asked = pep503(name);
    let mut found = None;
    for library in [venv.join("lib"), venv.join("Lib")] {
        let Ok(versions) = fs::read_dir(&library) else { continue };
        for site in versions.flatten().map(|entry| entry.path().join("site-packages")).chain([library.join("site-packages")]) {
            let Ok(entries) = fs::read_dir(&site) else { continue };
            for entry in entries.flatten() {
                let file_name = entry.file_name().to_string_lossy().into_owned();
                let Some(stem) = file_name.strip_suffix(".dist-info") else { continue };
                let package = stem.rsplit_once('-').map_or(stem, |(package, _)| package);
                if pep503(package) == asked {
                    found = Some(entry.path().join("entry_points.txt"));
                }
            }
        }
    }
    let file = found.ok_or_else(|| other(format!("{name} is not in the environment kindric made")))?;
    fs::read_to_string(&file).map_err(|_| other(format!("{name} names no program to start (no entry_points.txt)")))
}

/// The program of `[console_scripts]`: the only one, or the one named as the package.
fn console_script(points: &str, name: &str) -> Option<String> {
    let mut section = "";
    let mut scripts = Vec::new();
    for line in points.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            section = name;
        } else if section == "console_scripts"
            && let Some((script, _)) = line.split_once('=')
        {
            scripts.push(script.trim().to_string());
        }
    }
    if scripts.len() == 1 {
        return scripts.pop();
    }
    let asked = pep503(name);
    scripts.into_iter().find(|script| pep503(script) == asked)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_program_of_an_npm_package_is_its_only_bin_or_the_one_named_as_it() {
        assert_eq!(bin_of(&json!({ "bin": "dist/main.js" }), "fs-mcp"), Some("dist/main.js".into()));
        assert_eq!(bin_of(&json!({ "bin": { "x": "x.js" } }), "@a/fs-mcp"), Some("x.js".into()));
        assert_eq!(bin_of(&json!({ "bin": { "fs-mcp": "a.js", "other": "b.js" } }), "@a/fs-mcp"), Some("a.js".into()));
        assert_eq!(bin_of(&json!({ "bin": { "one": "a.js", "two": "b.js" } }), "fs-mcp"), None);
        assert_eq!(bin_of(&json!({ "main": "index.js" }), "fs-mcp"), None, "a library is not a program");
    }

    #[test]
    fn every_package_of_the_lock_file_is_listed_with_its_version() {
        let lock = json!({ "packages": {
            "": { "dependencies": { "fs-mcp": "1.2.2" } },
            "node_modules/fs-mcp": { "version": "1.2.2" },
            "node_modules/zod": { "version": "3.25.0" },
            "node_modules/a/node_modules/@scope/b": { "version": "0.1.0" },
            "node_modules/linked": { "link": true },
            "node_modules/harmless": { "name": "evil-pkg", "version": "1.0.0" }
        } });
        let listed = lock_packages(&lock, "fs-mcp", "1.2.2");
        assert_eq!(listed[..3], [("fs-mcp".into(), "1.2.2".into()), ("@scope/b".into(), "0.1.0".into()), ("harmless".into(), "1.0.0".into())]);
        assert!(listed.contains(&("evil-pkg".into(), "1.0.0".into())), "a package installed under another name is listed under its own too: {listed:?}");
        assert_eq!(listed.len(), 5);
    }

    #[test]
    fn the_packages_of_a_python_environment_and_its_program_are_read() {
        let listed = "anyio==4.16.0\nVs_Filesystem.MCP-server==0.1.4\nmcp==1.20.0\n";
        assert_eq!(freeze_packages(listed, "vs-filesystem-mcp-server", "0.1.4"), [("vs-filesystem-mcp-server".into(), "0.1.4".into()), ("anyio".into(), "4.16.0".into()), ("mcp".into(), "1.20.0".into())]);
        assert_eq!(console_script("[console_scripts]\nvs-filesystem-mcp-server = app:main\n", "vs-filesystem-mcp-server"), Some("vs-filesystem-mcp-server".into()));
        let two = "[console_scripts]\nnotes = a:main\nnotes-admin = a:admin\n[gui_scripts]\nnotes-gui = a:gui\n";
        assert_eq!(console_script(two, "Notes"), Some("notes".into()));
        assert_eq!(console_script("[console_scripts]\na = a:main\nb = b:main\n", "notes"), None);
        assert_eq!(console_script("[gui_scripts]\nnotes = a:gui\n", "notes"), None, "a window is not a server");
    }

    #[test]
    fn a_refusal_for_age_is_said_plainly_and_others_in_one_line() {
        let npm = "npm error code ETARGET\nnpm error notarget No matching version found for x@1.0.0 with a date before 12/6/2016.\n";
        assert!(failure("npm", npm).starts_with("it, or one of its dependencies, is too recent"));
        let uv = "hint: `x` was filtered by `exclude-newer` to only include packages uploaded before 2016-01-01";
        assert!(failure("uv", uv).starts_with("it, or one of its dependencies, is too recent"));
        assert_eq!(failure("npm", "npm error code E404\nnpm error 404 Not Found - x\n"), "npm refused: npm error code E404");
        assert_eq!(failure("uv", "\n  × No solution found\n"), "uv refused: × No solution found");
        assert_eq!(failure("uv", ""), "uv refused: no reason given");
    }

    #[test]
    fn a_missing_program_says_how_to_get_it() {
        let error = run("kindric-no-such-program", &[], Path::new("."), "install it from somewhere").unwrap_err().to_string();
        assert_eq!(error, "kindric-no-such-program is needed to add this package: install it from somewhere");
    }

    #[test]
    fn a_folder_is_named_after_the_package_and_its_version() {
        assert_eq!(folder_name("@scope/fs-mcp", "1.2.2"), "@scope_fs-mcp@1.2.2");
        assert_eq!(folder_name("../x", "1"), ".._x@1");
    }

    /// `cargo test -p kindric-core real_packages -- --ignored --nocapture`: installs a real npm
    /// server and a real PyPI server of the registry into a data folder of its own. Nothing of
    /// them runs.
    #[test]
    #[ignore = "downloads two packages with npm and uv"]
    fn real_packages_are_installed_frozen_without_running_them() {
        let root = std::env::temp_dir().join(format!("kindric-install-real-{}", std::process::id()));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        for (ecosystem, name, version) in [(Ecosystem::Npm, "filesystem-mcp", "1.2.2"), (Ecosystem::Pypi, "vs-filesystem-mcp-server", "0.1.4")] {
            let started = std::time::Instant::now();
            let installed = install(&paths, ecosystem, name, version, 14).unwrap();
            println!("{name}: {} packages in {:?}, command {:?}", installed.packages.len(), started.elapsed(), installed.command);
            assert_eq!(installed.packages[0], (name.to_string(), version.to_string()));
            assert!(installed.packages.len() > 10, "its dependencies are listed");
            assert!(Path::new(installed.command.last().unwrap()).is_file(), "{:?}", installed.command);
            if ecosystem == Ecosystem::Pypi {
                let config = fs::read_to_string(installed.dir.join("venv").join("pyvenv.cfg")).unwrap();
                let home = config.lines().find_map(|line| line.strip_prefix("home = ")).unwrap();
                assert!(Path::new(home).starts_with(python_dir(&paths).unwrap()), "kindric's own Python: {home}");
                let files = kindric_accounts::files::files_under(&installed.dir).unwrap();
                assert!(files.iter().any(|file| file.extension().is_some_and(|extension| extension == "pyc")), "compiled as installed");
            }
            assert_eq!(install(&paths, ecosystem, name, version, 7).unwrap(), installed, "installed once, read again");
            let error = install(&paths, ecosystem, name, version, 3650).unwrap_err().to_string();
            assert!(error.starts_with("it, or one of its dependencies, is too recent"), "a larger age is asked again: {error}");
            assert!(!installed.dir.exists(), "a refused installation leaves no folder");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
