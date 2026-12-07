//! What Codex and OpenCode receive of the skills of `projects.rs`, the project's own then those
//! of its plugins: one link per skill in
//! `<folder of the zone>/.agents/skills/`, where both read them, from the root of the repository
//! down to the session's folder. The links stay out of git through `.git/info/exclude`. Every
//! Codex and OpenCode account working in the folder reads them: they are laid only when every one
//! of them is admitted by the zone. A skill of the user in that folder is never touched.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::agent::Agent;
use crate::codex_project::{agent_accounts, exclude, refused};
use crate::memory::{Holder, Memory};
use crate::paths::Paths;
use crate::projects::{self, project_dir};
use crate::shared;

const AGENTS_DIR: &str = ".agents";
const SKILLS_DIR: &str = "skills";

/// Where kindric links the skill `name` of a zone whose folder is `folder`.
pub(crate) fn skill_link(folder: &Path, name: &str) -> PathBuf {
    folder.join(AGENTS_DIR).join(SKILLS_DIR).join(name)
}

/// Lays or takes back the skill links of the zones holding `directory`; returns the warnings.
pub fn links(paths: &Paths, directory: &Path) -> Vec<String> {
    let Some(home) = paths.home() else {
        return Vec::new();
    };
    let memory = match Memory::default_root_for(paths) {
        Ok(root) => Memory::at(root),
        Err(error) => return vec![format!("skills of the projects not given to Codex and OpenCode: {error}")],
    };
    if !memory.exists() {
        return Vec::new();
    }
    let (holders, mut warnings) = match memory.holders(directory, home) {
        Ok(found) => found,
        Err(error) => return vec![format!("skills of the projects not given to Codex and OpenCode: {error}")],
    };
    let accounts = match agent_accounts(paths, &[Agent::Codex, Agent::OpenCode]) {
        Ok(accounts) => accounts,
        Err(error) => return vec![format!("skills of the projects not given to Codex and OpenCode: {error}")],
    };
    for holder in &holders {
        let source = project_dir(paths, &holder.zone);
        let skills = wanted_skills(paths, holder, &accounts, &mut warnings);
        match sync(&holder.folder, &source, &skills) {
            Ok(problems) => warnings.extend(problems.into_iter().map(|problem| format!("project {}: {problem}", holder.zone))),
            Err(error) => warnings.push(format!("skills of the project {} not given to Codex and OpenCode: {error}", holder.zone)),
        }
    }
    warnings
}

/// The skills of the zone and of its plugins, or none when no account reads them or one that reads
/// them is not admitted by the zone.
fn wanted_skills(paths: &Paths, holder: &Holder, accounts: &[(String, bool)], warnings: &mut Vec<String>) -> Vec<PathBuf> {
    if accounts.is_empty() {
        return Vec::new();
    }
    let (skills, left_out) = projects::zone_skills(paths, &holder.zone);
    let refused = refused(holder, accounts);
    if !skills.is_empty() && !refused.is_empty() {
        warnings.push(format!(
            "skills of the project {} not given to Codex and OpenCode: the account {} would read them, and the zone is not for it",
            holder.zone,
            refused.join(", ")
        ));
        return Vec::new();
    }
    warnings.extend(left_out);
    skills
}

/// Keeps in `<folder>/.agents/skills` one link per skill of `skills`, all in `source`, the
/// project's folder: kindric's
/// links to skills no longer wanted are taken out, anything else is left as it is.
fn sync(folder: &Path, source: &Path, skills: &[PathBuf]) -> io::Result<Vec<String>> {
    let dir = folder.join(AGENTS_DIR).join(SKILLS_DIR);
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries {
            let path = entry?.path();
            let still_wanted = skills.iter().any(|skill| skill.file_name() == path.file_name());
            if !still_wanted && is_ours(&path, source) {
                shared::remove_link(&path)?;
            }
        }
    }
    if skills.is_empty() {
        // Only when empty: a skill of the user keeps its folders.
        let _ = fs::remove_dir(&dir);
        let _ = fs::remove_dir(folder.join(AGENTS_DIR));
        return Ok(Vec::new());
    }
    fs::create_dir_all(&dir)?;
    let mut warnings = Vec::new();
    for skill in skills {
        let Some(name) = skill.file_name().map(|name| name.to_string_lossy().into_owned()) else {
            continue;
        };
        let link = dir.join(&name);
        match fs::symlink_metadata(&link) {
            Ok(_) if is_ours(&link, source) => {},
            Ok(_) => {
                warnings.push(format!("skill {name} not given to Codex and OpenCode: {} already exists", link.display()));
                continue;
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => shared::link_dir(skill, &link)?,
            Err(error) => return Err(error),
        }
        if let Err(error) = exclude(folder, &format!("{AGENTS_DIR}/{SKILLS_DIR}/{name}")) {
            warnings.push(format!("{} left visible to git: {error}", link.display()));
        }
    }
    Ok(warnings)
}

