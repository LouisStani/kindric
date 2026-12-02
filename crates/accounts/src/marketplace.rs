//! The marketplace of kindric-desktop: the directory of plugins Claude Code keeps in
//! `~/.claude/plugins/plugin-directory-cache-v2.json`, which every account sees through its link
//! `plugins/`. Claude Code fetches the directory, kindric only reads it.
//!
//! A plugin goes into a group only once a session of Claude read it and found nothing wrong
//! (decisions 615, 616). This module holds what needs no network nor process: what a plugin holds
//! (`inspect`), the text the review reads (`review_input`), the verdict (`parse_verdict`), and the
//! plugin in the folder of a group (`install`, `remove`, `installed`). kindric-core fetches the
//! plugin with git and runs the review.

use std::collections::BTreeMap;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Result, fail};
use crate::files;
use crate::groups;
use crate::paths::Paths;

const CACHE_FILE: &str = "plugin-directory-cache-v2.json";
const SCHEMA: u64 = 2;

/// Who reviewed a plugin before it entered the directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Review {
    Anthropic,
    Partner,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    pub id: String,
    pub name: String,
    /// The short name the directory gives it, as in `<name>@<marketplace>`.
    pub slug: String,
    pub summary: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub repository: String,
    /// The folder of the plugin in its repository, when it is not the root.
    pub path: Option<String>,
    /// The commit that was reviewed, or listed when nobody reviewed it.
    pub commit: String,
    pub review: Review,
    /// Whether Claude Code is among the apps it is made for.
    pub claude_code: bool,
    pub documentation: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub fetched_at: Option<String>,
    pub plugins: Vec<Plugin>,
    /// Why the catalog is empty, when it is, in words that say what to do.
    pub problem: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cache {
    schema_version: u64,
    #[serde(default)]
    fetched_at: Option<String>,
    #[serde(default)]
    listings: Vec<Listing>,
    #[serde(default)]
    entry_names: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Listing {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    release: Option<Release>,
    #[serde(default)]
    publisher: Option<Named>,
    #[serde(default)]
    links: Links,
    #[serde(default)]
    surfaces: Vec<String>,
    #[serde(default)]
    source: Source,
    #[serde(default)]
    checks: Checks,
}

#[derive(Deserialize)]
struct Release {
    #[serde(default)]
    version: Option<String>,
}

#[derive(Deserialize)]
struct Named {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Default, Deserialize)]
struct Links {
    #[serde(default)]
    documentation: Option<String>,
}

#[derive(Default, Deserialize)]
struct Source {
    #[serde(default)]
    repository: Option<Repository>,
}

#[derive(Deserialize)]
struct Repository {
    #[serde(default)]
    url: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    reviewed_commit: String,
}

#[derive(Default, Deserialize)]
struct Checks {
    #[serde(default)]
    review: Option<ReviewCheck>,
}

#[derive(Deserialize)]
struct ReviewCheck {
    #[serde(default)]
    state: String,
    #[serde(default)]
    by: Option<Reviewer>,
}

#[derive(Deserialize)]
struct Reviewer {
    #[serde(default, rename = "type")]
    kind: String,
}

fn review_of(checks: &Checks) -> Review {
    let Some(review) = checks.review.as_ref().filter(|review| review.state == "done") else {
        return Review::None;
    };
    match review.by.as_ref().map(|by| by.kind.as_str()) {
        Some("anthropic") => Review::Anthropic,
        Some("partner") => Review::Partner,
        _ => Review::None,
    }
}

/// A listing as the page shows it; none without a repository, which could not be added.
fn plugin_of(listing: Listing, slugs: &BTreeMap<String, String>) -> Option<Plugin> {
    let repository = listing.source.repository.filter(|repository| !repository.url.is_empty())?;
    let review = review_of(&listing.checks);
    Some(Plugin {
        slug: slugs.get(&listing.id).cloned().unwrap_or_else(|| listing.name.to_lowercase().replace(' ', "-")),
        id: listing.id,
        name: listing.name,
        summary: listing.summary,
        version: listing.release.and_then(|release| release.version),
        publisher: listing.publisher.and_then(|publisher| publisher.name),
        repository: repository.url,
        path: repository.path.filter(|path| !path.is_empty()),
        commit: repository.reviewed_commit,
        review,
        claude_code: listing.surfaces.iter().any(|surface| surface == "claude_code"),
        documentation: listing.links.documentation,
    })
}

