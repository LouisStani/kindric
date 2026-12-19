use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    // What kindric was built from, for it to update itself (decisions 691, 721). Built outside a
    // git copy (an archive, a container without .git), both stay empty: it then cannot update.
    let commit = git(&manifest, &["rev-parse", "HEAD"]).unwrap_or_default();
    println!("cargo:rustc-env=KINDRIC_BUILT_COMMIT={commit}");
    println!("cargo:rustc-env=KINDRIC_BUILT_COPY={}", main_copy(&manifest).unwrap_or_default());
    watch_head(&manifest);
    // Set by the release job (decision 853): a kindric installed from a release updates itself
    // from the releases, not from the copy the build machine had.
    println!("cargo:rerun-if-env-changed=KINDRIC_RELEASE");
    let release = std::env::var("KINDRIC_RELEASE").is_ok_and(|value| value == "1");
    println!("cargo:rustc-env=KINDRIC_RELEASE={}", if release { "1" } else { "" });
    tauri_build::build();
}

/// The main checkout, even when built from one of its worktrees: their `.git` is shared.
fn main_copy(dir: &Path) -> Option<String> {
    let common = git(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    Some(Path::new(&common).parent()?.display().to_string())
}

/// A new commit moves the branch, not a file of the crate: the script must run again for it.
fn watch_head(dir: &Path) {
    let mut names = vec!["HEAD".to_string(), "packed-refs".to_string()];
    names.extend(git(dir, &["symbolic-ref", "-q", "HEAD"]));
    for name in names {
        let Some(path) = git(dir, &["rev-parse", "--path-format=absolute", "--git-path", &name]) else {
            continue;
        };
        // A file that is not there would make cargo run the script at every build. A branch only
        // in packed-refs gets its file back at its next commit: its folder sees it come.
        let path = Path::new(&path);
        let watched = if path.exists() { Some(path) } else { path.parent().filter(|_| name.starts_with("refs/")) };
        if let Some(watched) = watched.filter(|watched| watched.exists()) {
            println!("cargo:rerun-if-changed={}", watched.display());
        }
    }
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (!text.is_empty()).then_some(text)
}
