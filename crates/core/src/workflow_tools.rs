//! The tool blocks of a workflow, run by kindric itself, without AI (decisions 737, 744): a script,
//! an HTTP call, a page read. Each gives back the fields `workflow::Kind::fields` declares. A command
//! that fails or a status that is not 2xx is an output (`ok` false); Err means the tool could not run.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::launcher::resolve_directory;
use crate::workflow::{Kind, Start};

/// A tool that runs longer than this is stopped.
pub const TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// What a tool's output keeps of a long text: its end, where results and errors are.
pub const TEXT_LIMIT: usize = 100_000;

const HTTP_TIMEOUT: Duration = Duration::from_secs(60);
const BODY_LIMIT: u64 = 10 * 1024 * 1024;

/// Runs a tool block, its texts already filled in by the run.
pub fn run(start: &Start, home: &Path, timeout: Duration) -> Result<Map<String, Value>, String> {
    match &start.kind {
        Kind::Script { command, directory } => run_script(command, &start.environment, &resolve_directory(directory, home)?, timeout),
        Kind::Http { method, url, body } => run_http(method, url, body),
        Kind::Page { url } => read_page(url),
        Kind::Agent { .. } => Err("an agent block runs in a session, not as a tool".to_string()),
    }
}

/// After the script ends, how long its pipes are read: a process that escaped its group and still
/// holds them is not waited for.
const DRAIN: Duration = Duration::from_secs(2);

/// The system's shell running `command`, in a process group of its own so that the whole tree can
/// be stopped.
fn shell(command: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut shell = Command::new("cmd");
        // cmd reads its line as it is: quoting it the way other programs expect breaks `"a b"`.
        shell.arg("/C").raw_arg(command);
        shell
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::process::CommandExt;
        let mut shell = Command::new("sh");
        shell.arg("-c").arg(command).process_group(0);
        shell
    }
}

/// Stops the script and every process it started that is still running.
fn stop_tree(child: &Child) {
    let pid = child.id().to_string();
    // Stopping a tree that has already ended fails harmlessly: nothing is left to stop.
    #[cfg(windows)]
    let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &pid]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    #[cfg(not(windows))]
    let _ = Command::new("kill").args(["-s", "KILL", "--", &format!("-{pid}")]).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

fn run_script(command: &str, environment: &[(String, String)], directory: &Path, timeout: Duration) -> Result<Map<String, Value>, String> {
    let mut child = shell(command)
        .current_dir(directory)
        .envs(environment.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run « {command} » in {}: {error}", directory.display()))?;
    let out = read_in_thread(child.stdout.take());
    let errors = read_in_thread(child.stderr.take());
    let status = wait(&mut child, timeout);
    // What the script left running would hold its pipes, and the block, for ever.
    stop_tree(&child);
    let _ = child.wait();
    let status = status?;
    let mut text = out.recv_timeout(DRAIN).unwrap_or_default();
    let errors = errors.recv_timeout(DRAIN).unwrap_or_default();
    if !errors.is_empty() && !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&errors);
    let Some(status) = status else {
        return Err(format!("« {command} » ran more than {} s and was stopped", timeout.as_secs_f64()));
    };
    let code = status.code().unwrap_or(-1);
    Ok(as_map(json!({ "ok": status.success(), "code": code, "output": tail(&text) })))
}

fn read_in_thread<R: Read + Send + 'static>(pipe: Option<R>) -> mpsc::Receiver<String> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            // A pipe that breaks keeps what was read before.
            let _ = pipe.read_to_end(&mut bytes);
        }
        // Nobody waits any more when the reading took longer than DRAIN.
        let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    receive
}

/// The exit status of the shell, None when it ran out of time.
fn wait(child: &mut Child, timeout: Duration) -> Result<Option<std::process::ExitStatus>, String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().map_err(|error| format!("cannot wait for the script: {error}"))? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder().timeout_global(Some(HTTP_TIMEOUT)).http_status_as_error(false).user_agent("kindric").build();
    ureq::Agent::new_with_config(config)
}

