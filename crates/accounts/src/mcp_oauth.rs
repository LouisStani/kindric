//! Signing in to an MCP server that wants an account, as the MCP specification asks of a client
//! (authorization, 2025-06-18): kindric reads where to sign in (RFC 9728, then RFC 8414 or OpenID
//! discovery), says who it is with its public document (OAuth Client ID Metadata Document) or else
//! registers itself as a client (RFC 7591), opens the sign-in page in the browser with
//! PKCE (S256) and a `state`, takes the code back on this machine (`http://127.0.0.1:<port>`,
//! RFC 8252), and trades it for tokens bound to the server (`resource`, RFC 8707). The tokens are
//! kept by `secrets`, never in kindric's files; `Grant::fresh` renews the access token.

use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::mcp_http::{ANSWER_LIMIT, SignInNeeded};

/// The path the browser comes back to with the code.
const CALLBACK: &str = "/callback";

/// The public document that says who kindric is, and its client id where a server accepts such
/// documents: `docs/oauth-client.json`, published by GitHub Pages.
pub const CLIENT_DOCUMENT: &str = "https://lystriq.github.io/kindric/oauth-client.json";

/// An access token this close to its end is renewed before use.
const RENEW_BEFORE: i64 = 60;

fn other(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

/// Where and how to sign in to one MCP server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovery {
    /// The server the tokens are for: its address, as its metadata names it.
    pub resource: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    /// Where a client registers itself; none when the server does not let it.
    pub registration_endpoint: Option<String>,
    /// Whether the address of a public document can be the client id.
    pub takes_documents: bool,
    /// What to ask for: the `scope` of `WWW-Authenticate`, else every scope the server lists.
    pub scope: Option<String>,
}

/// What kindric keeps after signing in to a server: enough to renew its access token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    pub token_endpoint: String,
    pub resource: String,
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// When the access token ends, in seconds since 1970; none when the server did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
}

fn agent(timeout: Duration) -> ureq::Agent {
    // No redirect: an answer that sends kindric elsewhere is not followed.
    let config = ureq::Agent::config_builder().timeout_global(Some(timeout)).http_status_as_error(false).max_redirects(0).user_agent("kindric").build();
    ureq::Agent::new_with_config(config)
}

/// Whether kindric may send what signing in needs to `url`: https, or plain http on this machine
/// only.
fn safe_address(url: &Url) -> bool {
    match url.scheme() {
        "https" => true,
        "http" => matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")),
        _ => false,
    }
}

fn parse_address(text: &str, what: &str) -> io::Result<Url> {
    let url = Url::parse(text).map_err(|error| other(format!("the {what} {text} is not an address ({error})")))?;
    if !safe_address(&url) {
        return Err(other(format!("the {what} {text} is not https: kindric does not sign in over it")));
    }
    Ok(url)
}

/// The body of `response` read as JSON; `what` names it in the errors.
fn json_of(mut response: ureq::http::Response<ureq::Body>, what: &str) -> io::Result<Value> {
    let status = response.status().as_u16();
    let body = response.body_mut().with_config().limit(ANSWER_LIMIT).read_to_string().map_err(|error| other(format!("{what} could not be read: {error}")))?;
    let value = serde_json::from_str::<Value>(&body);
    if !(200..300).contains(&status) {
        let why = value.as_ref().ok().and_then(|value| value.get("error_description").or_else(|| value.get("error"))).and_then(Value::as_str).unwrap_or("no reason given");
        return Err(other(format!("{what}: refused with {status}: {why}")));
    }
    value.map_err(|_| other(format!("{what} is not JSON (status {status})")))
}

/// The JSON document at `url`, or `None` when there is none there (any status but 2xx).
fn document(agent: &ureq::Agent, url: &Url, what: &str) -> io::Result<Option<Value>> {
    let response = agent.get(url.as_str()).header("Accept", "application/json").call().map_err(|error| other(format!("cannot reach {url} ({error}): check the connection")))?;
    if !response.status().is_success() {
        return Ok(None);
    }
    json_of(response, what).map(Some)
}

/// The value of `key` in a `WWW-Authenticate` header: `Bearer resource_metadata="…", scope="…"`.
fn challenge_part(header: &str, key: &str) -> Option<String> {
    let mut rest = header.trim();
    rest = rest.strip_prefix("Bearer").or_else(|| rest.strip_prefix("bearer")).unwrap_or(rest);
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start().trim_start_matches(',').trim_start();
        let (name, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let (value, next) = match after.strip_prefix('"') {
            Some(quoted) => {
                let end = quoted.find('"')?;
                (&quoted[..end], &quoted[end + 1..])
            },
            None => after.split_once(',').unwrap_or((after, "")),
        };
        if name.trim().eq_ignore_ascii_case(key) {
            return Some(value.trim().to_string());
        }
        rest = next;
    }
    None
}

