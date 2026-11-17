//! Marketplace catalogs (`docs/plugins.md` *Marketplaces*).
//!
//! A marketplace is a root folder holding one catalog file — Codex's
//! `.agents/plugins/marketplace.json` or Claude Code's
//! `.claude-plugin/marketplace.json` (or Cursor's) — and the two are one
//! shape: a `name`, a list of `plugins`, each a `name` and a `source`. An
//! entry is parsed on its own from its borrowed slice of the file (the
//! official Claude catalog is 190 KB of 317 entries, `docs/memory.md`), and
//! an entry that will not parse costs only itself.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde_json::value::RawValue;

use super::id::{validate_marketplace_name, validate_plugin_name};

/// The catalog locations under a marketplace root, first match wins.
pub const CATALOG_PATHS: [&str; 3] = [
    ".agents/plugins/marketplace.json",
    ".claude-plugin/marketplace.json",
    ".cursor-plugin/marketplace.json",
];

/// The catalog file of the marketplace rooted at `root`, if it has one.
#[must_use]
pub fn find_catalog(root: &Path) -> Option<PathBuf> {
    CATALOG_PATHS
        .iter()
        .map(|relative| root.join(relative))
        .find(|path| path.is_file())
}

/// The marketplace root a catalog file belongs to — the folder holding its
/// `.agents/` or `.claude-plugin/` — or `None` for a file at no known
/// location. What lets the Add field take the catalog file itself.
#[must_use]
pub fn catalog_root(catalog: &Path) -> Option<PathBuf> {
    CATALOG_PATHS.iter().find_map(|relative| {
        let depth = Path::new(relative).components().count();
        catalog
            .ends_with(relative)
            .then(|| catalog.ancestors().nth(depth).map(Path::to_path_buf))
            .flatten()
    })
}

/// Where an entry's plugin comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntrySource {
    /// A folder inside the marketplace (absolute, already checked to stay
    /// inside its root).
    Local(PathBuf),
    /// A git repository — Claude's `github` and `url`, Codex's `url`, and
    /// both's `git-subdir` (`subdir` set).
    Git {
        url: String,
        reference: Option<String>,
        sha: Option<String>,
        subdir: Option<String>,
    },
    /// A source this build cannot install (`npm`, `archive`, `command`, or
    /// anything unrecognised), by kind — listed, never installed.
    Unsupported(String),
}

impl EntrySource {
    /// How the detail page's `Source` row names it.
    #[must_use]
    pub fn label(&self, marketplace_root: &Path) -> String {
        match self {
            Self::Local(path) => match path.strip_prefix(marketplace_root) {
                Ok(relative) if relative.as_os_str().is_empty() => "./".to_string(),
                Ok(relative) => format!("./{}", relative.display()),
                Err(_) => path.display().to_string(),
            },
            Self::Git {
                url,
                reference,
                subdir,
                ..
            } => {
                let shown = github_shorthand(url).unwrap_or_else(|| url.clone());
                let mut label = format!("git · {shown}");
                if let Some(subdir) = subdir {
                    label.push_str(&format!(" · {subdir}"));
                }
                if let Some(reference) = reference {
                    label.push_str(&format!(" @ {reference}"));
                }
                label
            }
            Self::Unsupported(kind) => format!("{kind} (not supported)"),
        }
    }
}

/// `owner/repo` for a GitHub HTTPS clone URL, for display.
#[must_use]
pub fn github_shorthand(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://github.com/")?;
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let mut parts = rest.split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    (parts.next().is_none() && !owner.is_empty() && !repo.is_empty())
        .then(|| format!("{owner}/{repo}"))
}

/// One plugin a catalog lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketplaceEntry {
    pub name: String,
    pub source: EntrySource,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub version: Option<String>,
    pub author: Option<String>,
    pub category: Option<String>,
    pub homepage: Option<String>,
    pub keywords: Vec<String>,
    /// The entry's own JSON, kept to stand in as the manifest of a plugin
    /// that ships none (Claude Code's `strict: false` entries) — parsed by
    /// the lenient manifest parser against the plugin's root, which only
    /// the loader knows.
    pub raw: String,
}

/// A parsed catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marketplace {
    pub name: String,
    /// Codex's `interface.displayName` — the tab's label when set.
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub owner: Option<String>,
    pub entries: Vec<MarketplaceEntry>,
    /// The entries refused, each with its reason.
    pub errors: Vec<String>,
}

