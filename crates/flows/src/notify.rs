//! The notification of a Notify node, on the desktop of the system: the notification service of
//! the desktop on Linux and the BSDs (over D-Bus, with the libdbus the keychain already uses),
//! Notification Center on macOS, a toast on Windows. Its title and body are passed as data, never
//! as text of a script.

#[cfg(any(target_os = "macos", windows))]
use std::process::{Command, Stdio};

/// Shows a notification; says why when the system refused it.
pub fn show(title: &str, body: &str) -> Result<(), String> {
    system(title, body)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn system(title: &str, body: &str) -> Result<(), String> {
    let unreachable = |error: dbus::Error| {
        format!(
            "The desktop's notification service did not answer ({error}): check that a notification daemon runs (mako, dunst, the one of GNOME or KDE)."
        )
    };
    let connection = dbus::blocking::Connection::new_session().map_err(unreachable)?;
    let proxy = connection.with_proxy(
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        std::time::Duration::from_secs(10),
    );
    let (_id,): (u32,) = proxy
        .method_call(
            "org.freedesktop.Notifications",
            "Notify",
            (
                "kindric",
                0u32,
                "",
                title,
                body,
                Vec::<&str>::new(),
                dbus::arg::PropMap::new(),
                -1i32,
            ),
        )
        .map_err(unreachable)?;
    Ok(())
}

/// AppleScript reads the title and the body from its arguments.
#[cfg(target_os = "macos")]
fn system(title: &str, body: &str) -> Result<(), String> {
    let script = [
        "on run argv",
        "display notification (item 2 of argv) with title (item 1 of argv)",
        "end run",
    ];
    // Console: macOS only.
    let mut command = Command::new("osascript");
    for line in script {
        command.args(["-e", line]);
    }
    run(command.args([title, body]), "osascript")
}

/// PowerShell reads the title and the body from environment variables. The toast goes out under
/// the id of PowerShell, which Windows knows: one it does not know is dropped without a word.
#[cfg(windows)]
fn system(title: &str, body: &str) -> Result<(), String> {
    const SCRIPT: &str = r#"
$null = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
$xml = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02)
$texts = $xml.GetElementsByTagName('text')
$null = $texts.Item(0).AppendChild($xml.CreateTextNode($env:KINDRIC_NOTIFY_TITLE))
$null = $texts.Item(1).AppendChild($xml.CreateTextNode($env:KINDRIC_NOTIFY_BODY))
$toast = [Windows.UI.Notifications.ToastNotification]::new($xml)
$id = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($id).Show($toast)
"#;
    // Console: hidden by `run`.
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("KINDRIC_NOTIFY_TITLE", title)
        .env("KINDRIC_NOTIFY_BODY", body);
    run(&mut command, "powershell")
}

#[cfg(any(target_os = "macos", windows))]
fn run(command: &mut Command, program: &str) -> Result<(), String> {
    crate::exec::hide_console(command);
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{program} could not be started: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "{program} refused the notification: {}",
        why.trim()
    ))
}

#[cfg(not(any(unix, windows)))]
fn system(_title: &str, _body: &str) -> Result<(), String> {
    Err("Notifications are not available on this system.".into())
}

#[cfg(test)]
mod tests {
    /// Shows a real notification: run by hand, `cargo test -p kindric-flows -- --ignored`.
    #[test]
    #[ignore = "shows a notification on the desktop"]
    fn a_notification_shows() {
        assert_eq!(
            super::show(
                "kindric",
                "A workflow notification « with quotes \" and $HOME »"
            ),
            Ok(())
        );
    }
}