/// `origin` + `/.well-known/<name>` + the path of `address`, then without the path when it has one.
fn well_known(address: &Url, name: &str) -> Vec<Url> {
    let path = address.path().trim_end_matches('/');
    let mut found = Vec::new();
    let mut base = address.clone();
    base.set_query(None);
    base.set_fragment(None);
    for suffix in [path, ""] {
        let mut url = base.clone();
        url.set_path(&format!("/.well-known/{name}{suffix}"));
        if !found.contains(&url) {
            found.push(url);
        }
    }
    found
}

/// The addresses of the metadata of the authorization server `issuer` (RFC 8414 section 3, then
/// OpenID discovery, with and without its path).
fn issuer_documents(issuer: &Url) -> Vec<Url> {
    let mut found = well_known(issuer, "oauth-authorization-server");
    found.truncate(1);
    found.extend(well_known(issuer, "openid-configuration").into_iter().take(1));
    if !issuer.path().trim_end_matches('/').is_empty() {
        let mut url = issuer.clone();
        url.set_path(&format!("{}/.well-known/openid-configuration", issuer.path().trim_end_matches('/')));
        found.push(url);
    }
    found
}

fn same_address(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Where to sign in to the MCP server at `server`, which answered `needed`: its protected resource
/// metadata (where `WWW-Authenticate` says, else at its well-known place), then the metadata of its
/// authorization server. A server that does not offer PKCE with S256, or neither accepts a public
/// document nor lets a client register itself, is refused: kindric cannot sign in to it safely or
/// at all.
pub fn discover(server: &str, needed: &SignInNeeded, timeout: Duration) -> io::Result<Discovery> {
    let address = parse_address(server, "server address")?;
    let agent = agent(timeout);
    let challenge = needed.www_authenticate.as_deref().unwrap_or("");
    let mut places = Vec::new();
    if let Some(named) = challenge_part(challenge, "resource_metadata") {
        places.push(parse_address(&named, "metadata address")?);
    }
    places.extend(well_known(&address, "oauth-protected-resource"));
    let mut resource_metadata = None;
    for place in &places {
        if let Some(found) = document(&agent, place, "the metadata of the server")? {
            resource_metadata = Some(found);
            break;
        }
    }
    let (resource, issuer, listed_scopes) = match &resource_metadata {
        Some(metadata) => {
            let resource = metadata.get("resource").and_then(Value::as_str).unwrap_or(server).to_string();
            if !same_address(&resource, server) {
                return Err(other(format!("the server's metadata is for {resource}, not {server}: kindric does not sign in")));
            }
            let issuer = metadata.get("authorization_servers").and_then(Value::as_array).and_then(|all| all.first()).and_then(Value::as_str).ok_or_else(|| other("the server's metadata names no authorization server"))?;
            let scopes: Vec<&str> = metadata.get("scopes_supported").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
            (resource, parse_address(issuer, "authorization server")?, scopes.join(" "))
        },
        // A server of the specification of 2025-03-26 is its own authorization server.
        None => {
            let mut origin = address.clone();
            origin.set_path("/");
            origin.set_query(None);
            (server.to_string(), origin, String::new())
        },
    };
    let mut metadata = None;
    for place in issuer_documents(&issuer) {
        if let Some(found) = document(&agent, &place, "the metadata of the authorization server")? {
            metadata = Some(found);
            break;
        }
    }
    let metadata = metadata.ok_or_else(|| other(format!("the authorization server {issuer} publishes no metadata: kindric cannot sign in to it")))?;
    let endpoint = |key: &str| -> io::Result<Option<String>> {
        match metadata.get(key).and_then(Value::as_str) {
            Some(text) => parse_address(text, key).map(|url| Some(url.to_string())),
            None => Ok(None),
        }
    };
    let methods: Vec<&str> = metadata.get("code_challenge_methods_supported").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    if !methods.contains(&"S256") {
        return Err(other("its authorization server does not offer PKCE with S256: kindric does not sign in without it"));
    }
    let authorization_endpoint = endpoint("authorization_endpoint")?.ok_or_else(|| other("its authorization server has no authorization endpoint"))?;
    let token_endpoint = endpoint("token_endpoint")?.ok_or_else(|| other("its authorization server has no token endpoint"))?;
    let registration_endpoint = endpoint("registration_endpoint")?;
    let takes_documents = metadata.get("client_id_metadata_document_supported").and_then(Value::as_bool).unwrap_or(false);
    if registration_endpoint.is_none() && !takes_documents {
        return Err(other("it only lets in applications registered with it by hand, and kindric is not one: kindric cannot sign in to it"));
    }
    let scope = challenge_part(challenge, "scope").or_else(|| (!listed_scopes.is_empty()).then_some(listed_scopes));
    Ok(Discovery { resource, authorization_endpoint, token_endpoint, registration_endpoint, takes_documents, scope })
}

/// The client kindric is for an authorization server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    pub id: String,
    pub secret: Option<String>,
}

