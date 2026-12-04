//! The skill that tells agents how to change kindric's page (decisions 527-529): written at each
//! start where Claude Code (`~/.claude/skills`) and Codex (`~/.agents/skills`, which OpenCode reads
//! too) find skills, from the same names `ui_file` checks, so that it never offers a piece the app
//! does not have. A folder of that name kindric did not write is left alone.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::{ui_code, ui_file};

pub const NAME: &str = "kindric-ui";

/// Left in each folder kindric writes: a folder without it belongs to someone else.
const MARKER: &str = ".written-by-kindric";

/// What each piece of the bar is, in the order of `ui_file::BAR`.
const WHAT: [(&str, &str); 4] = [
    ("overview", "the \"0 overview\" button, with the number of sessions that need the user"),
    ("tabs", "the tabs of the projects, and \"other\""),
    ("chips", "the sessions of the tab the user is in"),
    ("brand", "the app's name, where lasting errors also show"),
];

/// Where agents look for skills, under `home`.
pub fn folders(home: &Path) -> [PathBuf; 2] {
    [home.join(".claude").join("skills").join(NAME), home.join(".agents").join("skills").join(NAME)]
}

/// The skill, for a `ui.json` at `ui_file`.
pub fn text(ui_file: &Path) -> String {
    let pieces: String = (1..)
        .zip(WHAT)
        .map(|(order, (name, what))| format!("| `{name}` | {what} | {order} |\n"))
        .collect();
    let path = ui_file.display();
    let file = ui_file::FILE;
    let code_path = ui_file.with_file_name(ui_code::FILE);
    let code_path = code_path.display();
    let code = ui_code::FILE;
    format!(
        r#"---
name: {NAME}
description: Change kindric's desktop app, by writing its {file} (hide, show, move the pieces of the top bar) or its {code} (add or change what the window shows or does). Use when the user asks to change something in the kindric window (for example the overview button, the tabs, the sessions bar, the app name, a new button or behavior).
---

# Changing kindric's page

kindric reads `{path}` at start and again each time the file is saved, replaced or removed. Only the user, or you for them, writes it: kindric never writes it. Do not edit kindric's code, its binaries or its `settings.json` to change the page.

`{file}` arranges the top bar. Anything else goes in `{code_path}` (see "Adding to the page" below). Use `{file}` whenever it can do what the user asks: it is checked, and it does not break when kindric is updated.

## Format

```json
{{
  "bar": {{
    "overview": {{"shown": false}},
    "brand": {{"order": 0}}
  }}
}}
```

This takes the overview's button out of the bar and puts the app's name first. The overview itself stays: Ctrl+Shift+0 shows it.

| Piece | What it is | Default order |
| --- | --- | --- |
{pieces}
Each piece takes:

- `shown`: `true` or `false`. A hidden piece still works by its keys.
- `order`: a whole number from -99 to 99. Lower goes first; equal numbers keep the default order. The app's notices always come last.

A piece not named keeps its default. Removing a line, or the whole file, gives the default back.

## Steps

1. Read `{path}` first if it exists, and keep what the user already set.
2. Write the whole file as valid JSON, with only the names above.
3. Tell the user what changed. You cannot see the window: ask them to look at it.

A file kindric cannot take changes nothing on the page. A notice under the bar then says what is wrong and lists the names kindric knows; when the file is taken, it says "{file} applied". If the user reports such a notice, fix the file from it.

## Adding to the page

`{code_path}` is a JavaScript module that kindric runs in its main window, with all of it: the page's elements, and every command of kindric through `window.__TAURI__.core.invoke` (it can read the sessions and type in them). kindric's element ids and commands are not a promised interface: an update of kindric may break the file.

kindric does not run it on its own: each new or changed version is shown to the user in a window, and runs only once they choose "run it". A version approved while another one already runs starts at kindric's next start. Removing the file runs nothing from the next start, and takes its approval away.

- One file only: it cannot import other files, and it has no network.
- Styles: set them through `element.style` in the code. A `<style>` tag or a `style="…"` attribute is blocked by the page's security policy.
- It may run again at each start: do not add the same element twice.

Steps:

1. Read `{code_path}` first if it exists, and keep what the user already has.
2. Write the whole file.
3. Tell the user what it does, and that kindric shows it in a window "{code}" before it runs: they choose "run it" there. You cannot see the window: ask them to look at it. An error when it loads shows under the bar.
"#
    )
}

