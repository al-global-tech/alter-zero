//! Plugin and marketplace names, and the `name@marketplace` id that joins
//! them (`docs/plugins.md`).
//!
//! Three grammars, one per job:
//!
//! - [`validate_plugin_name`] / [`validate_marketplace_name`] — Claude Code's
//!   marketplace grammar (`[A-Za-z0-9._-]`, alphanumeric first, no `..`),
//!   which Codex's segment rule agrees with. Every name that becomes a path
//!   segment (`plugins/cache/<marketplace>/<plugin>/`) or a namespace
//!   (`plugin:skill`) passes through one of these, so a name can never climb
//!   out of the folder it names.
//! - [`validate_agent_plugins_name`] — the Agent Plugins standard's stricter
//!   rule, applied to a root `plugin.json` only.

use std::fmt;

/// The longest plugin or marketplace name accepted — the skill-name cap, so
/// a namespaced `plugin:skill` stays a name a listing can print whole.
pub const MAX_NAME_LEN: usize = 64;

/// The longest Agent Plugins name (the standard's `maxLength`).
pub const MAX_AGENT_PLUGINS_NAME_LEN: usize = 64;

/// One installed (or installable) plugin: its name and the marketplace it
/// comes from. Written `name@marketplace` — Claude Code's and Codex's key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PluginId {
    pub name: String,
    pub marketplace: String,
}

impl PluginId {
    #[must_use]
    pub fn new(name: impl Into<String>, marketplace: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            marketplace: marketplace.into(),
        }
    }

    /// Parse `name@marketplace`, splitting on the **last** `@` (Codex's
    /// `rsplit_once`) and validating both halves.
    ///
    /// # Errors
    /// Why the key was refused, naming it.
    pub fn parse(key: &str) -> Result<Self, String> {
        let Some((name, marketplace)) = key.rsplit_once('@') else {
            return Err(format!(
                "invalid plugin id `{key}`; expected <plugin>@<marketplace>"
            ));
        };
        validate_plugin_name(name).map_err(|why| format!("{why} in `{key}`"))?;
        validate_marketplace_name(marketplace).map_err(|why| format!("{why} in `{key}`"))?;
        Ok(Self::new(name, marketplace))
    }

    /// `name@marketplace`.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}@{}", self.name, self.marketplace)
    }

    /// The plugin's data folder name: the id with every character outside
    /// `[A-Za-z0-9_-]` turned into `-` (Claude Code's rule), so
    /// `lint@acme-tools` keeps its data in `lint-acme-tools/`.
    #[must_use]
    pub fn data_dir_name(&self) -> String {
        self.key()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.name, self.marketplace)
    }
}

/// The shared grammar of plugin and marketplace names, `what` naming which
/// one in the error.
fn validate_segment(name: &str, what: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err(format!("invalid {what}: must not be empty"));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(format!(
            "invalid {what}: longer than {MAX_NAME_LEN} characters"
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(format!(
            "invalid {what} `{name}`: only letters, digits, `.`, `_` and `-` are allowed"
        ));
    }
    if !name.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return Err(format!(
            "invalid {what} `{name}`: must start with a letter or a digit"
        ));
    }
    if name.contains("..") || name.ends_with('.') {
        return Err(format!(
            "invalid {what} `{name}`: dots must separate non-empty parts"
        ));
    }
    Ok(())
}

/// Is `name` usable as a plugin name — a path segment in the cache, and the
/// namespace of its skills and agents?
///
/// # Errors
/// The reason, naming the name.
pub fn validate_plugin_name(name: &str) -> Result<(), String> {
    validate_segment(name, "plugin name")
}

/// Is `name` usable as a marketplace name — the `@marketplace` half of an
/// id, and a folder under `plugins/marketplaces/`?
///
/// # Errors
/// The reason, naming the name.
pub fn validate_marketplace_name(name: &str) -> Result<(), String> {
    validate_segment(name, "marketplace name")
}

/// The Agent Plugins standard's name rule: 1–64 characters of `[a-z0-9.-]`,
/// alphanumeric at both ends, no `--` and no `..`.
///
/// # Errors
/// The standard's own wording of what to use instead.
pub fn validate_agent_plugins_name(name: &str) -> Result<(), String> {
    let refused = || {
        format!(
            "invalid Agent Plugins name `{name}`; use lowercase letters, numbers, dots, or hyphens"
        )
    };
    let ends_alnum =
        |c: Option<char>| c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let ok = !name.is_empty()
        && name.chars().count() <= MAX_AGENT_PLUGINS_NAME_LEN
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
        && ends_alnum(name.chars().next())
        && ends_alnum(name.chars().next_back())
        && !name.contains("--")
        && !name.contains("..");
    if ok { Ok(()) } else { Err(refused()) }
}

