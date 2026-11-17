//! What the `/plugins` page's Add field accepts as a marketplace source
//! (`docs/plugins.md` *Adding one*) — and how `plugins.json` remembers it.
//!
//! Codex's grammar: `owner/repo` (a GitHub repository, `#ref` or `@ref`
//! optional), a git URL (`https://`, `http://`, `ssh://`, `git@host:path`,
//! `#ref` optional), or a local folder (absolute, `./`, `../`, `~/`) — the
//! catalog file itself accepted too, since that is what a user has open.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::marketplace::{catalog_root, github_shorthand, github_url};

/// A marketplace's origin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum MarketplaceSource {
    /// A git repository, cloned into the config home.
    Git {
        url: String,
        #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
        reference: Option<String>,
    },
    /// A folder read where it is.
    Directory { path: PathBuf },
}

impl MarketplaceSource {
    /// Parse what the user typed. `cwd` resolves a relative folder and
    /// `home` a `~/` one.
    ///
    /// # Errors
    /// The grammar, said plainly — the field shows it under itself.
    pub fn parse(input: &str, cwd: &Path, home: Option<&Path>) -> Result<Self, String> {
        let input = input.trim();
        if input.is_empty() {
            return Err("Enter owner/repo, a git URL, or a local folder".to_string());
        }
        if is_local_path(input) {
            if input.contains('#') && !Path::new(input).exists() {
                return Err("a ref (`#…`) works with a git source, not a folder".to_string());
            }
            let path = expand_home(input, home)?;
            let path = if path.is_absolute() {
                path
            } else {
                cwd.join(path)
            };
            let path = normalize(&path);
            let path = catalog_root(&path).unwrap_or(path);
            return Ok(Self::Directory { path });
        }
        let (base, reference) = split_ref(input);
        let is_url = ["https://", "http://", "ssh://", "git://"]
            .iter()
            .any(|scheme| base.starts_with(scheme))
            || (base.starts_with("git@") && base.contains(':'));
        if is_url {
            let url = super::marketplace::normalize_git_url(base)?;
            return Ok(Self::Git { url, reference });
        }
        match github_url(base) {
            Some(url) => Ok(Self::Git { url, reference }),
            None => Err(format!(
                "`{input}` is not owner/repo, a git URL, or a local folder"
            )),
        }
    }

    /// How the page names it: `github · acme/tools`, `git · https://…`,
    /// `folder · ~/src/market`.
    #[must_use]
    pub fn label(&self, home: Option<&Path>) -> String {
        match self {
            Self::Git { url, reference } => {
                let mut label = match github_shorthand(url) {
                    Some(short) => format!("github · {short}"),
                    None => format!("git · {url}"),
                };
                if let Some(reference) = reference {
                    label.push_str(&format!(" @ {reference}"));
                }
                label
            }
            Self::Directory { path } => format!("folder · {}", crate::ui::display_cwd(path, home)),
        }
    }

    /// The GitHub organisation a git source belongs to — what a reserved
    /// marketplace name is checked against.
    #[must_use]
    pub fn github_owner(&self) -> Option<String> {
        let Self::Git { url, .. } = self else {
            return None;
        };
        github_shorthand(url).and_then(|short| short.split('/').next().map(str::to_string))
    }

    /// Is this a git source (can it be updated)?
    #[must_use]
    pub const fn is_git(&self) -> bool {
        matches!(self, Self::Git { .. })
    }
}

/// Does `input` name a folder rather than a repository?
fn is_local_path(input: &str) -> bool {
    input.starts_with('/')
        || input.starts_with("./")
        || input.starts_with("../")
        || input.starts_with("~/")
        || matches!(input, "." | ".." | "~")
}

/// `~` and `~/…` against `home`.
fn expand_home(input: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    if input == "~" || input.starts_with("~/") {
        let home = home.ok_or_else(|| "no home directory to expand `~` against".to_string())?;
        return Ok(home.join(input.trim_start_matches('~').trim_start_matches('/')));
    }
    Ok(PathBuf::from(input))
}

