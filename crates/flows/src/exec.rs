//! What a command and an API request do (a condition is `engine::holds`). Nothing here fails a run: what goes wrong
//! becomes what the node gives (an exit code of -1, a status of 0, and the reason as the output
//! or the body), for a condition after it to test.
//!
//! Field values reach a command through environment variables, never as text of the command: a
//! value is data, whatever it holds. Secrets are read from the keychain by name, `{secret.name}`.
//! A field the node needs is in its variable too, `KINDRIC_<NAME>`, cited in the text or not.

use std::collections::BTreeMap;
use std::io::{self, Read};
use std::process::Command;
use std::time::Duration;

use crate::blueprint::{API_GIVES, COMMAND_GIVES, Kind, Method, Need, Node, SECRET_PREFIX};

/// The most of a command's output or a response's body a node gives, in bytes.
pub const OUTPUT_LIMIT: usize = 64 * 1024;
/// How long a request may take, answer included.
pub const API_TIMEOUT: Duration = Duration::from_secs(300);
/// Prefix of the environment variables that carry values to a command.
const ENV_PREFIX: &str = "KINDRIC_";

/// The keychain entry of the workflow secret `name`, under kindric's service.
pub fn secret_key(name: &str) -> String {
    format!("flow/{name}")
}

/// Reads a secret by name: `None` when there is none of this name.
pub type Secrets<'a> = &'a dyn Fn(&str) -> io::Result<Option<String>>;

/// Replaces each `{name}` of `text` by what `value` gives for it; other braces stay as they are.
fn replace(
    text: &str,
    mut value: impl FnMut(&str, usize) -> Result<String, String>,
) -> Result<String, String> {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let name = after
            .find('}')
            .map(|close| &after[..close])
            .filter(|name| is_name(name));
        filled.push_str(&rest[..open]);
        match name {
            Some(name) => {
                let at = text.len() - rest.len() + open;
                filled.push_str(&value(name, at)?);
                rest = &after[name.len() + 1..];
            }
            None => {
                filled.push('{');
                rest = after;
            }
        }
    }
    filled.push_str(rest);
    Ok(filled)
}

/// The same names as `blueprint::placeholders`.
fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
}

/// The value of a field, or of a secret; a field no node gave is empty.
fn lookup(
    name: &str,
    fields: &BTreeMap<String, String>,
    secrets: Secrets,
) -> Result<String, String> {
    match name.strip_prefix(SECRET_PREFIX) {
        Some(secret) => match secrets(secret) {
            Ok(Some(value)) => Ok(value),
            Ok(None) => Err(format!(
                "No secret « {secret} » in the keychain: add it in kindric's workflow settings."
            )),
            Err(error) => Err(format!(
                "The secret « {secret} » could not be read: {error}"
            )),
        },
        None => Ok(fields.get(name).cloned().unwrap_or_default()),
    }
}

/// `text` with its fields and secrets in place.
pub fn fill(
    text: &str,
    fields: &BTreeMap<String, String>,
    secrets: Secrets,
) -> Result<String, String> {
    replace(text, |name, _| lookup(name, fields, secrets))
}

/// The environment variable that carries `name` to a command.
pub(crate) fn env_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{ENV_PREFIX}{name}")
}

/// How a command reads the variable `var`.
fn reference(var: &str) -> String {
    if cfg!(windows) {
        format!("$env:{var}")
    } else {
        format!("\"${{{var}}}\"")
    }
}

