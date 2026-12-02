//! The marketplace of kindric-desktop: the directory of plugins Claude Code keeps in
//! `~/.claude/plugins/plugin-directory-cache-v2.json`, which every account sees through its link
//! `plugins/`. Read only: Claude Code fetches it, kindric never does.

use std::collections::BTreeMap;
use std::fs;
use std::io;

use serde::{Deserialize, Serialize};

use crate::error::{Result, fail};
use crate::paths::Paths;

const CACHE_FILE: &str = "plugin-directory-cache-v2.json";
const SCHEMA: u64 = 2;

/// Who reviewed a plugin before it entered the directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Review {
    Anthropic,
    Partner,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    pub id: String,
    pub name: String,
    /// The short name the directory gives it, as in `<name>@<marketplace>`.
    pub slug: String,
    pub summary: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub repository: String,
    /// The folder of the plugin in its repository, when it is not the root.
    pub path: Option<String>,
    /// The commit that was reviewed, or listed when nobody reviewed it.
    pub commit: String,
    pub review: Review,
    /// Whether Claude Code is among the apps it is made for.
    pub claude_code: bool,
    pub documentation: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub fetched_at: Option<String>,
    pub plugins: Vec<Plugin>,
    /// Why the catalog is empty, when it is, in words that say what to do.
    pub problem: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cache {
    schema_version: u64,
    #[serde(default)]
    fetched_at: Option<String>,
    #[serde(default)]
    listings: Vec<Listing>,
    #[serde(default)]
    entry_names: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Listing {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    release: Option<Release>,
    #[serde(default)]
    publisher: Option<Named>,
    #[serde(default)]
    links: Links,
    #[serde(default)]
    surfaces: Vec<String>,
    #[serde(default)]
    source: Source,
    #[serde(default)]
    checks: Checks,
}

#[derive(Deserialize)]
struct Release {
    #[serde(default)]
    version: Option<String>,
}

#[derive(Deserialize)]
struct Named {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Default, Deserialize)]
struct Links {
    #[serde(default)]
    documentation: Option<String>,
}

#[derive(Default, Deserialize)]
struct Source {
    #[serde(default)]
    repository: Option<Repository>,
}

#[derive(Deserialize)]
struct Repository {
    #[serde(default)]
    url: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    reviewed_commit: String,
}

#[derive(Default, Deserialize)]
struct Checks {
    #[serde(default)]
    review: Option<ReviewCheck>,
}

#[derive(Deserialize)]
struct ReviewCheck {
    #[serde(default)]
    state: String,
    #[serde(default)]
    by: Option<Reviewer>,
}

#[derive(Deserialize)]
struct Reviewer {
    #[serde(default, rename = "type")]
    kind: String,
}

fn review_of(checks: &Checks) -> Review {
    let Some(review) = checks.review.as_ref().filter(|review| review.state == "done") else {
        return Review::None;
    };
    match review.by.as_ref().map(|by| by.kind.as_str()) {
        Some("anthropic") => Review::Anthropic,
        Some("partner") => Review::Partner,
        _ => Review::None,
    }
}

/// A listing as the page shows it; none without a repository, which could not be added.
fn plugin_of(listing: Listing, slugs: &BTreeMap<String, String>) -> Option<Plugin> {
    let repository = listing.source.repository.filter(|repository| !repository.url.is_empty())?;
    let review = review_of(&listing.checks);
    Some(Plugin {
        slug: slugs.get(&listing.id).cloned().unwrap_or_else(|| listing.name.to_lowercase().replace(' ', "-")),
        id: listing.id,
        name: listing.name,
        summary: listing.summary,
        version: listing.release.and_then(|release| release.version),
        publisher: listing.publisher.and_then(|publisher| publisher.name),
        repository: repository.url,
        path: repository.path.filter(|path| !path.is_empty()),
        commit: repository.reviewed_commit,
        review,
        claude_code: listing.surfaces.iter().any(|surface| surface == "claude_code"),
        documentation: listing.links.documentation,
    })
}

