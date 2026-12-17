//! Programs started in the background, without a console window on Windows.

use std::process::Command;

/// A program started by a windowed application opens a console window of its own on Windows
/// unless told not to: one that flashes at each refresh of the sessions. What it starts in turn
/// shares its hidden console. Never for a program the user types in (`launch::run_and_wait`).
#[cfg(windows)]
pub fn hide_console(command: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW)
}

#[cfg(not(windows))]
pub fn hide_console(command: &mut Command) -> &mut Command {
    command
}