fn run_http(method: &str, url: &str, body: &str) -> Result<Map<String, Value>, String> {
    let agent = agent();
    let sent = match method {
        "GET" => agent.get(url).call(),
        "DELETE" => agent.delete(url).call(),
        "POST" => agent.post(url).send(body),
        "PUT" => agent.put(url).send(body),
        "PATCH" => agent.patch(url).send(body),
        other => return Err(format!("the method « {other} » is not one of GET, POST, PUT, PATCH, DELETE")),
    };
    let mut response = sent.map_err(|error| format!("cannot reach {url}: {error}"))?;
    let status = response.status().as_u16();
    let text = response.body_mut().with_config().limit(BODY_LIMIT).read_to_string().map_err(|error| format!("cannot read the answer of {url}: {error}"))?;
    Ok(as_map(json!({ "ok": (200..300).contains(&status), "status": status, "body": tail(&text) })))
}

fn read_page(url: &str) -> Result<Map<String, Value>, String> {
    let mut response = agent().get(url).call().map_err(|error| format!("cannot reach {url}: {error}"))?;
    let ok = response.status().is_success();
    let html = response.body_mut().with_config().limit(BODY_LIMIT).read_to_string().map_err(|error| format!("cannot read {url}: {error}"))?;
    Ok(as_map(json!({ "ok": ok, "text": tail(&text_of_html(&html)) })))
}