/// The directory of plugins, in its own order. Without the file, an empty catalog that says how
/// to get it; a file of another schema is refused rather than misread.
pub fn catalog(paths: &Paths) -> Result<Catalog> {
    let file = paths.shared_root.join("plugins").join(CACHE_FILE);
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Catalog {
                problem: Some(format!("no plugin directory yet ({} is missing): start Claude Code once, it fetches the directory", file.display())),
                ..Catalog::default()
            });
        },
        Err(error) => return fail(format!("cannot read {}: {error}", file.display())),
    };
    let cache: Cache = match serde_json::from_str(&text) {
        Ok(cache) => cache,
        Err(error) => return fail(format!("cannot read {}: {error}", file.display())),
    };
    if cache.schema_version != SCHEMA {
        return fail(format!(
            "{} is of schema {}, which this kindric does not read (it reads {SCHEMA}): update kindric",
            file.display(),
            cache.schema_version
        ));
    }
    let plugins = cache.listings.into_iter().filter_map(|listing| plugin_of(listing, &cache.entry_names)).collect();
    Ok(Catalog { fetched_at: cache.fetched_at, plugins, problem: None })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::files::test_dir;

    fn setup(label: &str, cache: Option<&str>) -> (std::path::PathBuf, Paths) {
        let root = test_dir::fresh(&format!("marketplace-{label}"));
        let paths = Paths::from_roots(root.join("config"), root.join("data"), root.join("home"));
        if let Some(text) = cache {
            fs::create_dir_all(paths.shared_root.join("plugins")).unwrap();
            fs::write(paths.shared_root.join("plugins").join(CACHE_FILE), text).unwrap();
        }
        (root, paths)
    }

    const CACHE: &str = r#"{
      "schemaVersion": 2, "fetchedAt": "2026-12-01T09:31:25.833Z", "somethingNew": 1,
      "listings": [
        {"id": "p1", "name": "Superpowers", "summary": "Skills", "release": {"version": "7.0.2"}, "links": {},
         "surfaces": ["claude_code", "cowork"],
         "source": {"type": "directory", "repository": {"url": "https://github.com/obra/superpowers", "reviewed_commit": "22f0b46"}},
         "checks": {"review": {"state": "done", "by": {"type": "partner"}}}},
        {"id": "p2", "name": "frontend-design", "summary": "Design", "publisher": {"name": "Anthropic"},
         "links": {"documentation": "https://docs"}, "surfaces": ["cowork"],
         "source": {"type": "directory", "repository": {"url": "https://github.com/anthropics/claude-plugins-official", "path": "plugins/frontend-design", "reviewed_commit": "d9e78ca"}},
         "checks": {"review": {"state": "done", "by": {"type": "anthropic"}}}},
        {"id": "p3", "name": "Lonely", "summary": "", "source": {"type": "directory"}, "checks": {"review": {"state": "none"}}},
        {"id": "p4", "name": "My Tool", "summary": "t",
         "source": {"type": "directory", "repository": {"url": "https://github.com/a/b", "reviewed_commit": "abc"}}, "checks": {}}
      ],
      "entryNames": {"p1": "superpowers", "p2": "frontend-design"}
    }"#;

    #[test]
    fn the_directory_is_read_in_its_order_with_who_reviewed_each_plugin() {
        let (root, paths) = setup("read", Some(CACHE));
        let catalog = catalog(&paths).unwrap();
        assert_eq!(catalog.fetched_at.as_deref(), Some("2026-12-01T09:31:25.833Z"));
        let names: Vec<&str> = catalog.plugins.iter().map(|plugin| plugin.name.as_str()).collect();
        assert_eq!(names, ["Superpowers", "frontend-design", "My Tool"], "a plugin without a repository is left out");
        let [first, second, third] = &catalog.plugins[..] else { panic!() };
        assert_eq!((first.review, second.review, third.review), (Review::Partner, Review::Anthropic, Review::None));
        assert_eq!(first.version.as_deref(), Some("7.0.2"));
        assert!(first.claude_code && !second.claude_code);
        assert_eq!(second.path.as_deref(), Some("plugins/frontend-design"));
        assert_eq!(second.publisher.as_deref(), Some("Anthropic"));
        assert_eq!(third.slug, "my-tool", "without a short name, one made from its name");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_page_gets_this_shape() {
        let (root, paths) = setup("shape", Some(CACHE));
        let value = serde_json::to_value(catalog(&paths).unwrap()).unwrap();
        assert_eq!(
            value["plugins"][1],
            json!({
                "id": "p2", "name": "frontend-design", "slug": "frontend-design", "summary": "Design", "version": null,
                "publisher": "Anthropic", "repository": "https://github.com/anthropics/claude-plugins-official",
                "path": "plugins/frontend-design", "commit": "d9e78ca", "review": "anthropic", "claudeCode": false,
                "documentation": "https://docs"
            })
        );
        assert_eq!(value["problem"], json!(null));
        assert_eq!(value["fetchedAt"], json!("2026-12-01T09:31:25.833Z"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn without_the_file_the_catalog_is_empty_and_says_how_to_get_it() {
        let (root, paths) = setup("missing", None);
        let catalog = catalog(&paths).unwrap();
        assert!(catalog.plugins.is_empty());
        assert!(catalog.problem.unwrap().contains("start Claude Code once"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn another_schema_is_refused_rather_than_misread() {
        let (root, paths) = setup("schema", Some(r#"{"schemaVersion": 3, "listings": []}"#));
        assert!(catalog(&paths).unwrap_err().to_string().contains("schema 3"));
        fs::remove_dir_all(root).unwrap();
    }

    /// On this machine's own directory: `cargo test -p kindric-accounts -- --ignored`.
    #[test]
    #[ignore = "reads the directory of the machine it runs on"]
    fn the_real_directory_counts() {
        let paths = Paths::from_env().unwrap();
        let catalog = catalog(&paths).unwrap();
        let count = |review| catalog.plugins.iter().filter(|plugin| plugin.review == review).count();
        println!("{} plugins: {} anthropic, {} partner, {} not reviewed", catalog.plugins.len(), count(Review::Anthropic), count(Review::Partner), count(Review::None));
        assert!(!catalog.plugins.is_empty());
    }
}