impl Marketplace {
    /// The tab's label: the display name, else the name.
    #[must_use]
    pub fn label(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.name)
    }

    /// The entry named `name`.
    #[must_use]
    pub fn entry(&self, name: &str) -> Option<&MarketplaceEntry> {
        self.entries.iter().find(|entry| entry.name == name)
    }
}

/// The top-level catalog, every field optional so a missing one is named.
#[derive(Deserialize)]
struct RawCatalog<'a> {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    owner: Option<RawOwner>,
    #[serde(default)]
    metadata: Option<RawMetadata>,
    #[serde(default)]
    interface: Option<RawInterface>,
    #[serde(default, borrow)]
    plugins: Option<Vec<&'a RawValue>>,
}

#[derive(Deserialize, Default)]
struct RawOwner {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawMetadata {
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    plugin_root: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawInterface {
    #[serde(default)]
    display_name: Option<String>,
}

/// One entry's own fields; everything else in it is kept as raw text.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEntry<'a> {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, borrow)]
    source: Option<&'a RawValue>,
    #[serde(default, borrow)]
    description: Option<&'a RawValue>,
    #[serde(default, borrow)]
    display_name: Option<&'a RawValue>,
    #[serde(default, borrow)]
    version: Option<&'a RawValue>,
    #[serde(default, borrow)]
    author: Option<&'a RawValue>,
    #[serde(default, borrow)]
    category: Option<&'a RawValue>,
    #[serde(default, borrow)]
    homepage: Option<&'a RawValue>,
    #[serde(default, borrow)]
    keywords: Option<&'a RawValue>,
}

/// A trimmed, non-blank string from `raw`, or `None` for any other type.
fn text(raw: Option<&RawValue>) -> Option<String> {
    raw.and_then(|raw| serde_json::from_str::<String>(raw.get()).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Parse a catalog whose marketplace root is `root`.
///
/// # Errors
/// A catalog that is not a JSON object, or lacks a usable `name` or a
/// `plugins` array — the marketplace as a whole is unusable then.
pub fn parse_marketplace(contents: &str, root: &Path) -> Result<Marketplace, String> {
    let raw: RawCatalog = serde_json::from_str(contents)
        .map_err(|e| format!("marketplace catalog is not valid JSON: {e}"))?;
    let name = raw
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| "marketplace catalog is missing `name`".to_string())?;
    validate_marketplace_name(&name)?;
    let plugins = raw
        .plugins
        .ok_or_else(|| "marketplace catalog is missing `plugins`".to_string())?;
    let metadata = raw.metadata.unwrap_or_default();
    let plugin_root = metadata.plugin_root.as_deref().map(str::trim);
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, item) in plugins.into_iter().enumerate() {
        match parse_entry(item, root, plugin_root) {
            Ok(entry) => {
                if seen.insert(entry.name.clone()) {
                    entries.push(entry);
                } else {
                    errors.push(format!("plugin `{}` is listed twice", entry.name));
                }
            }
            Err(why) => errors.push(format!("plugins[{index}]: {why}")),
        }
    }
    Ok(Marketplace {
        name,
        display_name: raw
            .interface
            .and_then(|i| i.display_name)
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty()),
        description: raw
            .description
            .or(metadata.description)
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty()),
        owner: raw.owner.and_then(|o| o.name),
        entries,
        errors,
    })
}

/// One catalog entry.
fn parse_entry(
    item: &RawValue,
    root: &Path,
    plugin_root: Option<&str>,
) -> Result<MarketplaceEntry, String> {
    let raw: RawEntry =
        serde_json::from_str(item.get()).map_err(|_| "expected an object".to_string())?;
    let name = raw
        .name
        .map(|n| n.trim().to_string())
        .ok_or_else(|| "missing `name`".to_string())?;
    validate_plugin_name(&name)?;
    let source = raw
        .source
        .ok_or_else(|| format!("plugin `{name}` is missing `source`"))?;
    let source =
        parse_source(source, root, plugin_root).map_err(|why| format!("plugin `{name}`: {why}"))?;
    let author = raw.author.and_then(|raw| {
        #[derive(Deserialize)]
        struct Author {
            #[serde(default)]
            name: Option<String>,
        }
        text(Some(raw)).or_else(|| {
            serde_json::from_str::<Author>(raw.get())
                .ok()
                .and_then(|a| a.name)
        })
    });
    let keywords = raw
        .keywords
        .and_then(|raw| serde_json::from_str::<Vec<String>>(raw.get()).ok())
        .unwrap_or_default();
    Ok(MarketplaceEntry {
        name,
        source,
        display_name: text(raw.display_name),
        description: text(raw.description),
        version: text(raw.version),
        author,
        category: text(raw.category),
        homepage: text(raw.homepage),
        keywords,
        raw: item.get().to_string(),
    })
}

