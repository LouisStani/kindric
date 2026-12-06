//! The official MCP Registry (decisions 630, 631): kindric searches it by name and reads what each
//! server asks for, its command or its address. Searching adds nothing to any project.

use std::io;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Map, Value};

const SERVERS: &str = "https://registry.modelcontextprotocol.io/v0/servers";

/// Servers asked for at a time.
const PAGE: &str = "50";

const TIMEOUT: Duration = Duration::from_secs(20);

/// A page of 50 servers is about 100 KB; anything far larger is not the registry.
const BODY_LIMIT: u64 = 8 * 1024 * 1024;

/// The servers of one page of a search, and the cursor of the next page if there is one.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryPage {
    pub servers: Vec<RegistryServer>,
    pub next: Option<String>,
}

/// A server of the registry, as its publisher described it: nothing here was checked by kindric.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryServer {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub version: String,
    pub website: Option<String>,
    pub repository: Option<String>,
    pub namespace: Namespace,
    pub kind: Kind,
    pub remotes: Vec<Remote>,
    pub packages: Vec<Package>,
    pub published_at: Option<String>,
}

/// What the registry checked before letting the name in: a GitHub account for `io.github.<account>/…`,
/// a domain name otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Namespace {
    Github,
    Domain,
}

/// How the server would run: at its address, or from a package; the first that kindric knows,
/// remote before npm before pypi.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Remote,
    Npm,
    Pypi,
    Other,
}

/// A server that runs elsewhere, reached over HTTP.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    /// `streamable-http` or `sse`.
    pub transport: String,
    /// May hold `{name}` parts the user fills from `variables`.
    pub url: String,
    pub headers: Vec<Setting>,
    pub variables: Vec<Setting>,
}

/// A server that runs on the machine, from a package.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    /// `npm`, `pypi`, `oci`, `mcpb`, `nuget`, `cargo`…
    pub registry: String,
    pub identifier: String,
    pub version: Option<String>,
    /// `stdio`, or an HTTP transport the package opens itself.
    pub transport: String,
    pub arguments: Vec<Argument>,
    pub env: Vec<Setting>,
}

/// An environment variable, a header or a part of an address the server asks for.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub name: String,
    pub description: Option<String>,
    pub required: bool,
    pub secret: bool,
    /// The value the publisher gave; may hold `{name}` parts.
    pub value: Option<String>,
}

/// An argument given to the server's program, as it would be written on its command line.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Argument {
    pub text: String,
    /// Whether the text is the publisher's value; false: a `<hint>` the user has to replace.
    pub complete: bool,
    /// Whether the server cannot start without it.
    pub required: bool,
    /// The words it puts on the command line: `--name` and its value, or the value alone.
    #[serde(skip)]
    pub words: Vec<String>,
}

/// The servers whose name holds `query`, latest versions only, without those the registry
/// marks deprecated or deleted. `cursor`: the `next` of the page before.
pub fn search(query: &str, cursor: Option<&str>) -> io::Result<RegistryPage> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(RegistryPage { servers: Vec::new(), next: None });
    }
    let config = ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).user_agent("kindric").build();
    let agent = ureq::Agent::new_with_config(config);
    let mut request = agent.get(SERVERS).query("search", query).query("version", "latest").query("limit", PAGE);
    if let Some(cursor) = cursor {
        request = request.query("cursor", cursor);
    }
    let mut response = request.call().map_err(unreachable)?;
    let body = response.body_mut().with_config().limit(BODY_LIMIT).read_to_string().map_err(unreachable)?;
    let page: Value = serde_json::from_str(&body).map_err(|error| io::Error::other(format!("the MCP Registry sent something that is not JSON ({error}): try again later")))?;
    Ok(page_of(&page))
}

fn unreachable(error: ureq::Error) -> io::Error {
    match error {
        ureq::Error::StatusCode(code) => io::Error::other(format!("the MCP Registry answered {code}: try again later")),
        other => io::Error::other(format!("cannot reach the MCP Registry ({other}): check the connection")),
    }
}

/// A page of the registry's answer; servers without a name or a version are left out.
pub fn page_of(page: &Value) -> RegistryPage {
    let servers = page.get("servers").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    RegistryPage {
        servers: servers.iter().filter(|entry| !withdrawn(entry)).filter_map(server_of).collect(),
        next: page.pointer("/metadata/nextCursor").and_then(Value::as_str).filter(|cursor| !cursor.is_empty()).map(str::to_owned),
    }
}