/// A link kindric laid: it leads into the folder of the project. Read through the link too, for a
/// junction of Windows whose target may be written in another form.
pub(crate) fn is_ours(path: &Path, source: &Path) -> bool {
    let is_link = fs::read_link(path);
    if is_link.as_ref().is_ok_and(|target| target.starts_with(source)) {
        return true;
    }
    is_link.is_ok() && fs::canonicalize(path).is_ok_and(|real| fs::canonicalize(source).is_ok_and(|source| real.starts_with(source)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent;
    use crate::files::{self, test_dir};

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A configuration, a memory and a home under a fresh folder, with the accounts given, and
    /// `~/repo` a repository (a `.git` folder) holding the zone `api` at `~/repo/api`.
    fn setup(label: &str, accounts: &[(&str, Agent)]) -> (PathBuf, Paths) {
        let root = test_dir::fresh(&format!("project-skills-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        files::create_private_dir(&paths.config_dir).unwrap();
        for (account, kind) in accounts {
            fs::create_dir_all(paths.account_dir(account)).unwrap();
            agent::write(&paths.account_dir(account), *kind).unwrap();
            files::append_line(&paths.registry_file(), account).unwrap();
        }
        fs::create_dir_all(root.join("home/repo/.git/info")).unwrap();
        fs::create_dir_all(root.join("home/repo/api/src")).unwrap();
        zone(&root, "directory: ~/repo/api");
        (root, paths)
    }

    fn zone(root: &Path, header: &str) {
        write(&root.join("home/.kindric/memory/projets/api/claude.md"), &format!("---\n{header}\n---\n"));
    }

    fn skill(paths: &Paths, name: &str) {
        write(&project_dir(paths, "api").join("skills").join(name).join("SKILL.md"), &format!("---\nname: {name}\ndescription: d\n---\n"));
    }

    fn linked(root: &Path, name: &str) -> PathBuf {
        root.join("home/repo/api/.agents/skills").join(name)
    }

    fn is_link(path: &Path) -> bool {
        fs::read_link(path).is_ok()
    }

    #[test]
    fn each_skill_is_linked_in_the_folder_of_the_zone_and_excluded_once() {
        let (root, paths) = setup("laid", &[("cx", Agent::Codex), ("oc", Agent::OpenCode)]);
        skill(&paths, "rust");
        skill(&paths, "luau");
        assert_eq!(links(&paths, &root.join("home/repo/api/src")), Vec::<String>::new());
        assert!(is_link(&linked(&root, "rust")));
        assert!(linked(&root, "luau/SKILL.md").is_file());
        links(&paths, &root.join("home/repo/api"));
        let exclude = fs::read_to_string(root.join("home/repo/.git/info/exclude")).unwrap();
        assert_eq!(exclude, "/api/.agents/skills/luau\n/api/.agents/skills/rust\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_skill_of_the_user_is_never_touched() {
        let (root, paths) = setup("user", &[("cx", Agent::Codex)]);
        skill(&paths, "rust");
        skill(&paths, "luau");
        write(&linked(&root, "rust/SKILL.md"), "mine");
        let elsewhere = root.join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::create_dir_all(linked(&root, "")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, linked(&root, "own")).unwrap();
        let warnings = links(&paths, &root.join("home/repo/api"));
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("skill rust not given") && warnings[0].contains("already exists"), "{warnings:?}");
        assert_eq!(fs::read_to_string(linked(&root, "rust/SKILL.md")).unwrap(), "mine");
        assert!(is_link(&linked(&root, "luau")));
        fs::remove_dir_all(project_dir(&paths, "api").join("skills")).unwrap();
        links(&paths, &root.join("home/repo/api"));
        assert!(!is_link(&linked(&root, "luau")), "kindric's link goes with its skill");
        assert!(is_link(&linked(&root, "own")), "a link of the user stays");
        assert!(linked(&root, "rust/SKILL.md").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_skill_taken_out_of_the_project_loses_its_link_and_the_folders_go_when_empty() {
        let (root, paths) = setup("taken-out", &[("oc", Agent::OpenCode)]);
        skill(&paths, "rust");
        skill(&paths, "luau");
        links(&paths, &root.join("home/repo/api"));
        fs::remove_dir_all(project_dir(&paths, "api").join("skills/luau")).unwrap();
        links(&paths, &root.join("home/repo/api"));
        assert!(fs::symlink_metadata(linked(&root, "luau")).is_err());
        assert!(is_link(&linked(&root, "rust")));
        fs::remove_dir_all(project_dir(&paths, "api").join("skills/rust")).unwrap();
        links(&paths, &root.join("home/repo/api"));
        assert!(!root.join("home/repo/api/.agents").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_account_the_zone_does_not_admit_stops_the_links() {
        let (root, paths) = setup("closed", &[("cx", Agent::Codex), ("work", Agent::OpenCode)]);
        skill(&paths, "rust");
        links(&paths, &root.join("home/repo/api"));
        assert!(is_link(&linked(&root, "rust")));
        crate::groups::update(&paths, |groups| groups.remove(crate::groups::ALL, "work")?.create("job", true)?.add("job", "work")).unwrap();
        let warnings = links(&paths, &root.join("home/repo/api"));
        assert!(warnings[0].contains("the account work would read them"), "{warnings:?}");
        assert!(fs::symlink_metadata(linked(&root, "rust")).is_err(), "the link laid before is taken back");
        zone(&root, "directory: ~/repo/api\naccounts: work, cx");
        links(&paths, &root.join("home/repo/api"));
        assert!(is_link(&linked(&root, "rust")), "a zone naming both");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_without_a_codex_or_opencode_account() {
        let (root, paths) = setup("no-agent", &[("me", Agent::ClaudeCode)]);
        skill(&paths, "rust");
        assert_eq!(links(&paths, &root.join("home/repo/api")), Vec::<String>::new());
        assert!(!root.join("home/repo/api/.agents").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
