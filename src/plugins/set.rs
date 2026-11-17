//! The session's plugins: every installed plugin that is on, loaded — what
//! the skills and agents walks, the hooks layers and the MCP manager take
//! their plugin share from (`docs/plugins.md` *When a change takes effect*).

use super::components::{LoadedPlugin, load_plugin};
use super::id::PluginId;
use super::state::PluginsFile;
use super::store::PluginPaths;
use crate::skills::SkillMetadata;
use crate::subagents::AgentDefinition;

/// The enabled plugins, loaded, in id order.
#[derive(Debug, Clone, Default)]
pub struct PluginSet {
    pub plugins: Vec<LoadedPlugin>,
    /// Plugins that are on but did not load, each with why.
    pub failed: Vec<(PluginId, String)>,
}

impl PluginSet {
    /// Load every enabled plugin `file` records. A plugin that will not load
    /// costs only itself. Only one plugin of a manifest `name` loads — the
    /// first in id order: a second (one name installed from two
    /// marketplaces) would list every `plugin:skill` twice and run its hooks
    /// and servers under the same `Plugin lint` label and `plugin:lint:*`
    /// names, so it contributes nothing at all and is a failure that says
    /// whose the name is (Claude Code's rule: only one registers).
    #[must_use]
    pub fn load(file: &PluginsFile, paths: &PluginPaths) -> Self {
        let mut set = Self::default();
        for (id, record) in file.installed() {
            if !record.enabled {
                continue;
            }
            match load_plugin(
                &record.root,
                &id,
                &paths.data_dir(&id),
                record.entry.as_deref(),
            ) {
                Ok(plugin) => match set
                    .plugins
                    .iter()
                    .find(|first| first.namespace() == plugin.namespace())
                {
                    Some(first) => {
                        let why = format!(
                            "its name `{}` is already {}'s — only one plugin of a name loads",
                            plugin.namespace(),
                            first.id
                        );
                        set.failed.push((id, why));
                    }
                    None => set.plugins.push(plugin),
                },
                Err(why) => set.failed.push((id, why)),
            }
        }
        set
    }

    /// Every plugin's skills and commands.
    #[must_use]
    pub fn skills(&self) -> Vec<SkillMetadata> {
        self.plugins
            .iter()
            .flat_map(|plugin| plugin.skills.iter().cloned())
            .collect()
    }

    /// Every plugin's subagent types.
    #[must_use]
    pub fn agents(&self) -> Vec<AgentDefinition> {
        self.plugins
            .iter()
            .flat_map(|plugin| plugin.agents.iter().cloned())
            .collect()
    }

    /// Every problem, one line each, led by its plugin's id: those that did
    /// not load (a name two plugins share among them), then each loaded
    /// one's component errors.
    #[must_use]
    pub fn errors(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .failed
            .iter()
            .map(|(id, why)| format!("{id}: {why}"))
            .collect();
        for plugin in &self.plugins {
            out.extend(
                plugin
                    .errors
                    .iter()
                    .map(|error| format!("{}: {error}", plugin.id)),
            );
        }
        out
    }

    /// Why the session left the enabled plugin `id` off, when it did.
    #[must_use]
    pub fn failure(&self, id: &PluginId) -> Option<&str> {
        self.failed
            .iter()
            .find(|(failed, _)| failed == id)
            .map(|(_, why)| why.as_str())
    }

    /// The loaded plugin `id`.
    #[must_use]
    pub fn get(&self, id: &PluginId) -> Option<&LoadedPlugin> {
        self.plugins.iter().find(|plugin| &plugin.id == id)
    }

    /// Is no plugin loaded?
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::state::InstalledRecord;
    use super::*;