/// An entry's `source`.
fn parse_source(
    raw: &RawValue,
    root: &Path,
    plugin_root: Option<&str>,
) -> Result<EntrySource, String> {
    if let Ok(path) = serde_json::from_str::<String>(raw.get()) {
        return local_source(&path, root, plugin_root).map(EntrySource::Local);
    }
    let fields: BTreeMap<String, &RawValue> = serde_json::from_str(raw.get())
        .map_err(|_| "`source` must be a path or an object".to_string())?;
    let field = |key: &str| text(fields.get(key).copied());
    let kind = field("source").ok_or_else(|| "`source` object is missing `source`".to_string())?;
    match kind.as_str() {
        "local" => {
            let path = field("path").ok_or_else(|| "a local source needs a `path`".to_string())?;
            local_source(&path, root, None).map(EntrySource::Local)
        }
        "github" => {
            let repo = field("repo").ok_or_else(|| "a github source needs a `repo`".to_string())?;
            let url = github_url(&repo).ok_or_else(|| format!("`{repo}` is not an owner/repo"))?;
            Ok(EntrySource::Git {
                url,
                reference: field("ref"),
                sha: field("sha"),
                subdir: subdir(field("path"))?,
            })
        }
        "url" | "git" => {
            let url = field("url").ok_or_else(|| "a url source needs a `url`".to_string())?;
            Ok(EntrySource::Git {
                url: normalize_git_url(&url)?,
                reference: field("ref"),
                sha: field("sha"),
                subdir: subdir(field("path"))?,
            })
        }
        "git-subdir" => {
            let url =
                field("url").ok_or_else(|| "a git-subdir source needs a `url`".to_string())?;
            let path = subdir(field("path"))?
                .ok_or_else(|| "a git-subdir source needs a `path` below the root".to_string())?;
            Ok(EntrySource::Git {
                url: normalize_git_url(&url)?,
                reference: field("ref"),
                sha: field("sha"),
                subdir: Some(path),
            })
        }
        other => Ok(EntrySource::Unsupported(other.to_string())),
    }
}

/// A folder inside the marketplace: `.`/`./` for the root, `./x`, or a bare
/// `x` (under `metadata.pluginRoot` when the catalog sets one). Never `..`,
/// never absolute.
fn local_source(path: &str, root: &Path, plugin_root: Option<&str>) -> Result<PathBuf, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("`source` path is empty".to_string());
    }
    if path.contains('\\') {
        return Err(format!("`{path}` contains a backslash"));
    }
    let (base, relative) = match path.strip_prefix("./") {
        Some(rest) => (root.to_path_buf(), rest),
        None if path == "." => (root.to_path_buf(), ""),
        None => {
            let base = match plugin_root {
                Some(plugin_root) if !plugin_root.is_empty() => {
                    root.join(contained(plugin_root.trim_start_matches("./"))?)
                }
                _ => root.to_path_buf(),
            };
            (base, path)
        }
    };
    Ok(base.join(contained(relative)?))
}

/// `relative` as a path of plain names only.
fn contained(relative: &str) -> Result<PathBuf, String> {
    let relative = relative.trim_end_matches('/');
    let path = Path::new(relative);
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(format!("`{relative}` must stay inside the marketplace"));
    }
    Ok(path.to_path_buf())
}

/// A `git-subdir`/`url` `path`, `./` stripped, plain names only.
fn subdir(path: Option<String>) -> Result<Option<String>, String> {
    let Some(path) = path else {
        return Ok(None);
    };
    let path = path.trim_start_matches("./").trim_end_matches('/');
    if path.is_empty() || path == "." {
        return Ok(None);
    }
    contained(path)?;
    Ok(Some(path.to_string()))
}

