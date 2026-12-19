//! The files of a folder a session works in, to read them in the window: their list, their text
//! and where they are. Nothing outside the folder is read, through a link either.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::artifacts;
use crate::changes::inside_copy;
use crate::git::{self, GitError};

/// More files are not listed: the page keeps every name.
const MOST_FILES: usize = 20_000;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Listing {
    /// The branch checked out; None outside a repository or on no branch.
    pub branch: Option<String>,
    /// Paths from the folder, `/` between their parts on every system, sorted.
    pub files: Vec<String>,
    /// Some files were left out, past `MOST_FILES`.
    pub cut: bool,
}

/// The files under `folder`: in a repository, those git follows or would (an ignored one is left
/// out), else all of them.
pub fn list(folder: &Path) -> Result<Listing, String> {
    if !folder.is_dir() {
        return Err(format!("{} is gone", folder.display()));
    }
    match of_repository(folder) {
        Ok(listing) => Ok(listing),
        // No repository, or no git: the folder still has files.
        Err(_) => Ok(listing(None, walked(folder))),
    }
}

fn of_repository(folder: &Path) -> Result<Listing, GitError> {
    let fields = |args: &[&str]| -> Result<Vec<String>, GitError> {
        let output = git::git(folder, args)?;
        Ok(git::text(&output).split('\0').filter(|name| !name.is_empty()).map(str::to_string).collect())
    };
    let known = fields(&["--no-optional-locks", "ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
    let deleted: HashSet<String> = fields(&["--no-optional-locks", "ls-files", "-z", "--deleted"])?.into_iter().collect();
    let branch = current_branch(folder)?;
    // A worktree or a repository inside this one is a single entry ending with `/`, not a file.
    let files = known.into_iter().filter(|name| !name.ends_with('/') && !deleted.contains(name)).collect();
    Ok(listing(branch, files))
}

fn current_branch(folder: &Path) -> Result<Option<String>, GitError> {
    let output = git::git(folder, &["branch", "--show-current"])?;
    Ok(Some(git::text(&output).trim().to_string()).filter(|branch| !branch.is_empty()))
}

/// The branch checked out in `folder`; None outside a repository or on no branch.
pub fn branch(folder: &Path) -> Option<String> {
    current_branch(folder).ok().flatten()
}

fn listing(branch: Option<String>, mut files: Vec<String>) -> Listing {
    files.sort_unstable();
    // A file in conflict is listed once per version.
    files.dedup();
    let cut = files.len() > MOST_FILES;
    files.truncate(MOST_FILES);
    Listing { branch, files, cut }
}

/// Every file under `folder`, the nearest first, one more than `MOST_FILES` at most. Links are not
/// followed, and a folder that cannot be read is passed over.
fn walked(folder: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = VecDeque::from([(folder.to_path_buf(), String::new())]);
    while let Some((directory, prefix)) = folders.pop_front() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let (Ok(kind), Ok(name)) = (entry.file_type(), entry.file_name().into_string()) else {
                continue;
            };
            if kind.is_dir() {
                folders.push_back((entry.path(), format!("{prefix}{name}/")));
            } else if kind.is_file() {
                files.push(format!("{prefix}{name}"));
                if files.len() > MOST_FILES {
                    return files;
                }
            }
        }
    }
    files
}

/// Where the file `name` of `folder` is, resolved; refused when it is out of the folder.
pub fn path_of(folder: &Path, name: &str) -> Result<PathBuf, String> {
    if !inside_copy(name) {
        return Err(format!("not a path of the folder: {name}"));
    }
    let root = folder.canonicalize().map_err(|error| format!("cannot read {}: {error}", folder.display()))?;
    let path = root.join(name).canonicalize().map_err(|error| format!("cannot read {name}: {error}"))?;
    if !path.starts_with(&root) {
        return Err(format!("{name} is a link out of the folder: not read here"));
    }
    Ok(path)
}

/// The text of the file `name` of `folder`, or why the window cannot show it.
pub fn read(folder: &Path, name: &str) -> Result<String, String> {
    let path = path_of(folder, name)?;
    if !path.is_file() {
        return Err(format!("{name} is not a file"));
    }
    artifacts::text_of(&path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::setup_git;

    fn scratch(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kindric-copy-files-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src/deep")).unwrap();
        for (name, text) in [("readme.md", "# hi\n"), ("src/a.rs", "fn a() {}\n"), ("src/deep/b.rs", "fn b() {}\n")] {
            fs::write(root.join(name), text).unwrap();
        }
        root
    }

    #[test]
    fn a_repository_lists_its_files_without_the_ignored_and_the_deleted() {
        let root = scratch("repository");
        setup_git(&root, &["init", "-q"]);
        fs::write(root.join("gone.txt"), "x").unwrap();
        fs::write(root.join(".gitignore"), "out/\n").unwrap();
        setup_git(&root, &["add", "-A"]);
        setup_git(&root, &["commit", "-q", "-m", "first"]);
        fs::remove_file(root.join("gone.txt")).unwrap();
        fs::create_dir(root.join("out")).unwrap();
        fs::write(root.join("out/built"), "x").unwrap();
        fs::write(root.join("new é.txt"), "x").unwrap();
        let listing = list(&root).unwrap();
        assert_eq!(listing.branch.as_deref(), Some("main"));
        assert_eq!(branch(&root.join("src")).as_deref(), Some("main"));
        assert_eq!(listing.files, [".gitignore", "new é.txt", "readme.md", "src/a.rs", "src/deep/b.rs"]);
        assert!(!listing.cut);
        // A folder of the repository gives its own files, named from it.
        assert_eq!(list(&root.join("src")).unwrap().files, ["a.rs", "deep/b.rs"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_file_is_walked_out_of_a_repository() {
        let root = scratch("walk");
        assert_eq!(walked(&root).len(), 3);
        let listing = listing(None, walked(&root));
        assert_eq!(listing.files, ["readme.md", "src/a.rs", "src/deep/b.rs"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_long_list_is_cut_and_says_so() {
        let names = (0..=MOST_FILES).map(|number| format!("{number:06}")).collect();
        let listing = listing(None, names);
        assert_eq!(listing.files.len(), MOST_FILES);
        assert!(listing.cut);
    }

    #[test]
    fn a_folder_that_is_gone_is_told() {
        let root = scratch("gone");
        fs::remove_dir_all(&root).unwrap();
        assert!(list(&root).unwrap_err().ends_with("is gone"));
    }

    #[test]
    fn a_file_is_read_by_its_path_from_the_folder() {
        let root = scratch("read");
        assert_eq!(read(&root, "src/a.rs").unwrap(), "fn a() {}\n");
        assert!(read(&root, "src").unwrap_err().contains("not a file"));
        fs::write(root.join("image"), [0xff, 0xfe, 0x00]).unwrap();
        assert!(read(&root, "image").unwrap_err().contains("not UTF-8"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_out_of_the_folder_is_read() {
        let root = scratch("outside");
        let folder = root.join("src");
        assert!(read(&folder, "../readme.md").unwrap_err().contains("not a path"));
        assert!(read(&folder, &root.join("readme.md").to_string_lossy()).unwrap_err().contains("not a path"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("readme.md"), folder.join("link")).unwrap();
            assert!(read(&folder, "link").unwrap_err().contains("link out of the folder"));
        }
        fs::remove_dir_all(root).unwrap();
    }
}
