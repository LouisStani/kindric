//! HTML pages and PDFs shown inside kindric: the artifacts, opened or as a preview in the list, and
//! the page a session shows with `edit_page`. Each page runs in a sandboxed frame and is served by the `kdpage` protocol at
//! `/<folder number>/<path>`: a page reads only its own folder, and never the network. Tauri gives
//! its commands to the main frame only, so a page reaches none of kindric's.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use kindric_core::artifacts::{Shown, shown_as};
use tauri::Url;
use tauri::http::{Response, StatusCode, header};

/// The protocol the frame loads its page from.
pub const SCHEME: &str = "kdpage";

/// Larger files are not served.
const LARGEST_FILE: u64 = 32 * 1024 * 1024;

/// Scripts and styles of the page's own folder, no network, no form sent anywhere. The protocol
/// is named, not `'self'`: the sandbox gives the page no origin, and WebKit then matches `'self'`
/// to nothing (seen in the e2e journey). `http://kdpage.localhost` is its form on Windows.
const POLICY: &str = "default-src kdpage: http://kdpage.localhost; \
    img-src kdpage: http://kdpage.localhost data: blob:; media-src kdpage: http://kdpage.localhost data: blob:; \
    font-src kdpage: http://kdpage.localhost data:; style-src kdpage: http://kdpage.localhost 'unsafe-inline'; \
    script-src kdpage: http://kdpage.localhost 'unsafe-inline'; \
    connect-src 'none'; form-action 'none'; frame-src 'none'; object-src 'none'";

/// Every answer but a PDF runs without an origin, whatever frame loads it. A PDF is shown by the
/// reader of the web engine, which needs a frame that is not sandboxed: a link in it to a page of
/// the folder must not run that page with more than it has.
const SANDBOX: &str = "; sandbox allow-scripts allow-forms";
const PDF: &str = "application/pdf";

/// Served at this path of every folder in place of any file: the page's frame keeps the keys, and
/// this tells kindric those that are for it, unless the page uses them itself.
const KEYS_PATH: &str = ".kindric/keys.js";
const KEYS_SCRIPT: &str = include_str!("../ui/artifact-page-keys.js");
/// Added after the end of every HTML file served: after `</html>`, the page stays in its mode.
/// Relative: a page is at the top of its folder's address.
const KEYS_TAG: &[u8] = b"\n<script src=\".kindric/keys.js\"></script>\n";

/// What an address asks for with `?edit`: a page the user changes by hand gets this script too,
/// which selects and changes its elements for kindric's window (`ui/page-edit-window.js`).
const EDIT_QUERY: &str = "edit";
const EDIT_PATH: &str = ".kindric/edit.js";
const EDIT_SCRIPT: &str = include_str!("../ui/page-edit-frame.js");
const EDIT_TAG: &[u8] = b"<script type=\"module\" src=\".kindric/edit.js\"></script>\n";

/// The folders of the pages shown so far, numbered in the order they came: the protocol reads
/// only these. A folder keeps its number while kindric runs.
#[derive(Default)]
pub struct Opened {
    folders: Mutex<Vec<PathBuf>>,
}

impl Opened {
    /// The number of the folder of the page or PDF at `path`, to load it by from now on.
    pub fn folder_of(&self, path: &Path) -> Result<usize, String> {
        let name = path.file_name().and_then(|name| name.to_str()).ok_or_else(|| format!("{}: not a file name", path.display()))?;
        if !matches!(shown_as(name), Shown::Page | Shown::Pdf) {
            return Err(format!("{name}: kindric shows only .html and .pdf files this way"));
        }
        let folder = path.parent().ok_or_else(|| format!("{name}: no folder"))?;
        let folder = fs::canonicalize(folder).map_err(|error| format!("cannot read the folder of {name}: {error}"))?;
        let mut folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(number) = folders.iter().position(|known| *known == folder) {
            return Ok(number);
        }
        folders.push(folder);
        Ok(folders.len() - 1)
    }