/// The command of a Command node, to run in `dir`: its text goes to the shell (`sh` on Linux and
/// macOS, PowerShell on Windows) with each `{name}` turned into a variable holding the value. Each
/// field the node needs is in its variable too, `KINDRIC_<NAME>`, cited in the text or not.
pub fn command(
    text: &str,
    needs: &[Need],
    fields: &BTreeMap<String, String>,
    secrets: Secrets,
    dir: &std::path::Path,
) -> Result<Command, String> {
    let mut env: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut add = |name: &str| -> Result<String, String> {
        let var = env_name(name);
        let value = lookup(name, fields, secrets)?;
        match env.get(&var) {
            Some((other, known)) if other != name && *known != value => {
                return Err(format!(
                    "« {other} » and « {name} » are both given to the command as {var}: rename one of them."
                ));
            }
            _ => {}
        }
        env.insert(var.clone(), (name.to_owned(), value));
        Ok(var)
    };
    let script = replace(text, |name, _| Ok(reference(&add(name)?)))?;
    for need in needs {
        add(&need.name)?;
    }
    let mut command = if cfg!(windows) {
        let mut command = Command::new("powershell");
        command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
        command
    } else {
        let mut command = Command::new("sh");
        command.args(["-c", &script]);
        command
    };
    command
        .current_dir(dir)
        .envs(env.into_iter().map(|(var, (_, value))| (var, value)))
        .stdin(std::process::Stdio::null());
    hide_console(&mut command);
    Ok(command)
}

/// What a command gives once it ended: its exit code (-1 when it was killed) and its output, the
/// end of it when it is long.
pub fn command_gives(code: Option<i32>, stdout: &[u8], stderr: &[u8]) -> BTreeMap<String, String> {
    let mut output = String::from_utf8_lossy(stdout).into_owned();
    let stderr = String::from_utf8_lossy(stderr);
    if !stderr.trim().is_empty() {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&stderr);
    }
    gives(
        &COMMAND_GIVES,
        &code.unwrap_or(-1).to_string(),
        tail(&output),
    )
}

fn gives(names: &[&str; 2], first: &str, second: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        (names[0].to_owned(), first.to_owned()),
        (names[1].to_owned(), second.to_owned()),
    ])
}

/// The last `OUTPUT_LIMIT` bytes of `text`, cut at a character.
fn tail(text: &str) -> &str {
    let mut start = text.len().saturating_sub(OUTPUT_LIMIT);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// What a node gives when it could not run at all, `why` in place of its output.
pub fn could_not_run(node: &Node, why: &str) -> BTreeMap<String, String> {
    match node.kind {
        Kind::Command { .. } => gives(&COMMAND_GIVES, "-1", why),
        Kind::Api { .. } => gives(&API_GIVES, "0", why),
        Kind::Git { .. } => crate::git::could_not_run(why),
        _ => BTreeMap::new(),
    }
}

/// An API request ready to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// The request of an Api node. A value goes into the query of the URL percent-encoded, and into a
/// JSON body as JSON string content.
pub fn request(
    node: &Node,
    fields: &BTreeMap<String, String>,
    secrets: Secrets,
) -> Result<Option<Request>, String> {
    let Kind::Api {
        method,
        url,
        headers,
        body,
    } = &node.kind
    else {
        return Ok(None);
    };
    let query = url.find('?');
    let url = replace(url, |name, at| {
        let value = lookup(name, fields, secrets)?;
        Ok(if query.is_some_and(|query| at > query) {
            percent_encode(&value)
        } else {
            value
        })
    })?;
    let json = body.trim_start().starts_with(['{', '[']);
    let body = replace(body, |name, _| {
        let value = lookup(name, fields, secrets)?;
        Ok(if json { json_content(&value) } else { value })
    })?;
    let headers = headers
        .iter()
        .map(|header| Ok((header.name.clone(), fill(&header.value, fields, secrets)?)))
        .collect::<Result<_, String>>()?;
    Ok(Some(Request {
        method: *method,
        url,
        headers,
        body,
    }))
}

fn percent_encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// `value` as it goes between the quotes of a JSON string.
fn json_content(value: &str) -> String {
    let quoted = serde_json::Value::String(value.to_owned()).to_string();
    quoted[1..quoted.len() - 1].to_owned()
}

/// Sends `request` and gives the status and the body of the answer, whatever the status; a request
/// that got no answer gives a status of 0 and the reason.
pub fn send(request: &Request) -> BTreeMap<String, String> {
    let method = match request.method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Put => "PUT",
        Method::Patch => "PATCH",
        Method::Delete => "DELETE",
    };
    let mut builder = ureq::http::Request::builder()
        .method(method)
        .uri(&request.url);
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    let built = match builder.body(request.body.clone()) {
        Ok(built) => built,
        Err(error) => {
            return gives(
                &API_GIVES,
                "0",
                &format!("The request is not valid: {error}"),
            );
        }
    };
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(API_TIMEOUT))
        .http_status_as_error(false)
        .user_agent("kindric")
        .build();
    let agent = ureq::Agent::new_with_config(config);
    match agent.run(built) {
        Ok(mut response) => {
            let status = response.status().as_u16().to_string();
            let mut bytes = Vec::new();
            let read = response
                .body_mut()
                .as_reader()
                .take(OUTPUT_LIMIT as u64)
                .read_to_end(&mut bytes);
            let body = match read {
                Ok(_) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(error) => format!("The answer could not be read: {error}"),
            };
            gives(&API_GIVES, &status, &body)
        }
        Err(error) => gives(
            &API_GIVES,
            "0",
            &format!("No answer from {}: {error}", request.url),
        ),
    }
}