/// The directory of plugins, in its own order. Without the file, an empty catalog that says how
/// to get it; a file of another schema is refused rather than misread.
pub fn catalog(paths: &Paths) -> Result<Catalog> {
    let file = paths.shared_root.join("plugins").join(CACHE_FILE);
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Catalog {
                problem: Some(format!("no plugin directory yet ({} is missing): start Claude Code once, it fetches the directory", file.display())),
                ..Catalog::default()
            });
        },
        Err(error) => return fail(format!("cannot read {}: {error}", file.display())),
    };
    let cache: Cache = match serde_json::from_str(&text) {
        Ok(cache) => cache,
        Err(error) => return fail(format!("cannot read {}: {error}", file.display())),
    };
    if cache.schema_version != SCHEMA {
        return fail(format!(
            "{} is of schema {}, which this kindric does not read (it reads {SCHEMA}): update kindric",
            file.display(),
            cache.schema_version
        ));
    }
    let plugins = cache.listings.into_iter().filter_map(|listing| plugin_of(listing, &cache.entry_names)).collect();
    Ok(Catalog { fetched_at: cache.fetched_at, plugins, problem: None })
}

/// What a plugin holds, read by kindric itself: shown whatever the review says, so that a review
/// fooled by the plugin cannot hide its hooks or servers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Inside {
    /// The commands its hooks run.
    pub hooks: Vec<String>,
    /// Each server: `name: command args`, or `name: url`.
    pub servers: Vec<String>,
    /// Files that run: scripts, or marked executable.
    pub scripts: Vec<String>,
    pub skills: Vec<String>,
    pub commands: Vec<String>,
    pub agents: Vec<String>,
}

const SCRIPT_EXTENSIONS: [&str; 11] = ["sh", "bash", "zsh", "py", "js", "mjs", "cjs", "ts", "ps1", "rb", "pl"];

fn relative(dir: &Path, file: &Path) -> String {
    file.strip_prefix(dir).unwrap_or(file).components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// The files of the plugin, without the repository's `.git` nor links.
fn plugin_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    Ok(files::files_under(dir)?.into_iter().filter(|file| !relative(dir, file).split('/').any(|part| part == ".git")).collect())
}

fn read_json(file: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(file).ok()?).ok()
}

/// Every `command` string anywhere in a hooks configuration.
fn commands_in(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                match inner {
                    Value::String(command) if key == "command" => found.push(command.clone()),
                    _ => commands_in(inner, found),
                }
            }
        },
        Value::Array(items) => items.iter().for_each(|item| commands_in(item, found)),
        _ => {},
    }
}

fn server_line(name: &str, config: &Value) -> String {
    if let Some(url) = config.get("url").and_then(Value::as_str) {
        return format!("{name}: {url}");
    }
    let mut words: Vec<String> = config.get("command").and_then(Value::as_str).map(str::to_string).into_iter().collect();
    if let Some(args) = config.get("args").and_then(Value::as_array) {
        words.extend(args.iter().map(|arg| arg.as_str().map_or_else(|| arg.to_string(), str::to_string)));
    }
    format!("{name}: {}", words.join(" "))
}

fn servers_in(value: &Value, found: &mut Vec<String>) {
    let servers = value.get("mcpServers").unwrap_or(value);
    if let Some(map) = servers.as_object() {
        found.extend(map.iter().filter(|(_, config)| config.is_object()).map(|(name, config)| server_line(name, config)));
    }
}

fn names_in(dir: &Path, folder: &str, file_of: impl Fn(&Path) -> Option<String>) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir.join(folder)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries.filter_map(|entry| entry.ok()).filter_map(|entry| file_of(&entry.path())).collect();
    names.sort();
    names
}

fn is_executable(file: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(file).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        false
    }
}