    /// The answer to a request for `address`, a path of the protocol such as `/0/kit.js`, its query
    /// included.
    pub fn respond(&self, address: &str) -> Response<Vec<u8>> {
        let (uri_path, query) = address.split_once('?').unwrap_or((address, ""));
        let Some((number, inside)) = uri_path.trim_start_matches('/').split_once('/') else {
            return refusal(StatusCode::NOT_FOUND, &format!("{uri_path}: no folder in this address"));
        };
        let folder = number.parse::<usize>().ok().and_then(|number| self.folders.lock().unwrap_or_else(PoisonError::into_inner).get(number).cloned());
        let Some(folder) = folder else {
            return refusal(StatusCode::NOT_FOUND, &format!("{uri_path}: no page of kindric has this folder"));
        };
        if inside == KEYS_PATH {
            return answer(StatusCode::OK, "text/javascript; charset=utf-8", KEYS_SCRIPT.as_bytes().to_vec());
        }
        if inside == EDIT_PATH {
            return answer(StatusCode::OK, "text/javascript; charset=utf-8", EDIT_SCRIPT.as_bytes().to_vec());
        }
        match read_under(&folder, inside) {
            Ok((path, mut bytes)) => {
                let kind = content_type(&path);
                if kind.starts_with("text/html") {
                    bytes.extend_from_slice(KEYS_TAG);
                    if query == EDIT_QUERY {
                        bytes.extend_from_slice(EDIT_TAG);
                    }
                }
                answer(StatusCode::OK, kind, bytes)
            }
            Err((status, message)) => refusal(status, &message),
        }
    }
}

/// The file `inside` names under `folder`, never one outside it, even through a link.
fn read_under(folder: &Path, inside: &str) -> Result<(PathBuf, Vec<u8>), (StatusCode, String)> {
    let relative = decode(inside).ok_or((StatusCode::BAD_REQUEST, format!("{inside}: not a path")))?;
    let wanted = folder.join(&relative);
    let path = fs::canonicalize(&wanted).map_err(|_| (StatusCode::NOT_FOUND, format!("{relative}: no such file next to the page")))?;
    if !path.starts_with(folder) {
        return Err((StatusCode::FORBIDDEN, format!("{relative}: outside the page's folder")));
    }
    let size = fs::metadata(&path).map_err(|error| (StatusCode::NOT_FOUND, format!("{relative}: {error}")))?.len();
    if size > LARGEST_FILE {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, format!("{relative}: {} MiB, too large (32 MiB at most)", size / (1024 * 1024))));
    }
    let bytes = fs::read(&path).map_err(|error| (StatusCode::NOT_FOUND, format!("{relative}: {error}")))?;
    Ok((path, bytes))
}