/// Who kindric is for the authorization server: its public document at `document` when the server
/// accepts one and the document is there, else a client registered now.
pub fn client(discovery: &Discovery, document: &str, redirect_uri: &str, timeout: Duration) -> io::Result<Client> {
    if discovery.takes_documents {
        match published(document, timeout) {
            Ok(()) => return Ok(Client { id: document.to_string(), secret: None }),
            Err(error) if discovery.registration_endpoint.is_none() => return Err(error),
            Err(_) => {},
        }
    }
    let endpoint = discovery.registration_endpoint.as_deref().ok_or_else(|| other("its authorization server does not let a client register itself"))?;
    register(endpoint, redirect_uri, timeout)
}

/// Checks that kindric's document is at `address` and names itself so, as a server will.
fn published(address: &str, timeout: Duration) -> io::Result<()> {
    let found = document(&agent(timeout), &parse_address(address, "document of kindric")?, "the document of kindric")?;
    let named = found.as_ref().and_then(|found| found.get("client_id")).and_then(Value::as_str);
    if named == Some(address) { Ok(()) } else { Err(other(format!("the document that says who kindric is cannot be read at {address}: try again later"))) }
}

/// Registers kindric as a client at `endpoint`, coming back to `redirect_uri`.
pub fn register(endpoint: &str, redirect_uri: &str, timeout: Duration) -> io::Result<Client> {
    let body = json!({
        "client_name": "kindric",
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    let response = agent(timeout)
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .send(body.to_string())
        .map_err(|error| other(format!("cannot reach the authorization server ({error}): check the connection")))?;
    let answer = json_of(response, "the registration of kindric")?;
    let id = answer.get("client_id").and_then(Value::as_str).ok_or_else(|| other("the registration of kindric gave no client id"))?;
    Ok(Client { id: id.to_string(), secret: answer.get("client_secret").and_then(Value::as_str).map(str::to_owned) })
}

/// `bytes` random bytes in base64url: a PKCE verifier (32 bytes, 43 characters) or a `state`.
fn random(bytes: usize) -> io::Result<String> {
    let mut buffer = vec![0; bytes];
    getrandom::fill(&mut buffer).map_err(|error| other(format!("the system gave no random bytes ({error})")))?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}

/// The PKCE challenge of `verifier`: base64url of its SHA-256 (RFC 7636, S256).
pub fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// The address of the sign-in page the browser opens.
pub fn authorization_url(discovery: &Discovery, client: &Client, redirect_uri: &str, verifier: &str, state: &str) -> io::Result<String> {
    let mut url = Url::parse(&discovery.authorization_endpoint).map_err(|error| other(format!("the authorization endpoint is not an address ({error})")))?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &client.id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("code_challenge", &challenge(verifier))
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", state)
            .append_pair("resource", &discovery.resource);
        if let Some(scope) = &discovery.scope {
            query.append_pair("scope", scope);
        }
    }
    Ok(url.into())
}

/// The place on this machine the browser comes back to with the code.
pub struct Callback {
    listener: TcpListener,
    pub redirect_uri: String,
}

impl Callback {
    pub fn listen() -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| other(format!("kindric cannot wait for the browser on this machine ({error})")))?;
        let port = listener.local_addr()?.port();
        Ok(Self { listener, redirect_uri: format!("http://127.0.0.1:{port}{CALLBACK}") })
    }

    /// Waits up to `wait` for the browser to come back with the code of `state`. A request for
    /// another path is answered 404 and waited past; one with another `state` or an error ends
    /// the sign-in.
    pub fn code(&self, state: &str, wait: Duration) -> io::Result<String> {
        self.listener.set_nonblocking(true)?;
        let deadline = Instant::now() + wait;
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(answer) = answered(stream, state)? {
                        return answer;
                    }
                },
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err(other(format!("the sign-in was not finished in the browser within {} minutes", wait.as_secs() / 60)));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                },
                Err(error) => return Err(other(format!("kindric stopped waiting for the browser ({error})"))),
            }
        }
    }
}

/// Reads the request of the browser on `stream`: `None` for a path that is not the callback, else
/// the code, or why the sign-in ended.
fn answered(mut stream: TcpStream, state: &str) -> io::Result<Option<io::Result<String>>> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut line = String::new();
    BufReader::new(stream.try_clone()?).read_line(&mut line)?;
    let target = line.split_whitespace().nth(1).unwrap_or("");
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok();
    let Some(url) = url.filter(|url| url.path() == CALLBACK) else {
        reply(&mut stream, 404, "Not here.");
        return Ok(None);
    };
    let value = |key: &str| url.query_pairs().find(|(name, _)| name == key).map(|(_, value)| value.into_owned());
    let result = if value("state").as_deref() != Some(state) {
        Err(other("the browser came back from another sign-in (its state differs): sign in again"))
    } else if let Some(error) = value("error") {
        let why = value("error_description").unwrap_or(error);
        Err(other(format!("the sign-in was refused: {why}")))
    } else {
        value("code").filter(|code| !code.is_empty()).ok_or_else(|| other("the browser came back without a code: sign in again"))
    };
    let text = if result.is_ok() { "kindric is signed in. You can close this tab." } else { "kindric could not sign in. Go back to kindric." };
    reply(&mut stream, 200, text);
    Ok(Some(result))
}