    fn write(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, contents).expect("write");
    }

    fn plugin(dir: &Path, name: &str, skill: &str) {
        write(
            dir,
            ".claude-plugin/plugin.json",
            &format!(r#"{{"name": "{name}"}}"#),
        );
        write(
            dir,
            &format!("skills/{skill}/SKILL.md"),
            "---\ndescription: d\n---\n",
        );
        write(
            dir,
            "agents/helper.md",
            "---\ndescription: Helps.\n---\nHelp.",
        );
    }

    fn record(root: &Path, enabled: bool) -> InstalledRecord {
        InstalledRecord {
            enabled,
            version: None,
            root: root.to_path_buf(),
            entry: None,
        }
    }

    #[test]
    fn only_enabled_plugins_load_and_a_broken_one_costs_only_itself() {
        let tmp = tempfile::tempdir().expect("tmp");
        let on = tmp.path().join("on");
        let off = tmp.path().join("off");
        plugin(&on, "lint", "fix");
        plugin(&off, "fmt", "run");
        let mut file = PluginsFile::default();
        file.plugins.insert("lint@m".to_string(), record(&on, true));
        file.plugins
            .insert("fmt@m".to_string(), record(&off, false));
        file.plugins.insert(
            "gone@m".to_string(),
            record(&tmp.path().join("missing"), true),
        );
        let set = PluginSet::load(&file, &PluginPaths::under(tmp.path()));
        assert_eq!(set.plugins.len(), 1);
        assert_eq!(
            set.skills()
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            ["lint:fix"]
        );
        assert_eq!(
            set.agents()
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            ["lint:helper"]
        );
        assert_eq!(set.failed.len(), 1);
        assert!(
            set.errors()[0].starts_with("gone@m: "),
            "{:?}",
            set.errors()
        );
        assert!(set.get(&PluginId::new("lint", "m")).is_some());
    }

    #[test]
    fn a_name_two_plugins_share_loads_only_the_first_and_nothing_of_the_second() {
        let tmp = tempfile::tempdir().expect("tmp");
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        plugin(&a, "lint", "fix");
        plugin(&b, "lint", "fix");
        // The second one's hooks and servers would run under the same
        // `Plugin lint` label and the same `plugin:lint:*` server names.
        write(
            &b,
            "hooks/hooks.json",
            r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "true"}]}]}}"#,
        );
        write(&b, ".mcp.json", r#"{"lsp": {"command": "lsp"}}"#);
        let mut file = PluginsFile::default();
        file.plugins
            .insert("lint@alpha".to_string(), record(&a, true));
        file.plugins
            .insert("lint@beta".to_string(), record(&b, true));
        let set = PluginSet::load(&file, &PluginPaths::under(tmp.path()));
        assert_eq!(
            set.plugins.iter().map(|p| p.id.key()).collect::<Vec<_>>(),
            ["lint@alpha"],
            "the second plugin of a name contributes nothing — no hooks, no servers"
        );
        assert_eq!(set.skills().len(), 1);
        assert_eq!(set.skills()[0].dir, a.join("skills/fix"));
        assert_eq!(
            set.failed,
            [(
                PluginId::new("lint", "beta"),
                "its name `lint` is already lint@alpha's — only one plugin of a name loads"
                    .to_string()
            )]
        );
        assert_eq!(
            set.errors(),
            [
                "lint@beta: its name `lint` is already lint@alpha's — only one plugin of a name loads"
            ]
        );
    }

    #[test]
    fn a_recorded_entry_stands_in_for_a_missing_manifest() {
        let tmp = tempfile::tempdir().expect("tmp");
        let root = tmp.path().join("bare");
        write(&root, "extra/one/SKILL.md", "---\ndescription: One.\n---\n");
        let mut file = PluginsFile::default();
        let mut bare = record(&root, true);
        bare.entry =
            Some(r#"{"name": "bare", "source": "./bare", "skills": ["./extra"]}"#.to_string());
        file.plugins.insert("bare@m".to_string(), bare);
        let set = PluginSet::load(&file, &PluginPaths::under(tmp.path()));
        assert_eq!(set.skills()[0].name, "bare:one");
    }
}