fn withdrawn(entry: &Value) -> bool {
    let status = entry.pointer("/_meta/io.modelcontextprotocol.registry~1official/status").and_then(Value::as_str);
    matches!(status, Some("deprecated" | "deleted"))
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

pub(crate) fn server_of(entry: &Value) -> Option<RegistryServer> {
    let server = entry.get("server").unwrap_or(entry);
    let name = text(server, "name")?;
    let version = text(server, "version")?;
    let remotes: Vec<Remote> = list(server, "remotes").iter().filter_map(remote_of).collect();
    let packages: Vec<Package> = list(server, "packages").iter().filter_map(package_of).collect();
    Some(RegistryServer {
        namespace: if name.starts_with("io.github.") { Namespace::Github } else { Namespace::Domain },
        kind: kind_of(&remotes, &packages),
        title: text(server, "title"),
        description: text(server, "description").unwrap_or_default(),
        website: text(server, "websiteUrl"),
        repository: server.get("repository").and_then(|repository| text(repository, "url")),
        published_at: entry.pointer("/_meta/io.modelcontextprotocol.registry~1official/publishedAt").and_then(Value::as_str).map(str::to_owned),
        name,
        version,
        remotes,
        packages,
    })
}

fn kind_of(remotes: &[Remote], packages: &[Package]) -> Kind {
    if !remotes.is_empty() {
        return Kind::Remote;
    }
    for (registry, kind) in [("npm", Kind::Npm), ("pypi", Kind::Pypi)] {
        if packages.iter().any(|package| package.registry == registry) {
            return kind;
        }
    }
    Kind::Other
}

fn remote_of(remote: &Value) -> Option<Remote> {
    Some(Remote {
        transport: text(remote, "type")?,
        url: text(remote, "url")?,
        headers: list(remote, "headers").iter().filter_map(setting_of).collect(),
        variables: variables_of(remote.get("variables")),
    })
}

fn package_of(package: &Value) -> Option<Package> {
    Some(Package {
        registry: text(package, "registryType")?,
        identifier: text(package, "identifier")?,
        version: text(package, "version"),
        transport: package.get("transport").and_then(|transport| text(transport, "type")).unwrap_or_else(|| "stdio".to_owned()),
        arguments: list(package, "packageArguments").iter().filter_map(argument_of).collect(),
        env: list(package, "environmentVariables").iter().filter_map(setting_of).collect(),
    })
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn setting_of(setting: &Value) -> Option<Setting> {
    Some(Setting {
        name: text(setting, "name")?,
        description: text(setting, "description"),
        required: flag(setting, "isRequired"),
        secret: flag(setting, "isSecret"),
        value: text(setting, "value").or_else(|| text(setting, "default")),
    })
}

/// `{"api_host": {"description": …, "isRequired": true}}`, in the order of the answer.
fn variables_of(variables: Option<&Value>) -> Vec<Setting> {
    let Some(variables) = variables.and_then(Value::as_object) else {
        return Vec::new();
    };
    variables.iter().map(|(name, variable)| variable_of(name, variable)).collect()
}

fn variable_of(name: &str, variable: &Value) -> Setting {
    let empty = Value::Object(Map::new());
    let variable = if variable.is_object() { variable } else { &empty };
    Setting {
        name: name.to_owned(),
        description: text(variable, "description"),
        required: flag(variable, "isRequired"),
        secret: flag(variable, "isSecret"),
        value: text(variable, "default"),
    }
}

/// `{"type": "positional", "value": "serve"}` → `serve`; `{"type": "named", "name": "--port",
/// "value": "8080"}` → `--port 8080`; without a value, `<hint>` to replace.
fn argument_of(argument: &Value) -> Option<Argument> {
    let value = text(argument, "value").or_else(|| text(argument, "default"));
    let hint = || format!("<{}>", text(argument, "valueHint").or_else(|| text(argument, "name")).unwrap_or_else(|| "value".to_owned()));
    // A value with a `{name}` part is the publisher's template, not a value: still to fill.
    let complete = value.as_deref().is_some_and(|value| !value.contains('{'));
    let value = value.unwrap_or_else(hint);
    let words = match argument.get("type").and_then(Value::as_str) {
        Some("named") => vec![text(argument, "name")?, value],
        _ => vec![value],
    };
    let required = argument.get("isRequired").and_then(Value::as_bool).unwrap_or(false);
    Some(Argument { text: words.join(" "), complete, required, words })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn answer() -> Value {
        json!({
            "servers": [
                {
                    "server": {
                        "name": "ai.example/weather",
                        "title": "Weather",
                        "description": "Forecasts.",
                        "version": "1.3.0",
                        "websiteUrl": "https://example.ai",
                        "remotes": [{
                            "type": "streamable-http",
                            "url": "https://{region}.example.ai/mcp",
                            "headers": [{"name": "Authorization", "description": "Bearer key", "isRequired": true, "isSecret": true}],
                            "variables": {"region": {"description": "Where the data lives", "isRequired": true, "default": "eu"}}
                        }]
                    },
                    "_meta": {"io.modelcontextprotocol.registry/official": {"status": "active", "publishedAt": "2026-11-20T16:05:37Z"}}
                },
                {
                    "server": {
                        "name": "io.github.someone/notes",
                        "description": "Notes.",
                        "version": "0.2.0",
                        "repository": {"url": "https://github.com/someone/notes", "source": "github"},
                        "packages": [
                            {"registryType": "oci", "identifier": "docker.io/someone/notes", "transport": {"type": "stdio"}},
                            {
                                "registryType": "npm",
                                "identifier": "@someone/notes",
                                "version": "0.2.0",
                                "transport": {"type": "stdio"},
                                "packageArguments": [
                                    {"type": "positional", "value": "serve"},
                                    {"type": "named", "name": "--port", "value": "8080"},
                                    {"type": "named", "name": "--root", "valueHint": "folder"},
                                    {"type": "named", "name": "--dir", "value": "{workspace}", "isRequired": true}
                                ],
                                "environmentVariables": [
                                    {"name": "NOTES_KEY", "isRequired": true, "isSecret": true},
                                    {"name": "NOTES_URL", "description": "Override the address"}
                                ]
                            }
                        ]
                    }
                },
                {
                    "server": {"name": "com.example/old", "description": "Old.", "version": "1.0.0", "remotes": [{"type": "sse", "url": "https://old.example.com/sse"}]},
                    "_meta": {"io.modelcontextprotocol.registry/official": {"status": "deprecated"}}
                },
                {"server": {"name": "com.example/image", "description": "Image only.", "version": "2.0.0", "packages": [{"registryType": "oci", "identifier": "ghcr.io/example/image"}]}},
                {"server": {"name": "com.example/broken", "description": "No version."}}
            ],
            "metadata": {"nextCursor": "com.example/image:2.0.0", "count": 5}
        })
    }

    #[test]
    fn a_page_keeps_the_servers_in_use_and_the_cursor_of_the_next_page() {
        let page = page_of(&answer());
        let names: Vec<&str> = page.servers.iter().map(|server| server.name.as_str()).collect();
        assert_eq!(names, ["ai.example/weather", "io.github.someone/notes", "com.example/image"], "deprecated and nameless or versionless servers are left out");
        assert_eq!(page.next.as_deref(), Some("com.example/image:2.0.0"));
        assert_eq!(page_of(&json!({"servers": [], "metadata": {"count": 0}})).next, None);
    }

    #[test]
    fn a_remote_server_keeps_its_address_headers_and_variables() {
        let page = page_of(&answer());
        let weather = &page.servers[0];
        assert_eq!(weather.kind, Kind::Remote);
        assert_eq!(weather.namespace, Namespace::Domain);
        assert_eq!(weather.title.as_deref(), Some("Weather"));
        assert_eq!(weather.published_at.as_deref(), Some("2026-11-20T16:05:37Z"));
        let remote = &weather.remotes[0];
        assert_eq!(remote.url, "https://{region}.example.ai/mcp");
        assert!(remote.headers[0].required && remote.headers[0].secret);
        assert_eq!(remote.variables[0].name, "region");
        assert_eq!(remote.variables[0].value.as_deref(), Some("eu"));
    }

    #[test]
    fn a_package_reads_as_npm_before_oci_with_its_arguments_and_variables() {
        let page = page_of(&answer());
        let notes = &page.servers[1];
        assert_eq!(notes.kind, Kind::Npm, "npm is picked though oci comes first");
        assert_eq!(notes.namespace, Namespace::Github);
        assert_eq!(notes.repository.as_deref(), Some("https://github.com/someone/notes"));
        let npm = &notes.packages[1];
        let arguments: Vec<(&str, bool)> = npm.arguments.iter().map(|argument| (argument.text.as_str(), argument.complete)).collect();
        assert_eq!(arguments, [("serve", true), ("--port 8080", true), ("--root <folder>", false), ("--dir {workspace}", false)], "a value with a part to fill is no value");
        assert_eq!(npm.arguments.iter().map(|argument| argument.required).collect::<Vec<_>>(), [false, false, false, true]);
        assert_eq!(npm.env.iter().filter(|variable| variable.secret).map(|variable| variable.name.as_str()).collect::<Vec<_>>(), ["NOTES_KEY"]);
        assert_eq!(page.servers[2].kind, Kind::Other, "an image alone cannot be added");
    }

    #[test]
    fn an_empty_search_asks_nothing() {
        let page = search("  ", None).expect("no request is made");
        assert!(page.servers.is_empty() && page.next.is_none());
    }

    #[test]
    #[ignore = "asks the real registry"]
    fn the_real_registry_answers_a_search_by_name() {
        let page = search("filesystem", None).expect("the registry answers");
        assert!(!page.servers.is_empty());
        assert!(page.servers.iter().all(|server| server.name.to_lowercase().contains("filesystem")));
    }
}
