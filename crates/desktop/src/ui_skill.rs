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

/// The skill kindric 1.0 wrote for its workflows, whose tools are gone.
pub const OLD_WORKFLOWS: &str = "kindric-workflows";

/// Where agents look for skills, under `home`.
pub fn folders(home: &Path) -> [PathBuf; 2] {
    folders_of(home, NAME)
}

/// Where agents look for the skill `name`, under `home`.
pub fn folders_of(home: &Path, name: &str) -> [PathBuf; 2] {
    [home.join(".claude").join("skills").join(name), home.join(".agents").join("skills").join(name)]
}

/// A piece's cells after its name: what it is, its default order ("—" when it keeps its place),
/// whether it can hide.
fn row_of(spec: &ui_file::Spec) -> String {
    let order = spec.order.map_or("—".to_string(), |order| order.to_string());
    let can_hide = if spec.protected { "no" } else { "yes" };
    format!("{} | {order} | {can_hide}", spec.what)
}

/// The table of the pieces of each zone, from `ui/pieces.json`.
fn tables(zones: &ui_file::Zones) -> String {
    zones
        .iter()
        .map(|(zone, pieces)| {
            let rows: String = ui_file::in_order(pieces)
                .into_iter()
                .map(|(name, spec)| format!("| `{name}` | {} |\n", row_of(spec)))
                .collect();
            format!("### `{zone}`\n\n| Piece | What it is | Default order | Can hide |\n| --- | --- | --- | --- |\n{rows}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The skill, for a `ui.json` at `ui_file`.
pub fn text(ui_file: &Path) -> Result<String, String> {
    let pieces = tables(&ui_file::zones()?);
    let path = ui_file.display();
    let file = ui_file::FILE;
    let code_path = ui_file.with_file_name(ui_code::FILE);
    let code_path = code_path.display();
    let code = ui_code::FILE;
    Ok(format!(
        r#"---
name: {NAME}
description: Change kindric's desktop app, by writing its {file} (hide, show, move the pieces of the page) or its {code} (add or change what the window shows or does). Use when the user asks to change something in the kindric window (for example the overview button, the projects, the sessions bar, the app name, a new button or behavior).
---

# Changing kindric's page

kindric reads `{path}` at start and again each time the file is saved, replaced or removed. Only the user, or you for them, writes it: kindric never writes it. Do not edit kindric's code, its binaries or its `settings.json` to change the page.

`{file}` hides, shows and moves the pieces listed below. Anything else goes in `{code_path}` (see "Adding to the page" below). Use `{file}` whenever it can do what the user asks: it is checked, and it does not break when kindric is updated.

## Format

```json
{{
  "bar": {{
    "overview": {{"shown": false}},
    "foot": {{"order": 0}}
  }}
}}
```

The bar is the column of sessions, on the left. This takes the overview's line out of it and puts the buttons of its foot at the top. The overview itself stays: Ctrl+Shift+0 shows it.

Each piece takes:

- `shown`: `true` or `false`. A hidden piece still works by its keys. A piece with "no" under "Can hide" tells the user that something waits for them or went wrong: it can move, never hide, and kindric refuses a file that hides it.
- `order`: a whole number from -99 to 99, its place among the pieces of its zone that have a default order. Lower goes first; equal numbers keep the default order. A piece with "—" keeps its place (a column of a row): it can only hide, and an `order` for it is refused.

The questions and permissions of a session, and the dot of its row, are not pieces: nothing in `{file}` changes them.

## Pieces

{pieces}

A piece not named keeps its default. Removing a line, or the whole file, gives the default back.

## Steps

1. Read `{path}` first if it exists, and keep what the user already set.
2. Write the whole file as valid JSON, with only the names above.
3. Tell the user what changed. You cannot see the window: ask them to look at it.

A file kindric cannot take changes nothing on the page. A notice at the top right of the window then says what is wrong and lists the names kindric knows; when the file is taken, it says "{file} applied". If the user reports such a notice, fix the file from it.

## Adding to the page

`{code_path}` is a JavaScript module that kindric runs in its main window, with all of it: the page's elements, and every command of kindric through `window.__TAURI__.core.invoke` (it can read the sessions and type in them). kindric's element ids and commands are not a promised interface: an update of kindric may break the file.

kindric does not run it on its own: each new or changed version is shown to the user in a window, and runs only once they choose "run it". A version approved while another one already runs starts at kindric's next start. Removing the file runs nothing from the next start, and takes its approval away.

- One file only: it cannot import other files, and it has no network.
- Styles: set them through `element.style` in the code, or a `<style>` tag for rules such as `:hover`.
- It may run again at each start: do not add the same element twice.

Steps:

1. Read `{code_path}` first if it exists, and keep what the user already has.
2. Write the whole file.
3. Tell the user what it does, and that kindric shows it in a window "{code}" before it runs: they choose "run it" there. You cannot see the window: ask them to look at it. An error when it loads shows at the top right of the window.
"#
    ))
}
/// Writes the skill in each of `folders`, unless one of them is not kindric's: what could not be
/// written comes back, as a sentence for the user.
pub fn write(folders: &[PathBuf], text: &str) -> Vec<String> {
    write_named(folders, text, NAME, ui_file::FILE)
}

/// Writes the skill `name` in each of `folders`; `about` is what agents learn from it, named when a
/// folder is not kindric's and is left alone.
pub fn write_named(folders: &[PathBuf], text: &str, name: &str, about: &str) -> Vec<String> {
    folders.iter().filter_map(|folder| write_one(folder, text, name, about).err()).collect()
}

fn write_one(folder: &Path, text: &str, name: &str, about: &str) -> Result<(), String> {
    let failed = |error: io::Error| format!("the skill {name} for agents was not written in {}: {error}", folder.display());
    if folder.exists() && !folder.join(MARKER).exists() {
        return Err(format!(
            "{} was not written by kindric and is left as it is: agents there do not learn about {about}. Rename it to let kindric write its own.",
            folder.display(),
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

/// Removes the skill `name` from each of `folders` when kindric wrote it there: its header names
/// it, kindric's marker is there and nothing else is. A folder anyone added to stays as it is; what
/// could not be removed comes back for the user.
pub fn remove_named(folders: &[PathBuf], name: &str) -> Vec<String> {
    folders.iter().filter_map(|folder| remove_one(folder, name).err()).collect()
}

fn remove_one(folder: &Path, name: &str) -> Result<(), String> {
    let failed = |error: io::Error| format!("the old skill {name} was not removed from {}: {error}. Remove that folder yourself.", folder.display());
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(failed(error)),
    };
    let mut names = Vec::new();
    for entry in entries {
        names.push(entry.map_err(failed)?.file_name());
    }
    names.sort();
    if names != [MARKER, "SKILL.md"] {
        return Ok(());
    }
    let skill = folder.join("SKILL.md");
    let text = fs::read_to_string(&skill).map_err(failed)?;
    let named = text
        .strip_prefix("---")
        .and_then(|rest| rest.split("\n---").next())
        .is_some_and(|header| header.lines().any(|line| line.trim() == format!("name: {name}")));
    if !named {
        return Ok(());
    }
    fs::remove_file(&skill).map_err(failed)?;
    fs::remove_file(folder.join(MARKER)).map_err(failed)?;
    // Not remove_dir_all: a file put there meanwhile keeps the folder.
    fs::remove_dir(folder).map_err(failed)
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
        let text = text(Path::new("/data/kindric/ui.json")).unwrap();
        // Built as the skill builds it: under Windows the file name joins with `\`.
        let code = Path::new("/data/kindric/ui.json").with_file_name(ui_code::FILE);
        assert!(text.contains(&format!("`{}`", code.display())), "the skill gives the path of ui.js");
        assert!(text.starts_with(&format!("---\nname: {NAME}\ndescription: ")));
        assert!(text.contains("| `hint` | the line of keys at the bottom | 4 | yes |"));
        assert!(!text.contains("width"), "no piece takes a width any more");
        assert!(text.contains("`/data/kindric/ui.json`"));
        let zones = ui_file::zones().unwrap();
        for (zone, pieces) in &zones {
            assert!(text.contains(&format!("### `{zone}`")), "{zone}");
            for (name, spec) in pieces {
                assert!(text.contains(&format!("| `{name}` | {} |", row_of(spec))), "{zone}.{name}");
            }
        }
        assert_eq!(text.matches("| `").count(), zones.values().map(|pieces| pieces.len()).sum::<usize>(), "only the pieces of the list");
    }

    #[test]
    fn the_example_of_the_skill_is_taken_by_kindric() {
        let text = text(Path::new("/x/ui.json")).unwrap();
        let json = &text[text.find("```json\n").unwrap() + 8..];
        let ui = ui_file::parse(&json[..json.find("```").unwrap()]).unwrap();
        assert!(!ui.piece("bar", "overview").unwrap().shown);
        assert_eq!(ui.piece("bar", "foot").unwrap().order, Some(0));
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

    #[test]
    fn the_old_workflows_skill_is_removed_only_where_kindric_wrote_it_alone() {
        let dir = home("old-workflows");
        let [claude, agents] = folders_of(&dir, OLD_WORKFLOWS);
        let skill = "---\nname: kindric-workflows\ndescription: Build a workflow.\n---\n\n# Building kindric workflows\n";
        for folder in [&claude, &agents] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("SKILL.md"), skill).unwrap();
            fs::write(folder.join(MARKER), "kindric-desktop writes this folder again at each start.\n").unwrap();
        }
        fs::write(agents.join("notes.md"), "mine").unwrap();
        assert_eq!(remove_named(&[claude.clone(), agents.clone()], OLD_WORKFLOWS), Vec::<String>::new());
        assert!(!claude.exists(), "kindric's own folder is gone");
        assert!(agents.join("SKILL.md").exists() && agents.join("notes.md").exists(), "a folder with a file of someone else stays whole");

        let other = folders_of(&dir, "other")[0].clone();
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("SKILL.md"), "---\nname: other\n---\nkindric-workflows\n").unwrap();
        fs::write(other.join(MARKER), "").unwrap();
        assert!(remove_named(std::slice::from_ref(&other), OLD_WORKFLOWS).is_empty());
        assert!(other.join("SKILL.md").exists(), "another skill under its own header stays");
        fs::write(other.join("SKILL.md"), "no header\nname: kindric-workflows\n").unwrap();
        assert!(remove_named(std::slice::from_ref(&other), OLD_WORKFLOWS).is_empty());
        assert!(other.join("SKILL.md").exists(), "a name out of the header is not the header");
        fs::remove_file(other.join(MARKER)).unwrap();
        fs::write(other.join("SKILL.md"), skill).unwrap();
        assert!(remove_named(std::slice::from_ref(&other), OLD_WORKFLOWS).is_empty());
        assert!(other.join("SKILL.md").exists(), "without kindric's marker it is not kindric's");
        assert!(remove_named(&[dir.join("none")], OLD_WORKFLOWS).is_empty(), "nothing there, nothing said");
        fs::remove_dir_all(&dir).unwrap();
    }
}