/// Writes the skill in each of `folders`, unless one of them is not kindric's: what could not be
/// written comes back, as a sentence for the user.
pub fn write(folders: &[PathBuf], text: &str) -> Vec<String> {
    folders.iter().filter_map(|folder| write_one(folder, text).err()).collect()
}

fn write_one(folder: &Path, text: &str) -> Result<(), String> {
    let failed = |error: io::Error| format!("the skill {NAME} for agents was not written in {}: {error}", folder.display());
    if folder.exists() && !folder.join(MARKER).exists() {
        return Err(format!(
            "{} was not written by kindric and is left as it is: agents there do not learn about {}. Rename it to let kindric write its own.",
            folder.display(),
            ui_file::FILE
        ));
    }
    fs::create_dir_all(folder).map_err(failed)?;
    fs::write(folder.join(MARKER), "kindric-desktop writes this folder again at each start.\n").map_err(failed)?;
    let skill = folder.join("SKILL.md");
    // Written again only when it changed: Claude Code reloads a skill whose file moves.
    if fs::read_to_string(&skill).ok().as_deref() != Some(text) {
        fs::write(&skill, text).map_err(failed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kindric-ui-skill-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_skill_names_every_piece_and_only_those() {
        assert_eq!(WHAT.map(|(name, _)| name), ui_file::BAR);
        let text = text(Path::new("/data/kindric/ui.json"));
        // Built as the skill builds it: under Windows the file name joins with `\`.
        let code = Path::new("/data/kindric/ui.json").with_file_name(ui_code::FILE);
        assert!(text.contains(&format!("`{}`", code.display())), "the skill gives the path of ui.js");
        assert!(text.starts_with(&format!("---\nname: {NAME}\ndescription: ")));
        assert!(text.contains("`/data/kindric/ui.json`"));
        for (order, name) in (1..).zip(ui_file::BAR) {
            assert!(text.contains(&format!("| `{name}` |")) && text.contains(&format!("| {order} |")), "{name}");
        }
    }

    #[test]
    fn the_example_of_the_skill_is_taken_by_kindric() {
        let text = text(Path::new("/x/ui.json"));
        let json = &text[text.find("```json\n").unwrap() + 8..];
        let ui = ui_file::parse(&json[..json.find("```").unwrap()]).unwrap();
        assert!(!ui.bar["overview"].shown);
        assert_eq!(ui.bar["brand"].order, 0);
    }

    #[test]
    fn written_in_both_folders_and_again_after_a_change() {
        let home = home("both");
        let folders = folders(&home);
        assert!(write(&folders, "one").is_empty());
        assert!(write(&folders, "two").is_empty());
        for folder in &folders {
            assert_eq!(fs::read_to_string(folder.join("SKILL.md")).unwrap(), "two");
        }
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_folder_kindric_did_not_write_is_left_alone() {
        let home = home("theirs");
        let folders = folders(&home);
        fs::create_dir_all(&folders[0]).unwrap();
        fs::write(folders[0].join("SKILL.md"), "mine").unwrap();
        let errors = write(&folders, "kindric's");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("not written by kindric"), "{}", errors[0]);
        assert_eq!(fs::read_to_string(folders[0].join("SKILL.md")).unwrap(), "mine");
        assert!(!folders[0].join(MARKER).exists());
        assert_eq!(fs::read_to_string(folders[1].join("SKILL.md")).unwrap(), "kindric's");
        fs::remove_dir_all(&home).unwrap();
    }
}