/// The words of an HTML page: scripts, styles and tags left out, a few entities read, spaces joined.
pub fn text_of_html(html: &str) -> String {
    // ASCII lowering keeps every byte where it was: positions found in `lower` hold in `html`.
    let lower = html.to_ascii_lowercase();
    let mut text = String::new();
    let mut at = 0;
    while let Some(found) = lower[at..].find('<') {
        let open = at + found;
        text.push_str(&html[at..open]);
        let after = &lower[open..];
        let starts_tag = after[1..].chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!');
        if !starts_tag {
            // « a < b » is text.
            text.push('<');
            at = open + 1;
            continue;
        }
        text.push(' ');
        let skip_to = if after.starts_with("<!--") {
            "-->"
        } else if after.starts_with("<script") {
            "</script>"
        } else if after.starts_with("<style") {
            "</style>"
        } else {
            ">"
        };
        at = match after.find(skip_to) {
            Some(end) => open + end + skip_to.len(),
            None => html.len(),
        };
    }
    text.push_str(&html[at..]);
    let text = text.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The last TEXT_LIMIT bytes of a text, cut on a character.
fn tail(text: &str) -> String {
    if text.len() <= TEXT_LIMIT {
        return text.to_string();
    }
    let mut start = text.len() - TEXT_LIMIT;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}

fn as_map(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{FieldKind, check_output};
    use std::io::Write;
    use std::net::TcpListener;

    fn fields_fit(kind: &Kind, output: &Map<String, Value>) {
        check_output(&kind.fields(), output).unwrap();
        assert!(kind.fields().iter().any(|field| field.kind == FieldKind::YesNo));
    }

    fn start(kind: Kind) -> Start {
        Start { block: "tool".into(), kind, environment: Vec::new() }
    }

    #[cfg(unix)]
    #[test]
    fn a_script_gives_its_code_and_what_it_wrote() {
        let home = std::env::temp_dir();
        let kind = Kind::Script { command: "echo out; echo err >&2; exit 3".into(), directory: home.display().to_string() };
        let output = run(&start(kind.clone()), &home, TIMEOUT).unwrap();
        assert_eq!(Value::Object(output.clone()), json!({ "ok": false, "code": 3, "output": "out\nerr\n" }));
        fields_fit(&kind, &output);
    }

    #[cfg(unix)]
    #[test]
    fn a_script_reads_the_other_blocks_from_its_environment_and_runs_none_of_it() {
        let home = std::env::temp_dir();
        let kind = Kind::Script { command: "printf '%s' \"$KINDRIC_JUDGE_VERDICT\"".into(), directory: home.display().to_string() };
        let mut start = start(kind);
        start.environment = vec![("KINDRIC_JUDGE_VERDICT".into(), "ok; touch /tmp/kindric-injected $(id)".into())];
        let output = run(&start, &home, TIMEOUT).unwrap();
        assert_eq!(output["output"], "ok; touch /tmp/kindric-injected $(id)");
    }

    #[test]
    fn a_page_keeps_its_text_and_leaves_out_comments() {
        assert_eq!(text_of_html("<p>a < b</p><!-- <p>hidden</p> --><SCRIPT>x</SCRIPT>é<br/>c"), "a < b é c");
    }

    #[test]
    fn a_large_page_is_read_in_linear_time() {
        let page = "<p>word</p>".repeat(200_000);
        let started = Instant::now();
        assert_eq!(text_of_html(&page).len(), "word ".len() * 200_000 - 1);
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[cfg(unix)]
    #[test]
    fn a_script_that_runs_too_long_is_stopped() {
        let started = Instant::now();
        let error = run_script("sleep 5", &[], &std::env::temp_dir(), Duration::from_millis(200)).unwrap_err();
        assert!(error.contains("was stopped"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[cfg(unix)]
    #[test]
    fn a_child_left_running_does_not_hold_the_block() {
        let started = Instant::now();
        let output = run_script("sleep 5 & echo ok", &[], &std::env::temp_dir(), TIMEOUT).unwrap();
        assert_eq!(output["output"], "ok\n");
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    }

    #[cfg(unix)]
    #[test]
    fn a_script_out_of_time_is_stopped_with_its_children() {
        let started = Instant::now();
        let error = run_script("sleep 5; echo late", &[], &std::env::temp_dir(), Duration::from_millis(200)).unwrap_err();
        assert!(error.contains("was stopped"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    }

    #[test]
    fn a_script_in_a_missing_folder_cannot_run() {
        let home = std::env::temp_dir();
        let kind = Kind::Script { command: "true".into(), directory: "/no/such/kindric/folder".into() };
        assert!(run(&start(kind.clone()), &home, TIMEOUT).unwrap_err().starts_with("no such directory"));
    }

    /// A server that answers one request with `answer` and gives back what it received.
    fn serve_once(answer: &'static str) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
            let mut received = Vec::new();
            let mut buffer = [0u8; 4096];
            while let Ok(read) = stream.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                received.extend_from_slice(&buffer[..read]);
            }
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&received).into_owned()
        });
        (url, server)
    }

    #[test]
    fn an_http_call_gives_its_status_and_body_even_when_not_2xx() {
        let (url, server) = serve_once("HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnope");
        let kind = Kind::Http { method: "POST".into(), url, body: "{\"a\":1}".into() };
        let output = run(&start(kind.clone()), &std::env::temp_dir(), TIMEOUT).unwrap();
        assert_eq!(Value::Object(output.clone()), json!({ "ok": false, "status": 404, "body": "nope" }));
        fields_fit(&kind, &output);
        let received = server.join().unwrap();
        assert!(received.starts_with("POST / "), "{received}");
        assert!(received.ends_with("{\"a\":1}"), "{received}");
    }

    #[test]
    fn a_page_gives_its_words() {
        let page = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 74\r\nConnection: close\r\n\r\n<html><style>p{}</style><p>Hello &amp; <b>welcome</b></p><script>x</script>";
        let (url, server) = serve_once(page);
        let kind = Kind::Page { url };
        let output = run(&start(kind.clone()), &std::env::temp_dir(), TIMEOUT).unwrap();
        assert_eq!(Value::Object(output.clone()), json!({ "ok": true, "text": "Hello & welcome" }));
        fields_fit(&kind, &output);
        server.join().unwrap();
    }

    #[test]
    fn a_long_text_keeps_its_end() {
        let long = format!("{}é{}", "a".repeat(TEXT_LIMIT), "end");
        let kept = tail(&long);
        assert!(kept.starts_with('…') && kept.ends_with("éend"));
        assert!(kept.len() <= TEXT_LIMIT + '…'.len_utf8());
    }
}