fn reply(stream: &mut TcpStream, status: u16, text: &str) {
    let page = format!("<!DOCTYPE html><meta charset=\"utf-8\"><title>kindric</title><p>{text}</p>");
    let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
}

/// Asks the token endpoint of `grant` with the form `fields` (plus the client and the resource),
/// and puts what it answers in `grant`.
fn ask_tokens(grant: &mut Grant, fields: &[(&str, &str)], timeout: Duration) -> io::Result<()> {
    let mut form: Vec<(&str, &str)> = fields.to_vec();
    form.push(("client_id", &grant.client_id));
    if let Some(secret) = &grant.client_secret {
        form.push(("client_secret", secret));
    }
    form.push(("resource", &grant.resource));
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
    let response = agent(timeout)
        .post(&grant.token_endpoint)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Accept", "application/json")
        .send(body)
        .map_err(|error| other(format!("cannot reach the authorization server ({error}): check the connection")))?;
    let answer = json_of(response, "the answer of the token endpoint")?;
    let token_type = answer.get("token_type").and_then(Value::as_str).unwrap_or("Bearer");
    if !token_type.eq_ignore_ascii_case("bearer") {
        return Err(other(format!("the authorization server gave a token of type {token_type}, not Bearer")));
    }
    grant.access_token = answer.get("access_token").and_then(Value::as_str).filter(|token| !token.is_empty()).ok_or_else(|| other("the authorization server gave no access token"))?.to_string();
    grant.expires_at = answer.get("expires_in").and_then(Value::as_i64).map(|seconds| now().saturating_add(seconds));
    if let Some(refresh) = answer.get("refresh_token").and_then(Value::as_str) {
        grant.refresh_token = Some(refresh.to_string());
    }
    Ok(())
}