/// `https://github.com/{owner}/{repo}.git` for an `owner/repo`.
#[must_use]
pub fn github_url(repo: &str) -> Option<String> {
    let repo = repo.trim().trim_end_matches('/');
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let mut parts = repo.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    let segment = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    (parts.next().is_none() && segment(owner) && segment(name))
        .then(|| format!("https://github.com/{owner}/{name}.git"))
}

/// A clone URL as git takes it: a GitHub `https://github.com/o/r` gains its
/// `.git`, an `owner/repo` becomes one, and `ssh://`, `git@host:path`,
/// `file://` and absolute paths are kept as written.
///
/// # Errors
/// Anything else.
pub fn normalize_git_url(url: &str) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/');
    if let Some(rest) = url.strip_prefix("https://github.com/") {
        return github_url(rest).ok_or_else(|| format!("invalid GitHub URL `{url}`"));
    }
    let known = ["https://", "http://", "ssh://", "git://", "file://"];
    if known.iter().any(|scheme| url.starts_with(scheme))
        || url.starts_with('/')
        || (url.starts_with("git@") && url.contains(':'))
    {
        return Ok(url.to_string());
    }
    github_url(url).ok_or_else(|| format!("invalid git URL `{url}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE_CATALOG: &str = r#"{
        "$schema": "https://anthropic.com/claude-code/marketplace.schema.json",
        "name": "claude-plugins-official",
        "description": "Directory of plugins",
        "owner": {"name": "Anthropic", "email": "x@y"},
        "plugins": [
            {"name": "code-review", "description": "Review code", "source": "./plugins/code-review",
             "author": {"name": "Anthropic"}, "category": "development"},
            {"name": "remote", "source": {"source": "url", "url": "https://github.com/acme/remote", "sha": "abc"}},
            {"name": "subdir", "source": {"source": "git-subdir", "url": "acme/tools", "path": "./plugins/sub", "ref": "main"}},
            {"name": "gh", "source": {"source": "github", "repo": "acme/gh"}},
            {"name": "xcode", "source": {"source": "command", "command": "x"}},
            {"name": "bad name", "source": "./x"},
            {"name": "escape", "source": "./../outside"},
            {"name": "code-review", "source": "./dup"}
        ]
    }"#;

    #[test]
    fn a_claude_catalog_parses_entry_by_entry() {
        let root = Path::new("/m");
        let market = parse_marketplace(CLAUDE_CATALOG, root).expect("valid");
        assert_eq!(market.name, "claude-plugins-official");
        assert_eq!(market.label(), "claude-plugins-official");
        assert_eq!(market.description.as_deref(), Some("Directory of plugins"));
        assert_eq!(market.owner.as_deref(), Some("Anthropic"));
        let names: Vec<&str> = market.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["code-review", "remote", "subdir", "gh", "xcode"]);
        assert_eq!(market.errors.len(), 3, "{:?}", market.errors);
        let review = market.entry("code-review").expect("entry");
        assert_eq!(
            review.source,
            EntrySource::Local(root.join("plugins/code-review"))
        );
        assert_eq!(review.author.as_deref(), Some("Anthropic"));
        assert_eq!(review.category.as_deref(), Some("development"));
        assert_eq!(
            market.entry("remote").expect("entry").source,
            EntrySource::Git {
                url: "https://github.com/acme/remote.git".to_string(),
                reference: None,
                sha: Some("abc".to_string()),
                subdir: None,
            }
        );
        assert_eq!(
            market.entry("subdir").expect("entry").source,
            EntrySource::Git {
                url: "https://github.com/acme/tools.git".to_string(),
                reference: Some("main".to_string()),
                sha: None,
                subdir: Some("plugins/sub".to_string()),
            }
        );
        assert_eq!(
            market.entry("gh").expect("entry").source,
            EntrySource::Git {
                url: "https://github.com/acme/gh.git".to_string(),
                reference: None,
                sha: None,
                subdir: None,
            }
        );
        assert_eq!(
            market.entry("xcode").expect("entry").source,
            EntrySource::Unsupported("command".to_string())
        );
    }

    #[test]
    fn a_codex_catalog_reads_its_display_name_and_local_objects() {
        let root = Path::new("/m");
        let market = parse_marketplace(
            r#"{"name": "openai-curated", "interface": {"displayName": "Codex official"},
                "plugins": [{"name": "linear", "source": {"source": "local", "path": "./plugins/linear"},
                             "policy": {"installation": "AVAILABLE"}, "category": "Productivity"}]}"#,
            root,
        )
        .expect("valid");
        assert_eq!(market.label(), "Codex official");
        assert_eq!(
            market.entries[0].source,
            EntrySource::Local(root.join("plugins/linear"))
        );
        assert_eq!(market.entries[0].category.as_deref(), Some("Productivity"));
    }

    #[test]
    fn bare_sources_resolve_under_the_plugin_root() {
        let market = parse_marketplace(
            r#"{"name": "m", "metadata": {"pluginRoot": "./plugins"},
                "plugins": [{"name": "a", "source": "a"}, {"name": "root", "source": "."}]}"#,
            Path::new("/m"),
        )
        .expect("valid");
        assert_eq!(
            market.entries[0].source,
            EntrySource::Local(PathBuf::from("/m/plugins/a"))
        );
        assert_eq!(
            market.entries[1].source,
            EntrySource::Local(PathBuf::from("/m"))
        );
    }

    #[test]
    fn a_catalog_without_a_name_or_plugins_is_refused() {
        assert!(parse_marketplace(r#"{"plugins": []}"#, Path::new("/m")).is_err());
        assert!(parse_marketplace(r#"{"name": "m"}"#, Path::new("/m")).is_err());
        assert!(
            parse_marketplace(r#"{"name": "bad name", "plugins": []}"#, Path::new("/m")).is_err()
        );
        assert!(parse_marketplace("not json", Path::new("/m")).is_err());
    }

    #[test]
    fn the_entry_keeps_its_own_json_to_stand_in_as_a_manifest() {
        let market = parse_marketplace(
            r#"{"name": "m", "plugins": [{"name": "a", "source": "./a", "strict": false, "skills": ["./s"]}]}"#,
            Path::new("/m"),
        )
        .expect("valid");
        assert!(market.entries[0].raw.contains(r#""skills": ["./s"]"#));
    }

    #[test]
    fn git_urls_normalize_the_way_git_takes_them() {
        assert_eq!(
            normalize_git_url("https://github.com/acme/tools/").as_deref(),
            Ok("https://github.com/acme/tools.git")
        );
        assert_eq!(
            normalize_git_url("acme/tools").as_deref(),
            Ok("https://github.com/acme/tools.git")
        );
        for kept in [
            "https://gitlab.com/team/plugins.git",
            "git@github.com:acme/tools.git",
            "ssh://git@host/x.git",
            "file:///srv/repo.git",
            "/srv/repo",
        ] {
            assert_eq!(normalize_git_url(kept).as_deref(), Ok(kept), "{kept}");
        }
        assert!(normalize_git_url("just words").is_err());
    }

    #[test]
    fn catalog_paths_lead_back_to_their_root() {
        assert_eq!(
            catalog_root(Path::new("/m/.claude-plugin/marketplace.json")),
            Some(PathBuf::from("/m"))
        );
        assert_eq!(
            catalog_root(Path::new("/m/.agents/plugins/marketplace.json")),
            Some(PathBuf::from("/m"))
        );
        assert_eq!(catalog_root(Path::new("/m/marketplace.json")), None);
    }

    #[test]
    fn the_codex_catalog_outranks_the_claude_one() {
        let tmp = tempfile::tempdir().expect("tmp");
        for relative in [CATALOG_PATHS[1], CATALOG_PATHS[0]] {
            let path = tmp.path().join(relative);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            std::fs::write(&path, "{}").expect("write");
        }
        assert_eq!(
            find_catalog(tmp.path()),
            Some(tmp.path().join(CATALOG_PATHS[0]))
        );
    }

    #[test]
    fn sources_label_themselves_for_the_detail_page() {
        let root = Path::new("/m");
        assert_eq!(
            EntrySource::Local(root.join("plugins/a")).label(root),
            "./plugins/a"
        );
        assert_eq!(
            EntrySource::Git {
                url: "https://github.com/acme/tools.git".to_string(),
                reference: Some("v2".to_string()),
                sha: None,
                subdir: Some("plugins/a".to_string()),
            }
            .label(root),
            "git · acme/tools · plugins/a @ v2"
        );
        assert_eq!(
            EntrySource::Unsupported("npm".to_string()).label(root),
            "npm (not supported)"
        );
    }
}