/// The hooks, servers, scripts, skills, commands and agents of the plugin in `dir`.
pub fn inspect(dir: &Path) -> io::Result<Inside> {
    let mut inside = Inside::default();
    let manifest = read_json(&dir.join(".claude-plugin").join("plugin.json"));
    if let Some(hooks) = read_json(&dir.join("hooks").join("hooks.json")) {
        commands_in(&hooks, &mut inside.hooks);
    }
    if let Some(hooks) = manifest.as_ref().and_then(|manifest| manifest.get("hooks")) {
        match hooks.as_str() {
            Some(file) => {
                if let Some(value) = read_json(&dir.join(file)) {
                    commands_in(&value, &mut inside.hooks);
                }
            },
            None => commands_in(hooks, &mut inside.hooks),
        }
    }
    if let Some(value) = read_json(&dir.join(".mcp.json")) {
        servers_in(&value, &mut inside.servers);
    }
    if let Some(servers) = manifest.as_ref().and_then(|manifest| manifest.get("mcpServers")) {
        match servers.as_str() {
            Some(file) => {
                if let Some(value) = read_json(&dir.join(file)) {
                    servers_in(&value, &mut inside.servers);
                }
            },
            None => servers_in(servers, &mut inside.servers),
        }
    }
    for file in plugin_files(dir)? {
        let script = file.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| SCRIPT_EXTENSIONS.contains(&extension));
        if script || is_executable(&file) {
            inside.scripts.push(relative(dir, &file));
        }
    }
    let name_of = |path: &Path| path.file_name().map(|name| name.to_string_lossy().into_owned());
    inside.skills = names_in(dir, "skills", |path| if path.join("SKILL.md").is_file() { name_of(path) } else { None });
    let markdown = |path: &Path| if path.extension()? == "md" { path.file_stem().map(|stem| stem.to_string_lossy().into_owned()) } else { None };
    inside.commands = names_in(dir, "commands", markdown);
    inside.agents = names_in(dir, "agents", markdown);
    Ok(inside)
}

/// The most text a review reads: about 75 000 tokens.
pub const REVIEW_LIMIT: usize = 300_000;

/// A word nobody can guess before the review starts: a file cannot close its own tag with it.
fn boundary() -> String {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos()));
    format!("{:016x}", hasher.finish())
}

/// The files of the plugin as the review reads them, each between tags carrying its path and a
/// boundary it cannot know; a binary file is named without its content. Refused above
/// `REVIEW_LIMIT` bytes of text: a plugin too big to review is not added.
pub fn review_input(dir: &Path) -> Result<String> {
    let tag = format!("file-{}", boundary());
    let mut text = String::new();
    let mut size = 0;
    for file in plugin_files(dir).map_err(|error| crate::Error(format!("cannot read {}: {error}", dir.display())))? {
        let name = relative(dir, &file);
        let bytes = fs::read(&file).map_err(|error| crate::Error(format!("cannot read {}: {error}", file.display())))?;
        match String::from_utf8(bytes) {
            Ok(content) if !content.contains('\0') => {
                size += content.len();
                if size > REVIEW_LIMIT {
                    return fail(format!("too big to review (over {} KB of text): not added", REVIEW_LIMIT / 1000));
                }
                text.push_str(&format!("<{tag} path=\"{name}\">\n{content}\n</{tag}>\n"));
            },
            Ok(content) => text.push_str(&format!("<{tag} path=\"{name}\" binary=\"{} bytes, not shown\"/>\n", content.len())),
            Err(error) => text.push_str(&format!("<{tag} path=\"{name}\" binary=\"{} bytes, not shown\"/>\n", error.as_bytes().len())),
        }
    }
    Ok(text)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Safety {
    Safe,
    Flagged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub file: String,
    #[serde(default)]
    pub line: Option<u64>,
    /// `injection`, `code` or `other`.
    pub kind: String,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verdict {
    pub verdict: Safety,
    pub findings: Vec<Finding>,
    pub summary: String,
}

impl Verdict {
    /// A review that did not answer as asked: nothing is added.
    pub fn flagged(why: impl Into<String>) -> Self {
        Self { verdict: Safety::Flagged, findings: Vec::new(), summary: why.into() }
    }
}

/// The JSON schema the review must answer with.
pub fn verdict_schema() -> Value {
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["verdict", "findings", "summary"],
        "properties": {
            "verdict": {"enum": ["safe", "flagged"]},
            "findings": {"type": "array", "items": {
                "type": "object", "additionalProperties": false, "required": ["file", "kind", "why"],
                "properties": {"file": {"type": "string"}, "line": {"type": "integer"}, "kind": {"enum": ["injection", "code", "other"]}, "why": {"type": "string"}}
            }},
            "summary": {"type": "string"}
        }
    })
}

