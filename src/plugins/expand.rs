//! The plugin placeholders: `${CLAUDE_PLUGIN_ROOT}`/`${PLUGIN_ROOT}` and
//! `${CLAUDE_PLUGIN_DATA}`/`${PLUGIN_DATA}` (`docs/plugins.md`
//! *Placeholders*).
//!
//! Claude Code spells them with its name, the Agent Plugins standard without
//! it; a plugin written for either loads here, so both spellings mean the
//! same two folders. Expansion is the standard's: one pass, no recursion, and
//! nothing else — a `${HOME}` or an unknown `${…}` is left exactly as written
//! for whatever reads the text next (the MCP manager expands the process
//! environment itself).

use std::path::{Path, PathBuf};

/// The two folders a plugin's placeholders name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginVars {
    /// The plugin's root: its installed copy, or its folder when loaded in
    /// place.
    pub root: PathBuf,
    /// Its persistent data folder, kept across updates.
    pub data: PathBuf,
}

/// The placeholders that name the root, in the order the scan tries them.
const ROOT_PLACEHOLDERS: [&str; 2] = ["${CLAUDE_PLUGIN_ROOT}", "${PLUGIN_ROOT}"];
/// The placeholders that name the data folder.
const DATA_PLACEHOLDERS: [&str; 2] = ["${CLAUDE_PLUGIN_DATA}", "${PLUGIN_DATA}"];

/// The variables exported to every process a plugin starts — both
/// spellings, so a script written for either reads its own.
pub const ROOT_ENV: [&str; 2] = ["CLAUDE_PLUGIN_ROOT", "PLUGIN_ROOT"];
/// The data folder's variables.
pub const DATA_ENV: [&str; 2] = ["CLAUDE_PLUGIN_DATA", "PLUGIN_DATA"];

impl PluginVars {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>, data: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            data: data.into(),
        }
    }

    /// `text` with every placeholder replaced, in a single left-to-right
    /// pass: a root path that itself contains `${PLUGIN_DATA}` is not
    /// expanded again.
    #[must_use]
    pub fn expand(&self, text: &str) -> String {
        if !text.contains("${") {
            return text.to_string();
        }
        let root = self.root.display().to_string();
        let data = self.data.display().to_string();
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find("${") {
            out.push_str(&rest[..at]);
            let tail = &rest[at..];
            let hit = ROOT_PLACEHOLDERS
                .iter()
                .map(|p| (*p, root.as_str()))
                .chain(DATA_PLACEHOLDERS.iter().map(|p| (*p, data.as_str())))
                .find(|(placeholder, _)| tail.starts_with(placeholder));
            match hit {
                Some((placeholder, value)) => {
                    out.push_str(value);
                    rest = &tail[placeholder.len()..];
                }
                None => {
                    out.push_str("${");
                    rest = &tail[2..];
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// The four variables, set **last** on a plugin's process so a plugin
    /// cannot point another plugin's — or its own — at a different folder
    /// (the Agent Plugins standard's order).
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        let root = self.root.display().to_string();
        let data = self.data.display().to_string();
        ROOT_ENV
            .iter()
            .map(|name| ((*name).to_string(), root.clone()))
            .chain(
                DATA_ENV
                    .iter()
                    .map(|name| ((*name).to_string(), data.clone())),
            )
            .collect()
    }

    /// Does `path` name a file inside the plugin's root?
    #[must_use]
    pub fn owns(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars() -> PluginVars {
        PluginVars::new("/plugins/lint", "/data/lint-acme")
    }

    #[test]
    fn both_spellings_of_both_placeholders_expand() {
        let vars = vars();
        assert_eq!(
            vars.expand("${CLAUDE_PLUGIN_ROOT}/hooks/check.sh"),
            "/plugins/lint/hooks/check.sh"
        );
        assert_eq!(vars.expand("${PLUGIN_ROOT}/bin/x"), "/plugins/lint/bin/x");
        assert_eq!(
            vars.expand("--cache ${CLAUDE_PLUGIN_DATA}/c ${PLUGIN_DATA}"),
            "--cache /data/lint-acme/c /data/lint-acme"
        );
    }

    #[test]
    fn anything_else_is_left_exactly_as_written() {
        let vars = vars();
        for text in [
            "${HOME}/x",
            "$PLUGIN_ROOT",
            "${PLUGIN_ROOT",
            "plain",
            "${",
            "a ${UNKNOWN} b",
        ] {
            assert_eq!(vars.expand(text), text, "{text}");
        }
    }

    #[test]
    fn expansion_is_a_single_pass() {
        let vars = PluginVars::new("/odd/${PLUGIN_DATA}", "/data");
        assert_eq!(vars.expand("${PLUGIN_ROOT}"), "/odd/${PLUGIN_DATA}");
    }

    #[test]
    fn every_variable_is_exported_under_both_names() {
        let env = vars().env();
        let get = |name: &str| {
            env.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(get("CLAUDE_PLUGIN_ROOT"), Some("/plugins/lint"));
        assert_eq!(get("PLUGIN_ROOT"), Some("/plugins/lint"));
        assert_eq!(get("CLAUDE_PLUGIN_DATA"), Some("/data/lint-acme"));
        assert_eq!(get("PLUGIN_DATA"), Some("/data/lint-acme"));
    }
}