/// `%XX` turned back into bytes; None when the result is not UTF-8 or an escape is broken.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let pair = text.get(index + 1..index + 3)?;
            decoded.push(u8::from_str_radix(pair, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

/// Whether the window may go to `url`. A link in a PDF asks for the whole window: the web page would
/// take the place of kindric. WebView2 asks for the window only, the others for every frame too, so
/// only there a page in a frame is told from one in the window.
pub fn stays_in_kindric(url: &Url) -> bool {
    match url.scheme() {
        "http" | "https" => {
            let host = url.host_str().unwrap_or_default();
            host == "tauri.localhost" || (!cfg!(windows) && host == "kdpage.localhost")
        }
        "file" | "ftp" | "mailto" | "tel" => false,
        _ => true,
    }
}

fn content_type(path: &Path) -> &'static str {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_lowercase();
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "txt" | "md" => "text/plain; charset=utf-8",
        "pdf" => PDF,
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

fn refusal(status: StatusCode, message: &str) -> Response<Vec<u8>> {
    answer(status, "text/plain; charset=utf-8", message.as_bytes().to_vec())
}

fn answer(status: StatusCode, kind: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    let policy = if kind == PDF { POLICY.to_string() } else { format!("{POLICY}{SANDBOX}") };
    let built = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, kind)
        .header(header::CONTENT_SECURITY_POLICY, policy)
        .header(header::CACHE_CONTROL, "no-store")
        // A module script or a font is fetched with CORS, and the sandboxed page's origin is null.
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(body);
    // Every header above is a valid constant: building cannot fail, but an empty answer beats a panic.
    built.unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new folder holding `files`; canonical, as the protocol compares canonical paths.
    fn folder_with(label: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-artifact-page-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for (name, text) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::canonicalize(root).unwrap()
    }

    fn header_of(response: &Response<Vec<u8>>, name: header::HeaderName) -> &str {
        response.headers().get(name).unwrap().to_str().unwrap()
    }

    #[test]
    fn a_page_is_served_with_the_keys_script_and_no_network() {
        let temporary = folder_with("page", &[("page.html", "<!DOCTYPE html><p>hello</p>")]);
        let opened = Opened::default();
        assert_eq!(opened.folder_of(&temporary.join("page.html")).unwrap(), 0);
        let response = opened.respond("/0/page.html");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(header_of(&response, header::CONTENT_TYPE), "text/html; charset=utf-8");
        assert!(header_of(&response, header::CONTENT_SECURITY_POLICY).contains("connect-src 'none'"));
        let body = String::from_utf8(response.body().clone()).unwrap();
        assert!(body.starts_with("<!DOCTYPE html><p>hello</p>"), "{body}");
        assert!(body.ends_with("<script src=\".kindric/keys.js\"></script>\n"), "{body}");
        let script = opened.respond("/0/.kindric/keys.js");
        assert!(String::from_utf8(script.body().clone()).unwrap().contains("kindric:back"));
    }

    #[test]
    fn a_pdf_is_served_as_it_is_and_everything_else_is_sandboxed() {
        let temporary = folder_with("pdf", &[("cv.pdf", "%PDF-1.4"), ("page.html", ""), ("logo.svg", "<svg/>")]);
        let opened = Opened::default();
        assert_eq!(opened.folder_of(&temporary.join("cv.pdf")).unwrap(), 0);
        let pdf = opened.respond("/0/cv.pdf");
        assert_eq!(header_of(&pdf, header::CONTENT_TYPE), "application/pdf");
        assert_eq!(pdf.body(), b"%PDF-1.4");
        assert_eq!(header_of(&pdf, header::CONTENT_SECURITY_POLICY), POLICY);
        for address in ["/0/page.html", "/0/logo.svg", "/0/missing"] {
            let policy = opened.respond(address);
            assert!(header_of(&policy, header::CONTENT_SECURITY_POLICY).ends_with("; sandbox allow-scripts allow-forms"), "{address}");
        }
    }

    #[test]
    fn the_window_never_leaves_kindric() {
        let stays = |url: &str| stays_in_kindric(&Url::parse(url).unwrap());
        for url in ["tauri://localhost", "http://tauri.localhost/", "kdpage://localhost/0/cv.pdf", "about:blank"] {
            assert!(stays(url), "{url}");
        }
        for url in ["https://example.com/", "http://127.0.0.1:4444/status", "https://tauri.localhost.example.com/", "file:///etc/passwd", "mailto:a@example.com"] {
            assert!(!stays(url), "{url}");
        }
        assert_eq!(stays("http://kdpage.localhost/0/page.html"), !cfg!(windows));
    }

    #[test]
    fn only_a_page_to_change_gets_the_script_that_changes_it() {
        let temporary = folder_with("edit", &[("page.html", "<p>hello</p>"), ("kit.css", "p {}")]);
        let opened = Opened::default();
        opened.folder_of(&temporary.join("page.html")).unwrap();
        let body = |address: &str| String::from_utf8(opened.respond(address).body().clone()).unwrap();
        assert!(body("/0/page.html?edit").ends_with("<script type=\"module\" src=\".kindric/edit.js\"></script>\n"));
        assert!(!body("/0/page.html").contains("edit.js"));
        assert!(!body("/0/page.html?other").contains("edit.js"));
        assert_eq!(body("/0/kit.css?edit"), "p {}");
        assert!(body("/0/.kindric/edit.js").contains("postMessage"));
    }

    #[test]
    fn the_files_next_to_the_page_keep_their_type_and_bytes() {
        let temporary = folder_with("beside", &[("page.html", ""), ("kit.js", "export {};"), ("pictures/a b.svg", "<svg/>")]);
        let opened = Opened::default();
        opened.folder_of(&temporary.join("page.html")).unwrap();
        let script = opened.respond("/0/kit.js");
        assert_eq!(header_of(&script, header::CONTENT_TYPE), "text/javascript; charset=utf-8");
        assert_eq!(script.body(), b"export {};");
        let picture = opened.respond("/0/pictures/a%20b.svg");
        assert_eq!(picture.status(), StatusCode::OK);
        assert_eq!(header_of(&picture, header::CONTENT_TYPE), "image/svg+xml");
        assert_eq!(picture.body(), b"<svg/>");
    }

    #[test]
    fn nothing_outside_the_page_folder_is_served() {
        let temporary = folder_with("inside", &[("group/page.html", "")]);
        let opened = Opened::default();
        opened.folder_of(&temporary.join("group/page.html")).unwrap();
        fs::write(temporary.join("beside.txt"), "no").unwrap();
        assert_eq!(opened.respond("/0/../beside.txt").status(), StatusCode::FORBIDDEN);
        assert_eq!(opened.respond("/0/%2E%2E/beside.txt").status(), StatusCode::FORBIDDEN);
        assert_eq!(opened.respond("/0/missing.css").status(), StatusCode::NOT_FOUND);
        #[cfg(unix)]
        {
            let outside = folder_with("outside", &[("secret.txt", "no")]);
            std::os::unix::fs::symlink(outside.join("secret.txt"), temporary.join("group/link.txt")).unwrap();
            assert_eq!(opened.respond("/0/link.txt").status(), StatusCode::FORBIDDEN);
        }
    }

    #[test]
    fn nothing_is_served_before_a_page_is_shown_and_no_other_file_opens_a_folder() {
        let temporary = folder_with("notes", &[("notes.txt", "")]);
        let opened = Opened::default();
        assert_eq!(opened.respond("/0/notes.txt").status(), StatusCode::NOT_FOUND);
        assert_eq!(opened.respond("/notes.txt").status(), StatusCode::NOT_FOUND);
        assert!(opened.folder_of(&temporary.join("notes.txt")).unwrap_err().contains("only .html and .pdf"));
    }

    #[test]
    fn a_file_too_large_is_refused() {
        let temporary = folder_with("big", &[("page.html", "")]);
        let big = fs::File::create(temporary.join("big.bin")).unwrap();
        big.set_len(LARGEST_FILE + 1).unwrap();
        let opened = Opened::default();
        opened.folder_of(&temporary.join("page.html")).unwrap();
        assert_eq!(opened.respond("/0/big.bin").status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn each_folder_has_its_number_and_no_page_reads_another_folder() {
        let temporary = folder_with("two", &[("one/a.html", ""), ("one/b.html", ""), ("one/kit.js", "one"), ("two/c.html", ""), ("two/kit.js", "two")]);
        let opened = Opened::default();
        assert_eq!(opened.folder_of(&temporary.join("one/a.html")).unwrap(), 0);
        assert_eq!(opened.folder_of(&temporary.join("two/c.html")).unwrap(), 1);
        assert_eq!(opened.folder_of(&temporary.join("one/b.html")).unwrap(), 0, "the same folder keeps its number");
        assert_eq!(opened.respond("/0/kit.js").body(), b"one");
        assert_eq!(opened.respond("/1/kit.js").body(), b"two");
        assert_eq!(opened.respond("/1/../one/kit.js").status(), StatusCode::FORBIDDEN);
        assert_eq!(opened.respond("/2/kit.js").status(), StatusCode::NOT_FOUND);
        assert_eq!(opened.respond("/x/kit.js").status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn broken_escapes_are_refused() {
        assert_eq!(decode("a%20b").as_deref(), Some("a b"));
        assert_eq!(decode("%E2%9C%A6").as_deref(), Some("✦"));
        assert_eq!(decode("a%2"), None);
        assert_eq!(decode("%FF"), None);
    }
}