/// The marketplace names Claude Code and Codex keep for their own catalogs,
/// each with the GitHub organisation allowed to publish under it.
const RESERVED_MARKETPLACES: &[(&str, &str)] = &[
    // Claude Code's official, community and directory names.
    ("claude-code-marketplace", "anthropics"),
    ("claude-code-plugins", "anthropics"),
    ("claude-plugins-official", "anthropics"),
    ("anthropic-marketplace", "anthropics"),
    ("anthropic-plugins", "anthropics"),
    ("agent-skills", "anthropics"),
    ("anthropic-agent-skills", "anthropics"),
    ("life-sciences", "anthropics"),
    ("knowledge-work-plugins", "anthropics"),
    ("claude-for-legal", "anthropics"),
    ("claude-for-financial-services", "anthropics"),
    ("financial-services-plugins", "anthropics"),
    ("first-party-plugins", "anthropics"),
    ("claude-tag-plugins", "anthropics"),
    ("claude-community", "anthropics"),
    ("claude-plugins-community", "anthropics"),
    ("healthcare", "anthropics"),
    ("anthropic-plugin-directory", "anthropics"),
    ("claude-plugin-directory", "anthropics"),
    // Codex's curated, bundled and workspace catalogs.
    ("openai-curated", "openai"),
    ("openai-api-curated", "openai"),
    ("openai-bundled", "openai"),
    ("openai-bundled-alpha", "openai"),
    ("openai-primary-runtime", "openai"),
    ("openai-curated-remote", "openai"),
    ("created-by-me-remote", "openai"),
    ("workspace-directory", "openai"),
    ("workspace-shared-with-me", "openai"),
    ("workspace-shared-with-me-private", "openai"),
    ("workspace-shared-with-me-unlisted", "openai"),
];

/// The GitHub organisation a reserved marketplace name belongs to, or `None`
/// for an ordinary name. Compared case-insensitively, so `Claude-Plugins-Official`
/// is the same impersonation.
#[must_use]
pub fn reserved_owner(name: &str) -> Option<&'static str> {
    RESERVED_MARKETPLACES
        .iter()
        .find(|(reserved, _)| reserved.eq_ignore_ascii_case(name))
        .map(|(_, owner)| *owner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_parses_on_the_last_at_and_prints_back() {
        let id = PluginId::parse("code-review@claude-plugins-official").expect("valid");
        assert_eq!(id.name, "code-review");
        assert_eq!(id.marketplace, "claude-plugins-official");
        assert_eq!(id.key(), "code-review@claude-plugins-official");
        assert_eq!(id.to_string(), id.key());
    }

    #[test]
    fn an_id_without_an_at_or_with_an_empty_half_is_refused() {
        for key in ["plain", "@market", "plugin@", "a@b@c"] {
            assert!(PluginId::parse(key).is_err(), "{key} must be refused");
        }
    }

    #[test]
    fn a_name_is_letters_digits_dots_underscores_and_hyphens() {
        for good in ["lint", "code-review", "acme.tools", "My_Plugin2", "a"] {
            assert_eq!(validate_plugin_name(good), Ok(()), "{good}");
        }
        for bad in [
            "",
            "-lead",
            ".lead",
            "trail.",
            "a..b",
            "has space",
            "a/b",
            "a:b",
            "x@y",
        ] {
            assert!(validate_plugin_name(bad).is_err(), "{bad} must be refused");
        }
    }

    #[test]
    fn a_name_longer_than_the_cap_is_refused() {
        assert!(validate_plugin_name(&"a".repeat(MAX_NAME_LEN)).is_ok());
        assert!(validate_plugin_name(&"a".repeat(MAX_NAME_LEN + 1)).is_err());
    }

    #[test]
    fn a_name_can_never_climb_out_of_its_folder() {
        for bad in ["..", "../x", ".", "a\\b"] {
            assert!(
                validate_marketplace_name(bad).is_err(),
                "{bad} must be refused"
            );
        }
    }

    #[test]
    fn the_agent_plugins_rule_is_lowercase_with_alphanumeric_ends() {
        for good in ["my-plugin", "acme.tools", "lint3r", "a"] {
            assert_eq!(validate_agent_plugins_name(good), Ok(()), "{good}");
        }
        for bad in [
            "My-Plugin",
            "-start",
            "end-",
            "has--double",
            "too.many..dots",
            "",
            "under_score",
        ] {
            let err = validate_agent_plugins_name(bad).expect_err(bad);
            assert!(
                err.contains("lowercase letters, numbers, dots, or hyphens"),
                "{err}"
            );
        }
        assert!(validate_agent_plugins_name(&"a".repeat(65)).is_err());
    }

    #[test]
    fn the_data_folder_name_keeps_only_safe_characters() {
        assert_eq!(
            PluginId::new("lint", "acme-tools").data_dir_name(),
            "lint-acme-tools"
        );
        assert_eq!(
            PluginId::new("acme.tools", "team.market").data_dir_name(),
            "acme-tools-team-market"
        );
    }

    #[test]
    fn reserved_names_belong_to_their_publishers_case_insensitively() {
        assert_eq!(
            reserved_owner("claude-plugins-official"),
            Some("anthropics")
        );
        assert_eq!(
            reserved_owner("Claude-Plugins-Official"),
            Some("anthropics")
        );
        assert_eq!(reserved_owner("openai-curated"), Some("openai"));
        assert_eq!(reserved_owner("acme-tools"), None);
    }
}
