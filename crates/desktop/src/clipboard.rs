//! The text of the clipboard, for a paste in a pane. Linux only: WebKitGTK refuses the page what
//! another program copied, and its setting that allows it would give it to the kept HTML pages too,
//! at the first click in one (seen in the e2e journey ArtifactPageInKindric). A command, only the
//! window itself can call.

use std::sync::mpsc;
use std::time::Duration;

use tauri::AppHandle;

/// The program that copied hands the text over itself, and may be stuck.
const ANSWER_WAIT: Duration = Duration::from_secs(5);

/// Empty when the clipboard holds no text.
#[tauri::command]
pub async fn clipboard_text(app: AppHandle) -> Result<String, String> {
    let (sender, answer) = mpsc::channel();
    app.run_on_main_thread(move || {
        gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).request_text(move |_, text| {
            // Nobody listens any more after ANSWER_WAIT.
            let _ = sender.send(text.unwrap_or_default().to_owned());
        });
    })
    .map_err(|error| format!("cannot read the clipboard: {error}"))?;
    tauri::async_runtime::spawn_blocking(move || answer.recv_timeout(ANSWER_WAIT))
        .await
        .map_err(|error| format!("cannot read the clipboard: {error}"))?
        .map_err(|_| "the program that holds the clipboard does not answer: copy the text again".to_owned())
}