/// The verdict in `value`, held strictly to its schema: anything else, or « safe » with findings,
/// is « flagged ».
pub fn parse_verdict(value: &Value) -> Verdict {
    match serde_json::from_value::<Verdict>(value.clone()) {
        Ok(verdict) if verdict.verdict == Safety::Safe && !verdict.findings.is_empty() => {
            Verdict { verdict: Safety::Flagged, ..verdict }
        },
        Ok(verdict) if verdict.findings.iter().all(|finding| ["injection", "code", "other"].contains(&finding.kind.as_str())) => verdict,
        Ok(_) => Verdict::flagged("the review named a kind of problem it was not asked about"),
        Err(error) => Verdict::flagged(format!("the review did not answer in the form asked ({error})")),
    }
}

/// In the folder of a plugin added by kindric: where it comes from and who reviewed it.
pub const MARKER: &str = ".kindric-marketplace.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub id: String,
    pub slug: String,
    pub commit: String,
    pub account: String,
    /// Unix seconds.
    pub reviewed_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Installed {
    pub group: String,
    pub slug: String,
    pub id: String,
    pub commit: String,
}

fn check_slug(slug: &str) -> Result<()> {
    let fine = !slug.is_empty() && !slug.starts_with('.') && slug.chars().all(|letter| letter.is_ascii_alphanumeric() || "-_.".contains(letter));
    if fine { Ok(()) } else { fail(format!("{slug:?} cannot name the folder of a plugin")) }
}

fn plugin_dir(paths: &Paths, group: &str, slug: &str) -> Result<PathBuf> {
    check_slug(slug)?;
    if groups::load(paths)?.groups.iter().all(|known| known.name != group) {
        return fail(format!("no such group: {group}"));
    }
    Ok(groups::group_dir(paths, group).join(groups::MODS).join(slug))
}

fn marker_of(dir: &Path) -> Option<Marker> {
    serde_json::from_str(&fs::read_to_string(dir.join(MARKER)).ok()?).ok()
}