/// `.` and `..` folded lexically, so the stored path is the one the user
/// meant even before it exists.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// A `#ref` suffix, else (for an `owner/repo`) an `@ref` one.
fn split_ref(input: &str) -> (&str, Option<String>) {
    if let Some((base, reference)) = input.rsplit_once('#') {
        let reference = reference.trim();
        return (base, (!reference.is_empty()).then(|| reference.to_string()));
    }
    let is_url = input.contains("://") || input.starts_with("git@");
    if !is_url && let Some((base, reference)) = input.rsplit_once('@') {
        let reference = reference.trim();
        return (base, (!reference.is_empty()).then(|| reference.to_string()));
    }
    (input, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Result<MarketplaceSource, String> {
        MarketplaceSource::parse(input, Path::new("/work"), Some(Path::new("/home/u")))
    }

    fn git(url: &str, reference: Option<&str>) -> MarketplaceSource {
        MarketplaceSource::Git {
            url: url.to_string(),
            reference: reference.map(str::to_string),
        }
    }

    #[test]
    fn owner_repo_is_a_github_repository() {
        assert_eq!(
            parse("anthropics/claude-plugins-official"),
            Ok(git(
                "https://github.com/anthropics/claude-plugins-official.git",
                None
            ))
        );
        assert_eq!(
            parse("acme/tools#v2"),
            Ok(git("https://github.com/acme/tools.git", Some("v2")))
        );
        assert_eq!(
            parse("acme/tools@main"),
            Ok(git("https://github.com/acme/tools.git", Some("main")))
        );
    }

    #[test]
    fn git_urls_are_kept_with_their_ref_split_off() {
        assert_eq!(
            parse("https://github.com/acme/tools"),
            Ok(git("https://github.com/acme/tools.git", None))
        );
        assert_eq!(
            parse("https://gitlab.com/team/plugins.git#stable"),
            Ok(git("https://gitlab.com/team/plugins.git", Some("stable")))
        );
        assert_eq!(
            parse("git@github.com:acme/tools.git"),
            Ok(git("git@github.com:acme/tools.git", None))
        );
    }

    #[test]
    fn folders_resolve_against_the_cwd_and_home() {
        let dir = |p: &str| {
            Ok(MarketplaceSource::Directory {
                path: PathBuf::from(p),
            })
        };
        assert_eq!(parse("./market"), dir("/work/market"));
        assert_eq!(parse("../market/"), dir("/market"));
        assert_eq!(parse("~/src/market"), dir("/home/u/src/market"));
        assert_eq!(parse("/abs/market"), dir("/abs/market"));
        assert_eq!(parse("."), dir("/work"));
    }

    #[test]
    fn the_catalog_file_itself_names_its_root() {
        assert_eq!(
            parse("/abs/market/.claude-plugin/marketplace.json"),
            Ok(MarketplaceSource::Directory {
                path: PathBuf::from("/abs/market")
            })
        );
        assert_eq!(
            parse("./m/.agents/plugins/marketplace.json"),
            Ok(MarketplaceSource::Directory {
                path: PathBuf::from("/work/m")
            })
        );
    }

    #[test]
    fn anything_else_is_refused_with_the_grammar() {
        for bad in ["", "   ", "just-a-word", "a/b/c", "file name.txt"] {
            assert!(parse(bad).is_err(), "{bad:?} must be refused");
        }
        assert!(parse("").expect_err("empty").contains("owner/repo"));
    }

    #[test]
    fn the_source_labels_and_owner_read_back() {
        let source = git("https://github.com/acme/tools.git", Some("v2"));
        assert_eq!(source.label(None), "github · acme/tools @ v2");
        assert_eq!(source.github_owner().as_deref(), Some("acme"));
        assert!(source.is_git());
        let folder = MarketplaceSource::Directory {
            path: PathBuf::from("/home/u/m"),
        };
        assert_eq!(folder.label(Some(Path::new("/home/u"))), "folder · ~/m");
        assert_eq!(folder.github_owner(), None);
    }

    #[test]
    fn the_stored_form_is_tagged_by_kind() {
        let json = serde_json::to_string(&git("https://x/y.git", Some("main"))).expect("json");
        assert_eq!(
            json,
            r#"{"kind":"git","url":"https://x/y.git","ref":"main"}"#
        );
        let back: MarketplaceSource = serde_json::from_str(&json).expect("parse");
        assert_eq!(back, git("https://x/y.git", Some("main")));
        let dir: MarketplaceSource =
            serde_json::from_str(r#"{"kind":"directory","path":"/m"}"#).expect("parse");
        assert_eq!(
            dir,
            MarketplaceSource::Directory {
                path: PathBuf::from("/m")
            }
        );
    }
}