/// A program started by the service, which has no window, would open a console window of its
/// own on Windows.
#[cfg(windows)]
pub(crate) fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub(crate) fn hide_console(_command: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::{Header, Node};
    use std::io::Write;

    #[test]
    fn a_secret_is_kept_under_its_name_among_the_workflows() {
        assert_eq!(secret_key("github"), "flow/github");
    }
    use std::net::TcpListener;

    fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    fn vault(name: &str) -> io::Result<Option<String>> {
        Ok((name == "token").then(|| "s3cret".to_owned()))
    }

    fn api(method: Method, url: &str, body: &str) -> Node {
        Node {
            id: "api".into(),
            title: "api".into(),
            kind: Kind::Api {
                method,
                url: url.into(),
                headers: vec![Header {
                    name: "Authorization".into(),
                    value: "Bearer {secret.token}".into(),
                }],
                body: body.into(),
            },
            needs: Vec::new(),
            x: 0.0,
            y: 0.0,
        }
    }

    #[test]
    fn fill_puts_fields_and_secrets_and_leaves_other_braces() {
        let values = fields(&[("a", "1")]);
        assert_eq!(
            fill(r#"{"x": "{a}{b}"} {secret.token} {A}"#, &values, &vault),
            Ok(r#"{"x": "1"} s3cret {A}"#.into())
        );
        let missing = fill("{secret.other}", &values, &vault).expect_err("no such secret");
        assert!(missing.contains("« other »"), "{missing}");
    }

    #[test]
    fn a_value_reaches_a_command_as_data() {
        let values = fields(&[("title", "x\"; echo pwned; \"$(id)")]);
        let command = command(
            "echo {title}",
            &[],
            &values,
            &vault,
            std::path::Path::new("."),
        )
        .expect("command");
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(!args.iter().any(|arg| arg.contains("pwned")), "{args:?}");
        let env: Vec<_> = command
            .get_envs()
            .map(|(k, v)| (k.to_owned(), v.map(|v| v.to_owned())))
            .collect();
        assert_eq!(
            env,
            vec![(
                "KINDRIC_TITLE".into(),
                Some("x\"; echo pwned; \"$(id)".into())
            )]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_command_runs_in_its_folder_and_gives_its_code_and_output() {
        let dir = std::env::temp_dir();
        let values = fields(&[("title", "a; echo b")]);
        let mut command = command(
            "echo {title}; echo {secret.token} >&2; pwd; exit 3",
            &[],
            &values,
            &vault,
            &dir,
        )
        .expect("command");
        let output = command.output().expect("runs");
        let gives = command_gives(output.status.code(), &output.stdout, &output.stderr);
        assert_eq!(gives["exit_code"], "3");
        let dir = dir.canonicalize().expect("dir");
        assert_eq!(
            gives["output"],
            format!("a; echo b\n{}\ns3cret\n", dir.display())
        );
    }

    #[test]
    fn a_needed_field_reaches_the_command_cited_or_not() {
        let values = fields(&[("review_verdict", "ok"), ("title", "t")]);
        let needs = [Need {
            name: "review_verdict".into(),
            optional: true,
        }];
        let command = command(
            "echo $KINDRIC_REVIEW_VERDICT {title}",
            &needs,
            &values,
            &vault,
            std::path::Path::new("."),
        )
        .expect("command");
        let env: BTreeMap<_, _> = command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert_eq!(env["KINDRIC_REVIEW_VERDICT"].as_deref(), Some("ok"));
        assert_eq!(env["KINDRIC_TITLE"].as_deref(), Some("t"));
    }

    #[test]
    fn two_names_on_one_variable_are_refused() {
        // The field « secret_token » and the secret « token » would both be KINDRIC_SECRET_TOKEN.
        let values = fields(&[("secret_token", "1")]);
        let refused = command(
            "{secret_token} {secret.token}",
            &[],
            &values,
            &|_| Ok(Some("2".into())),
            std::path::Path::new("."),
        );
        assert!(refused.is_err());
    }

    #[test]
    fn a_long_output_keeps_its_end() {
        let long = "é".repeat(OUTPUT_LIMIT);
        let gives = command_gives(None, long.as_bytes(), b"");
        assert_eq!(gives["exit_code"], "-1");
        assert!(gives["output"].len() <= OUTPUT_LIMIT && gives["output"].ends_with('é'));
    }

    #[test]
    fn a_request_encodes_values_in_the_query_and_in_json() {
        let values = fields(&[
            ("base", "http://h/a b"),
            ("q", "a b&c"),
            ("text", "say \"hi\"\n"),
        ]);
        let node = api(Method::Post, "{base}/x?q={q}", r#"{"text": "{text}"}"#);
        let request = request(&node, &values, &vault)
            .expect("filled")
            .expect("api");
        assert_eq!(request.url, "http://h/a b/x?q=a%20b%26c");
        assert_eq!(request.body, r#"{"text": "say \"hi\"\n"}"#);
        assert_eq!(
            request.headers,
            vec![("Authorization".into(), "Bearer s3cret".into())]
        );
    }

    #[test]
    fn a_request_gives_any_status_and_its_body() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
        let url = format!("http://{}/issues", listener.local_addr().expect("addr"));
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut seen = Vec::new();
            let mut buffer = [0u8; 4096];
            while !String::from_utf8_lossy(&seen).contains("\r\n\r\nping") {
                let read = stream.read(&mut buffer).expect("read");
                if read == 0 {
                    break;
                }
                seen.extend_from_slice(&buffer[..read]);
            }
            stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\ngone",
                )
                .expect("write");
            String::from_utf8_lossy(&seen).into_owned()
        });
        let request = request(&api(Method::Put, &url, "ping"), &BTreeMap::new(), &vault)
            .expect("filled")
            .expect("api");
        let gives = send(&request);
        assert_eq!(
            (gives["status"].as_str(), gives["body"].as_str()),
            ("404", "gone")
        );
        let seen = server.join().expect("server");
        assert!(seen.starts_with("PUT /issues "), "{seen}");
        assert!(
            seen.to_ascii_lowercase()
                .contains("authorization: bearer s3cret"),
            "{seen}"
        );
    }

    #[test]
    fn a_request_with_no_answer_gives_status_0_and_why() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
        let url = format!("http://{}/", listener.local_addr().expect("addr"));
        drop(listener);
        let gives = send(&Request {
            method: Method::Get,
            url,
            headers: Vec::new(),
            body: String::new(),
        });
        assert_eq!(gives["status"], "0");
        assert!(
            gives["body"].starts_with("No answer from"),
            "{}",
            gives["body"]
        );
    }
}