/// Trades the code the browser brought back for tokens.
pub fn exchange(discovery: &Discovery, client: &Client, code: &str, verifier: &str, redirect_uri: &str, timeout: Duration) -> io::Result<Grant> {
    let mut grant = Grant {
        client_id: client.id.clone(),
        client_secret: client.secret.clone(),
        token_endpoint: discovery.token_endpoint.clone(),
        resource: discovery.resource.clone(),
        access_token: String::new(),
        refresh_token: None,
        expires_at: None,
    };
    ask_tokens(&mut grant, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", redirect_uri), ("code_verifier", verifier)], timeout)?;
    Ok(grant)
}

impl Grant {
    /// Renews the access token when it ends within a minute. True when it changed, and the grant
    /// is to be kept again; an error when it ended and cannot be renewed: sign in again.
    pub fn fresh(&mut self, timeout: Duration) -> io::Result<bool> {
        if self.expires_at.is_none_or(|end| end - RENEW_BEFORE > now()) {
            return Ok(false);
        }
        let Some(refresh) = self.refresh_token.clone() else {
            return Err(other("its sign-in ended: sign in again"));
        };
        ask_tokens(self, &[("grant_type", "refresh_token"), ("refresh_token", &refresh)], timeout).map_err(|error| other(format!("its sign-in could not be renewed ({error}): sign in again")))?;
        Ok(true)
    }
}

/// Signs in to the MCP server at `server`, which answered `needed`: finds where, says who kindric
/// is (`document`, or a registration), hands the sign-in page to `open` (the browser), waits up to `wait` for it to come back, and
/// returns the tokens.
pub fn sign_in(server: &str, needed: &SignInNeeded, document: &str, open: impl FnOnce(&str) -> io::Result<()>, wait: Duration, timeout: Duration) -> io::Result<Grant> {
    let discovery = discover(server, needed, timeout)?;
    let callback = Callback::listen()?;
    let client = client(&discovery, document, &callback.redirect_uri, timeout)?;
    let verifier = random(32)?;
    let state = random(16)?;
    open(&authorization_url(&discovery, &client, &callback.redirect_uri, &verifier, &state)?)?;
    let code = callback.code(&state, wait)?;
    exchange(&discovery, &client, &code, &verifier, &callback.redirect_uri, timeout)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::io::Read;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// What the fake server got: method, path with its query, headers in lower case, body.
    type Seen = Arc<Mutex<Vec<(String, String, String, String)>>>;

    /// An authorization server and MCP server on this machine: `answers` maps `METHOD /path` to
    /// `(status, body)`, `{base}` in a body replaced by its own address. It stops with the test.
    fn serve(answers: Vec<(&'static str, u16, &'static str)>) -> (String, Seen) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen: Seen = Arc::default();
        let (kept, address) = (seen.clone(), base.clone());
        let answers: HashMap<&str, (u16, &str)> = answers.into_iter().map(|(key, status, body)| (key, (status, body))).collect();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut headers = String::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    headers.push_str(&line.to_ascii_lowercase());
                }
                let length = headers.lines().find_map(|line| line.strip_prefix("content-length:")).and_then(|value| value.trim().parse::<usize>().ok()).unwrap_or(0);
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let mut parts = first.split_whitespace();
                let (method, target) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
                let path = target.split('?').next().unwrap_or("").to_string();
                let (status, text) = answers.get(format!("{method} {path}").as_str()).copied().unwrap_or((404, "{}"));
                let text = text.replace("{base}", &address);
                let reply = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                // Kept before the reply: the test reads it as soon as its call returns.
                kept.lock().unwrap().push((method, target, headers, String::from_utf8_lossy(&body).into_owned()));
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        (base, seen)
    }

    const RESOURCE: &str = r#"{"resource": "{base}/mcp", "authorization_servers": ["{base}/auth"], "scopes_supported": ["posts:read", "posts:write"]}"#;
    const ISSUER: &str = r#"{"issuer": "{base}/auth", "authorization_endpoint": "{base}/auth/authorize", "token_endpoint": "{base}/auth/token", "registration_endpoint": "{base}/auth/register", "code_challenge_methods_supported": ["S256"]}"#;

    fn needed(header: Option<&str>) -> SignInNeeded {
        SignInNeeded { status: 401, www_authenticate: header.map(str::to_owned) }
    }

    fn found(base: &str) -> Discovery {
        Discovery {
            resource: format!("{base}/mcp"),
            authorization_endpoint: format!("{base}/auth/authorize"),
            token_endpoint: format!("{base}/auth/token"),
            registration_endpoint: Some(format!("{base}/auth/register")),
            takes_documents: false,
            scope: Some("posts:read posts:write".into()),
        }
    }

    #[test]
    fn the_pkce_challenge_is_the_one_of_rfc_7636() {
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let verifier = random(32).unwrap();
        assert_eq!(verifier.len(), 43);
        assert_ne!(verifier, random(32).unwrap());
    }

    #[test]
    fn the_parts_of_www_authenticate_are_read_quoted_or_not() {
        let header = r#"Bearer error="invalid_token", resource_metadata="https://a.example/.well-known/oauth-protected-resource", scope=files:read"#;
        assert_eq!(challenge_part(header, "resource_metadata").as_deref(), Some("https://a.example/.well-known/oauth-protected-resource"));
        assert_eq!(challenge_part(header, "scope").as_deref(), Some("files:read"));
        assert_eq!(challenge_part(header, "realm"), None);
        assert_eq!(challenge_part("Bearer", "scope"), None);
    }

    #[test]
    fn the_well_known_places_keep_the_path_first() {
        let names = |urls: Vec<Url>| urls.into_iter().map(String::from).collect::<Vec<_>>();
        let server = Url::parse("https://a.example/mcp/").unwrap();
        assert_eq!(names(well_known(&server, "oauth-protected-resource")), ["https://a.example/.well-known/oauth-protected-resource/mcp", "https://a.example/.well-known/oauth-protected-resource"]);
        let issuer = Url::parse("https://auth.example/tenant").unwrap();
        assert_eq!(
            names(issuer_documents(&issuer)),
            ["https://auth.example/.well-known/oauth-authorization-server/tenant", "https://auth.example/.well-known/openid-configuration/tenant", "https://auth.example/tenant/.well-known/openid-configuration"]
        );
        assert_eq!(names(issuer_documents(&Url::parse("https://auth.example").unwrap())), ["https://auth.example/.well-known/oauth-authorization-server", "https://auth.example/.well-known/openid-configuration"]);
    }

    #[test]
    fn only_https_or_this_machine_is_trusted_with_a_sign_in() {
        for (address, safe) in [("https://a.example/x", true), ("http://127.0.0.1:4000/x", true), ("http://localhost/x", true), ("http://a.example/x", false), ("ftp://a.example", false)] {
            assert_eq!(safe_address(&Url::parse(address).unwrap()), safe, "{address}");
        }
    }

    #[test]
    fn the_server_says_where_to_sign_in_at_its_well_known_place() {
        let (base, seen) = serve(vec![("GET /.well-known/oauth-protected-resource/mcp", 200, RESOURCE), ("GET /.well-known/oauth-authorization-server/auth", 200, ISSUER)]);
        assert_eq!(discover(&format!("{base}/mcp"), &needed(None), TIMEOUT).unwrap(), found(&base));
        assert_eq!(seen.lock().unwrap().len(), 2, "nothing more is asked");
    }

    #[test]
    fn www_authenticate_names_the_metadata_and_the_scope() {
        let (base, _) = serve(vec![("GET /meta", 200, RESOURCE), ("GET /auth/.well-known/openid-configuration", 200, ISSUER)]);
        let header = format!(r#"Bearer resource_metadata="{base}/meta", scope="posts:read""#);
        let discovery = discover(&format!("{base}/mcp"), &needed(Some(&header)), TIMEOUT).unwrap();
        assert_eq!(discovery.scope.as_deref(), Some("posts:read"));
        assert_eq!(discovery.token_endpoint, format!("{base}/auth/token"), "found by the last place of OpenID discovery");
    }

    #[test]
    fn a_server_without_metadata_is_its_own_authorization_server() {
        let (base, _) = serve(vec![("GET /.well-known/oauth-authorization-server", 200, ISSUER)]);
        let discovery = discover(&format!("{base}/mcp"), &needed(None), TIMEOUT).unwrap();
        assert_eq!(discovery.resource, format!("{base}/mcp"));
        assert_eq!(discovery.scope, None);
    }

    #[test]
    fn what_kindric_cannot_do_safely_is_refused_with_why() {
        let no_pkce = r#"{"authorization_endpoint": "{base}/a", "token_endpoint": "{base}/t", "registration_endpoint": "{base}/r", "code_challenge_methods_supported": ["plain"]}"#;
        let no_registration = r#"{"authorization_endpoint": "{base}/a", "token_endpoint": "{base}/t", "code_challenge_methods_supported": ["S256"]}"#;
        let elsewhere = r#"{"resource": "https://other.example/mcp", "authorization_servers": ["{base}"]}"#;
        let plain_http = r#"{"authorization_endpoint": "http://a.example/a", "token_endpoint": "{base}/t", "registration_endpoint": "{base}/r", "code_challenge_methods_supported": ["S256"]}"#;
        for (issuer, why) in [(no_pkce, "PKCE with S256"), (no_registration, "registered with it by hand"), (plain_http, "not https"), ("{}", "PKCE")] {
            let (base, _) = serve(vec![("GET /.well-known/oauth-authorization-server", 200, issuer)]);
            let error = discover(&format!("{base}/mcp"), &needed(None), TIMEOUT).unwrap_err().to_string();
            assert!(error.contains(why), "{why}: {error}");
        }
        let (base, _) = serve(vec![("GET /.well-known/oauth-protected-resource/mcp", 200, elsewhere)]);
        let error = discover(&format!("{base}/mcp"), &needed(None), TIMEOUT).unwrap_err().to_string();
        assert!(error.contains("not ") && error.contains("other.example"), "{error}");
        let (base, _) = serve(vec![]);
        let error = discover(&format!("{base}/mcp"), &needed(None), TIMEOUT).unwrap_err().to_string();
        assert!(error.contains("publishes no metadata"), "{error}");
    }

    #[test]
    fn kindric_registers_as_a_public_client_of_its_callback() {
        let (base, seen) = serve(vec![("POST /auth/register", 201, r#"{"client_id": "c-1"}"#)]);
        let client = register(&format!("{base}/auth/register"), "http://127.0.0.1:9/callback", TIMEOUT).unwrap();
        assert_eq!(client, Client { id: "c-1".into(), secret: None });
        let body: Value = serde_json::from_str(&seen.lock().unwrap()[0].3).unwrap();
        assert_eq!(body["redirect_uris"], json!(["http://127.0.0.1:9/callback"]));
        assert_eq!(body["token_endpoint_auth_method"], "none");
        let (base, _) = serve(vec![("POST /auth/register", 400, r#"{"error": "invalid_redirect_uri"}"#)]);
        let error = register(&format!("{base}/auth/register"), "http://127.0.0.1:9/callback", TIMEOUT).unwrap_err().to_string();
        assert!(error.contains("refused with 400: invalid_redirect_uri"), "{error}");
        let (base, _) = serve(vec![("POST /auth/register", 403, "Forbidden")]);
        let error = register(&format!("{base}/auth/register"), "http://127.0.0.1:9/callback", TIMEOUT).unwrap_err().to_string();
        assert!(error.ends_with("refused with 403: no reason given"), "an answer that is not JSON: {error}");
    }

    const DOCUMENT: &str = r#"{"client_id": "{base}/kindric.json"}"#;

    #[test]
    fn the_document_of_kindric_is_its_client_id_where_a_server_accepts_it() {
        let callback = "http://127.0.0.1:9/callback";
        let who = |answers, takes_documents, registers: bool| {
            let (base, seen) = serve(answers);
            let mut discovery = Discovery { takes_documents, ..found(&base) };
            if !registers {
                discovery.registration_endpoint = None;
            }
            let client = client(&discovery, &format!("{base}/kindric.json"), callback, TIMEOUT);
            let asked: Vec<String> = seen.lock().unwrap().iter().map(|(method, target, ..)| format!("{method} {target}")).collect();
            (client.map(|client| client.id.replace(&base, "")).map_err(|error| error.to_string()), asked)
        };
        let here = ("GET /kindric.json", 200, DOCUMENT);
        let other_document = ("GET /kindric.json", 200, r#"{"client_id": "https://other.example/a.json"}"#);
        let registers = ("POST /auth/register", 201, r#"{"client_id": "c-1"}"#);
        assert_eq!(who(vec![here, registers], true, true), (Ok("/kindric.json".into()), vec!["GET /kindric.json".into()]), "nothing is registered");
        assert_eq!(who(vec![here, registers], false, true), (Ok("c-1".into()), vec!["POST /auth/register".into()]));
        assert_eq!(who(vec![registers], true, true).0, Ok("c-1".into()), "no document there: registered as before");
        assert_eq!(who(vec![other_document, registers], true, true).0, Ok("c-1".into()), "another document is not kindric's");
        assert!(who(vec![], true, false).0.unwrap_err().contains("who kindric is cannot be read"));
    }

    #[test]
    fn the_published_document_is_the_one_kindric_names() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/oauth-client.json");
        let document: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        assert_eq!(document["client_id"], CLIENT_DOCUMENT);
        assert_eq!(document["client_name"], "kindric");
        assert_eq!(document["token_endpoint_auth_method"], "none");
        let callback = Callback::listen().unwrap();
        let mut back = Url::parse(&callback.redirect_uri).unwrap();
        back.set_port(None).unwrap();
        assert!(document["redirect_uris"].as_array().unwrap().contains(&json!(back.as_str())), "the callback, whatever its port (RFC 8252)");
    }

    #[test]
    fn the_sign_in_page_carries_pkce_the_state_and_the_resource() {
        let client = Client { id: "c 1".into(), secret: None };
        let url = Url::parse(&authorization_url(&found("https://a.example"), &client, "http://127.0.0.1:9/callback", "v", "s-1").unwrap()).unwrap();
        let pairs: HashMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(pairs["client_id"], "c 1");
        assert_eq!(pairs["code_challenge"], challenge("v"));
        assert_eq!(pairs["code_challenge_method"], "S256");
        assert_eq!(pairs["state"], "s-1");
        assert_eq!(pairs["resource"], "https://a.example/mcp");
        assert_eq!(pairs["scope"], "posts:read posts:write");
        assert_eq!(pairs["response_type"], "code");
    }

    /// Sends `GET target` to the callback as the browser would, and returns its status line.
    fn browse(callback: &Callback, target: &str) -> thread::JoinHandle<String> {
        browse_at(&callback.redirect_uri, target)
    }

    fn browse_at(redirect_uri: &str, target: &str) -> thread::JoinHandle<String> {
        let address = redirect_uri.trim_end_matches(CALLBACK).trim_start_matches("http://").to_string();
        let target = target.to_string();
        thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            write!(stream, "GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer.lines().next().unwrap_or("").to_string()
        })
    }

    #[test]
    fn the_browser_brings_the_code_back_to_this_machine() {
        let callback = Callback::listen().unwrap();
        assert!(callback.redirect_uri.starts_with("http://127.0.0.1:") && callback.redirect_uri.ends_with("/callback"));
        let stray = browse(&callback, "/favicon.ico");
        let address = callback.redirect_uri.clone();
        let waiting = thread::spawn(move || callback.code("s-1", TIMEOUT));
        assert_eq!(stray.join().unwrap(), "HTTP/1.1 404 X", "another path is not the answer");
        let browser = browse_at(&address, "/callback?code=k%201&state=s-1");
        assert_eq!(waiting.join().unwrap().unwrap(), "k 1");
        assert_eq!(browser.join().unwrap(), "HTTP/1.1 200 X");
    }

    #[test]
    fn another_state_or_a_refusal_ends_the_sign_in() {
        let callback = Callback::listen().unwrap();
        let browser = browse(&callback, "/callback?code=k&state=forged");
        assert!(callback.code("s-1", TIMEOUT).unwrap_err().to_string().contains("state differs"));
        browser.join().unwrap();
        let browser = browse(&callback, "/callback?error=access_denied&error_description=User+said+no&state=s-1");
        assert_eq!(callback.code("s-1", TIMEOUT).unwrap_err().to_string(), "the sign-in was refused: User said no");
        browser.join().unwrap();
        let error = callback.code("s-1", Duration::from_millis(200)).unwrap_err().to_string();
        assert!(error.contains("not finished in the browser"), "{error}");
    }

    #[test]
    fn the_code_is_traded_for_tokens_bound_to_the_server() {
        let (base, seen) = serve(vec![("POST /auth/token", 200, r#"{"access_token": "a-1", "token_type": "bearer", "expires_in": 3600, "refresh_token": "r-1"}"#)]);
        let client = Client { id: "c-1".into(), secret: None };
        let grant = exchange(&found(&base), &client, "k-1", "v-1", "http://127.0.0.1:9/callback", TIMEOUT).unwrap();
        assert_eq!((grant.access_token.as_str(), grant.refresh_token.as_deref()), ("a-1", Some("r-1")));
        assert!(grant.expires_at.unwrap() > now() + 3500);
        let body = seen.lock().unwrap()[0].3.clone();
        let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes()).into_owned().collect();
        assert_eq!(form["grant_type"], "authorization_code");
        assert_eq!(form["code_verifier"], "v-1");
        assert_eq!(form["client_id"], "c-1");
        assert_eq!(form["resource"], format!("{base}/mcp"));
        assert!(!form.contains_key("client_secret"));
    }

    fn grant(base: &str, expires_at: Option<i64>, refresh: Option<&str>) -> Grant {
        Grant {
            client_id: "c-1".into(),
            client_secret: None,
            token_endpoint: format!("{base}/auth/token"),
            resource: format!("{base}/mcp"),
            access_token: "a-1".into(),
            refresh_token: refresh.map(str::to_owned),
            expires_at,
        }
    }

    #[test]
    fn an_access_token_about_to_end_is_renewed_and_kept_otherwise() {
        let (base, seen) = serve(vec![("POST /auth/token", 200, r#"{"access_token": "a-2", "expires_in": 3600}"#)]);
        let mut lasting = grant(&base, Some(now() + 3600), Some("r-1"));
        assert!(!lasting.fresh(TIMEOUT).unwrap());
        let mut forever = grant(&base, None, None);
        assert!(!forever.fresh(TIMEOUT).unwrap(), "a token without an end is used as it is");
        assert!(seen.lock().unwrap().is_empty());
        let mut ending = grant(&base, Some(now() + 10), Some("r-1"));
        assert!(ending.fresh(TIMEOUT).unwrap());
        assert_eq!(ending.access_token, "a-2");
        assert_eq!(ending.refresh_token.as_deref(), Some("r-1"), "the old refresh token stays when no new one comes");
        let form: HashMap<String, String> = url::form_urlencoded::parse(seen.lock().unwrap()[0].3.as_bytes()).into_owned().collect();
        assert_eq!((form["grant_type"].as_str(), form["refresh_token"].as_str()), ("refresh_token", "r-1"));
        let mut ended = grant(&base, Some(now() - 10), None);
        assert!(ended.fresh(TIMEOUT).unwrap_err().to_string().contains("sign in again"));
    }

    #[test]
    fn a_refused_renewal_asks_to_sign_in_again() {
        let (base, _) = serve(vec![("POST /auth/token", 400, r#"{"error": "invalid_grant"}"#)]);
        let mut ending = grant(&base, Some(now()), Some("r-1"));
        let error = ending.fresh(TIMEOUT).unwrap_err().to_string();
        assert!(error.contains("invalid_grant") && error.ends_with("sign in again"), "{error}");
    }

    /// `KINDRIC_OAUTH_SERVER=https://mcp.buffer.com/mcp cargo test -p kindric-accounts real_server_says -- --ignored --nocapture`:
    /// reads where to sign in to a real server; only its metadata is asked for (GET).
    #[test]
    #[ignore = "asks a real server"]
    fn real_server_says_where_to_sign_in() {
        let server = std::env::var("KINDRIC_OAUTH_SERVER").expect("KINDRIC_OAUTH_SERVER names the server");
        let discovery = discover(&server, &needed(None), TIMEOUT).unwrap();
        println!("{discovery:#?}");
        assert!(discovery.takes_documents || discovery.registration_endpoint.is_some());
    }

    /// The sign-in, with a browser that comes back with the code `k-1`: the tokens, and the form
    /// the token endpoint got.
    fn whole_sign_in(issuer: &'static str) -> (String, Grant, HashMap<String, String>) {
        let (base, seen) = serve(vec![
            ("GET /.well-known/oauth-protected-resource/mcp", 200, RESOURCE),
            ("GET /.well-known/oauth-authorization-server/auth", 200, issuer),
            ("GET /kindric.json", 200, DOCUMENT),
            ("POST /auth/register", 201, r#"{"client_id": "c-1"}"#),
            ("POST /auth/token", 200, r#"{"access_token": "a-1", "token_type": "Bearer", "refresh_token": "r-1", "expires_in": 600}"#),
        ]);
        let open = |page: &str| {
            let url = Url::parse(page).unwrap();
            let pairs: HashMap<String, String> = url.query_pairs().into_owned().collect();
            let back = Url::parse(&pairs["redirect_uri"]).unwrap();
            let target = format!("/callback?code=k-1&state={}", pairs["state"]);
            let address = format!("127.0.0.1:{}", back.port().unwrap());
            thread::spawn(move || {
                let mut stream = TcpStream::connect(address).unwrap();
                write!(stream, "GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut answer = String::new();
                stream.read_to_string(&mut answer).unwrap();
            });
            Ok(())
        };
        let grant = sign_in(&format!("{base}/mcp"), &needed(None), &format!("{base}/kindric.json"), open, TIMEOUT, TIMEOUT).unwrap();
        let form = url::form_urlencoded::parse(seen.lock().unwrap()[3].3.as_bytes()).into_owned().collect();
        (base, grant, form)
    }

    #[test]
    fn a_whole_sign_in_goes_from_the_401_to_the_tokens() {
        let (_, grant, form) = whole_sign_in(ISSUER);
        assert_eq!((grant.access_token.as_str(), grant.client_id.as_str()), ("a-1", "c-1"));
        assert_eq!(form["code"], "k-1");
        assert_eq!(challenge(&form["code_verifier"]).len(), 43);
    }

    #[test]
    fn a_server_that_registers_nobody_is_signed_in_to_with_the_document() {
        let issuer = r#"{"authorization_endpoint": "{base}/auth/authorize", "token_endpoint": "{base}/auth/token", "client_id_metadata_document_supported": true, "code_challenge_methods_supported": ["S256"]}"#;
        let (base, grant, form) = whole_sign_in(issuer);
        assert_eq!(grant.access_token, "a-1");
        assert_eq!(grant.client_id, format!("{base}/kindric.json"), "renewing asks with the same client");
        assert_eq!(form["client_id"], grant.client_id);
    }
}