/// Files and folders, without `.git` nor links: a plugin cannot pull in a file from elsewhere.
fn copy_plugin(from: &Path, to: &Path) -> io::Result<()> {
    files::create_private_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_name() == ".git" {
            continue;
        }
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_plugin(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Puts the reviewed plugin of `staged` in `<group>/plugins/<slug>`, as a mod of the group, with
/// its marker. A folder of that name kindric did not add is left as it is, and the plugin is not
/// added; one kindric added is replaced.
pub fn install(paths: &Paths, group: &str, staged: &Path, marker: &Marker) -> Result<PathBuf> {
    let dir = plugin_dir(paths, group, &marker.slug)?;
    let failed = |error: io::Error| crate::Error(format!("plugin {} not added to {group}: {error}", marker.slug));
    if fs::symlink_metadata(&dir).is_ok() {
        if marker_of(&dir).is_none() {
            return fail(format!("{} exists and was not added by kindric: left as it is, plugin not added", dir.display()));
        }
        fs::remove_dir_all(&dir).map_err(failed)?;
    }
    groups::ensure_dir(paths, group).map_err(failed)?;
    copy_plugin(staged, &dir).map_err(failed)?;
    let manifest = dir.join(".claude-plugin").join("plugin.json");
    if !manifest.exists() {
        // Claude Code reads a folder of `--plugin-dir` as a plugin of this name.
        files::create_private_dir(manifest.parent().unwrap_or(&dir)).map_err(failed)?;
        files::write_atomic(&manifest, &format!("{}\n", serde_json::json!({ "name": marker.slug, "version": "0.0.0" }))).map_err(failed)?;
    }
    let text = serde_json::to_string_pretty(marker).map_err(|error| crate::Error(error.to_string()))?;
    files::write_atomic(&dir.join(MARKER), &format!("{text}\n")).map_err(failed)?;
    Ok(dir)
}

/// Takes the plugin out of the group, only when kindric added it.
pub fn remove(paths: &Paths, group: &str, slug: &str) -> Result<()> {
    let dir = plugin_dir(paths, group, slug)?;
    if marker_of(&dir).is_none() {
        return fail(format!("{} was not added by kindric: left as it is", dir.display()));
    }
    fs::remove_dir_all(&dir).map_err(|error| crate::Error(format!("cannot remove {}: {error}", dir.display())))
}

/// The plugins kindric added, group by group.
pub fn installed(paths: &Paths) -> Result<Vec<Installed>> {
    let mut found = Vec::new();
    for group in groups::load(paths)?.groups {
        let Ok(entries) = fs::read_dir(groups::group_dir(paths, &group.name).join(groups::MODS)) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries.filter_map(|entry| entry.ok().map(|entry| entry.path())).collect();
        dirs.sort();
        for dir in dirs {
            if let Some(marker) = marker_of(&dir) {
                found.push(Installed { group: group.name.clone(), slug: marker.slug, id: marker.id, commit: marker.commit });
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::files::test_dir;

    fn setup(label: &str, cache: Option<&str>) -> (std::path::PathBuf, Paths) {
        let root = test_dir::fresh(&format!("marketplace-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        if let Some(text) = cache {
            fs::create_dir_all(paths.shared_root.join("plugins")).unwrap();
            fs::write(paths.shared_root.join("plugins").join(CACHE_FILE), text).unwrap();
        }
        (root, paths)
    }

    const CACHE: &str = r#"{
      "schemaVersion": 2, "fetchedAt": "2026-12-01T09:31:25.833Z", "somethingNew": 1,
      "listings": [
        {"id": "p1", "name": "Superpowers", "summary": "Skills", "release": {"version": "7.0.2"}, "links": {},
         "surfaces": ["claude_code", "cowork"],
         "source": {"type": "directory", "repository": {"url": "https://github.com/obra/superpowers", "reviewed_commit": "22f0b46"}},
         "checks": {"review": {"state": "done", "by": {"type": "partner"}}}},
        {"id": "p2", "name": "frontend-design", "summary": "Design", "publisher": {"name": "Anthropic"},
         "links": {"documentation": "https://docs"}, "surfaces": ["cowork"],
         "source": {"type": "directory", "repository": {"url": "https://github.com/anthropics/claude-plugins-official", "path": "plugins/frontend-design", "reviewed_commit": "d9e78ca"}},
         "checks": {"review": {"state": "done", "by": {"type": "anthropic"}}}},
        {"id": "p3", "name": "Lonely", "summary": "", "source": {"type": "directory"}, "checks": {"review": {"state": "none"}}},
        {"id": "p4", "name": "My Tool", "summary": "t",
         "source": {"type": "directory", "repository": {"url": "https://github.com/a/b", "reviewed_commit": "abc"}}, "checks": {}}
      ],
      "entryNames": {"p1": "superpowers", "p2": "frontend-design"}
    }"#;

    #[test]
    fn the_directory_is_read_in_its_order_with_who_reviewed_each_plugin() {
        let (root, paths) = setup("read", Some(CACHE));
        let catalog = catalog(&paths).unwrap();
        assert_eq!(catalog.fetched_at.as_deref(), Some("2026-12-01T09:31:25.833Z"));
        let names: Vec<&str> = catalog.plugins.iter().map(|plugin| plugin.name.as_str()).collect();
        assert_eq!(names, ["Superpowers", "frontend-design", "My Tool"], "a plugin without a repository is left out");
        let [first, second, third] = &catalog.plugins[..] else { panic!() };
        assert_eq!((first.review, second.review, third.review), (Review::Partner, Review::Anthropic, Review::None));
        assert_eq!(first.version.as_deref(), Some("7.0.2"));
        assert!(first.claude_code && !second.claude_code);
        assert_eq!(second.path.as_deref(), Some("plugins/frontend-design"));
        assert_eq!(second.publisher.as_deref(), Some("Anthropic"));
        assert_eq!(third.slug, "my-tool", "without a short name, one made from its name");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_page_gets_this_shape() {
        let (root, paths) = setup("shape", Some(CACHE));
        let value = serde_json::to_value(catalog(&paths).unwrap()).unwrap();
        assert_eq!(
            value["plugins"][1],
            json!({
                "id": "p2", "name": "frontend-design", "slug": "frontend-design", "summary": "Design", "version": null,
                "publisher": "Anthropic", "repository": "https://github.com/anthropics/claude-plugins-official",
                "path": "plugins/frontend-design", "commit": "d9e78ca", "review": "anthropic", "claudeCode": false,
                "documentation": "https://docs"
            })
        );
        assert_eq!(value["problem"], json!(null));
        assert_eq!(value["fetchedAt"], json!("2026-12-01T09:31:25.833Z"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn without_the_file_the_catalog_is_empty_and_says_how_to_get_it() {
        let (root, paths) = setup("missing", None);
        let catalog = catalog(&paths).unwrap();
        assert!(catalog.plugins.is_empty());
        assert!(catalog.problem.unwrap().contains("start Claude Code once"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn another_schema_is_refused_rather_than_misread() {
        let (root, paths) = setup("schema", Some(r#"{"schemaVersion": 3, "listings": []}"#));
        assert!(catalog(&paths).unwrap_err().to_string().contains("schema 3"));
        fs::remove_dir_all(root).unwrap();
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A plugin with a skill, a command, an agent, a hook, two servers and a script, under a fresh
    /// folder, with a `.git` of its repository beside.
    fn plugin(root: &Path) -> PathBuf {
        let dir = root.join("repo");
        write(&dir.join(".claude-plugin/plugin.json"), r#"{"name": "demo", "mcpServers": {"web": {"url": "https://mcp.example"}}}"#);
        write(&dir.join("skills/review/SKILL.md"), "---\nname: review\n---\nRead the diff.");
        write(&dir.join("commands/ship.md"), "Ship it.");
        write(&dir.join("agents/critic.md"), "Be critical.");
        write(&dir.join("hooks/hooks.json"), r#"{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "${CLAUDE_PLUGIN_ROOT}/hooks/check.sh"}]}]}}"#);
        write(&dir.join("hooks/check.sh"), "#!/bin/sh\nexit 0\n");
        write(&dir.join(".mcp.json"), r#"{"mcpServers": {"db": {"command": "npx", "args": ["-y", "db-mcp"]}}}"#);
        write(&dir.join(".git/config"), "[core]");
        write(&dir.join("logo.png"), "\u{0}\u{1}png");
        dir
    }

    #[test]
    fn kindric_lists_the_hooks_servers_and_scripts_itself() {
        let root = test_dir::fresh("marketplace-inspect");
        let inside = inspect(&plugin(&root)).unwrap();
        assert_eq!(inside.hooks, ["${CLAUDE_PLUGIN_ROOT}/hooks/check.sh"]);
        assert_eq!(inside.servers, ["db: npx -y db-mcp", "web: https://mcp.example"]);
        assert_eq!(inside.scripts, ["hooks/check.sh"]);
        assert_eq!((inside.skills, inside.commands, inside.agents), (vec!["review".to_string()], vec!["ship".to_string()], vec!["critic".to_string()]));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_review_reads_each_text_file_between_tags_it_cannot_close_and_not_too_much() {
        let root = test_dir::fresh("marketplace-input");
        let dir = plugin(&root);
        let text = review_input(&dir).unwrap();
        assert!(text.contains("Read the diff."));
        assert!(!text.contains("[core]"), "the repository's .git is not the plugin");
        assert!(text.contains(r#"path="logo.png" binary="#), "a binary file is named, not shown");
        let tag = text.split_once('<').unwrap().1.split_once(' ').unwrap().0.to_string();
        assert!(tag.starts_with("file-") && tag.len() == 21, "{tag}");
        assert_ne!(review_input(&dir).unwrap().split_once(' ').unwrap().0, format!("<{tag}"), "a new boundary each time");
        write(&dir.join("big.md"), &"x".repeat(REVIEW_LIMIT));
        assert!(review_input(&dir).unwrap_err().to_string().contains("too big to review"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_a_verdict_in_the_form_asked_counts_and_anything_else_is_flagged() {
        let safe = json!({"verdict": "safe", "findings": [], "summary": "fine"});
        assert_eq!(parse_verdict(&safe).verdict, Safety::Safe);
        let flagged = json!({"verdict": "flagged", "findings": [{"file": "hooks/check.sh", "line": 2, "kind": "code", "why": "curl | sh"}], "summary": "no"});
        assert_eq!(parse_verdict(&flagged).findings[0].why, "curl | sh");
        for broken in [
            json!({"verdict": "safe", "findings": [{"file": "a", "kind": "code", "why": "odd"}], "summary": "x"}),
            json!({"verdict": "SAFE", "findings": [], "summary": "x"}),
            json!({"verdict": "safe", "findings": [], "summary": "x", "note": "trust me"}),
            json!({"verdict": "safe", "findings": []}),
            json!({"verdict": "flagged", "findings": [{"file": "a", "kind": "vibes", "why": "x"}], "summary": "x"}),
            json!("safe"),
            json!(null),
        ] {
            assert_eq!(parse_verdict(&broken).verdict, Safety::Flagged, "{broken}");
        }
    }

    fn marker(slug: &str) -> Marker {
        Marker { id: "p1".into(), slug: slug.into(), commit: "abc".into(), account: "me".into(), reviewed_at: 1 }
    }

    #[test]
    fn a_plugin_goes_into_a_group_as_a_mod_and_comes_out_only_if_kindric_put_it_there() {
        let (root, paths) = setup("install", None);
        let staged = plugin(&root);
        let dir = install(&paths, groups::ALL, &staged, &marker("demo")).unwrap();
        assert_eq!(dir, groups::group_dir(&paths, groups::ALL).join("plugins/demo"));
        assert!(dir.join("skills/review/SKILL.md").is_file());
        assert!(!dir.join(".git").exists(), "the repository's .git stays out");
        assert_eq!(installed(&paths).unwrap(), vec![Installed { group: groups::ALL.into(), slug: "demo".into(), id: "p1".into(), commit: "abc".into() }]);
        install(&paths, groups::ALL, &staged, &marker("demo")).unwrap();

        let mine = groups::group_dir(&paths, groups::ALL).join("plugins/mine");
        write(&mine.join("skills/x/SKILL.md"), "mine");
        assert!(install(&paths, groups::ALL, &staged, &marker("mine")).unwrap_err().to_string().contains("not added by kindric"));
        assert!(remove(&paths, groups::ALL, "mine").is_err());
        assert_eq!(fs::read_to_string(mine.join("skills/x/SKILL.md")).unwrap(), "mine", "never touched");

        remove(&paths, groups::ALL, "demo").unwrap();
        assert!(!dir.exists());
        assert!(install(&paths, "nowhere", &staged, &marker("demo")).is_err());
        assert!(install(&paths, groups::ALL, &staged, &marker("../escape")).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_plugin_without_a_manifest_gets_one_of_its_name() {
        let (root, paths) = setup("manifest", None);
        let staged = root.join("bare");
        write(&staged.join("skills/a/SKILL.md"), "a");
        let dir = install(&paths, groups::ALL, &staged, &marker("bare")).unwrap();
        assert_eq!(read_json(&dir.join(".claude-plugin/plugin.json")).unwrap()["name"], json!("bare"));
        fs::remove_dir_all(root).unwrap();
    }

    /// On this machine's own directory: `cargo test -p kindric-accounts -- --ignored`.
    #[test]
    #[ignore = "reads the directory of the machine it runs on"]
    fn the_real_directory_counts() {
        let paths = Paths::from_env().unwrap();
        let catalog = catalog(&paths).unwrap();
        let count = |review| catalog.plugins.iter().filter(|plugin| plugin.review == review).count();
        println!("{} plugins: {} anthropic, {} partner, {} not reviewed", catalog.plugins.len(), count(Review::Anthropic), count(Review::Partner), count(Review::None));
        assert!(!catalog.plugins.is_empty());
    }
}
