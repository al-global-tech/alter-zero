//! What the `/plugins` page browses (`docs/plugins.md` *The `/plugins`
//! page*): every marketplace, every plugin each lists and where it stands,
//! and the suggested catalogs — one snapshot the boundary builds and the
//! page's pure state reads, so the page never touches the disk.

use std::path::Path;

use super::components::{LoadedPlugin, load_plugin};
use super::id::PluginId;
use super::marketplace::{EntrySource, Marketplace, MarketplaceEntry, find_catalog};
use super::set::PluginSet;
use super::source::MarketplaceSource;
use super::state::PluginsFile;
use super::store::{PluginPaths, read_marketplace};

/// The public catalogs the Add tab offers, each one Enter away: the two
/// ecosystems' own (`docs/plugins.md` *Adding one*).
pub const SUGGESTED_MARKETPLACES: [(&str, &str); 2] = [
    (
        "anthropics/claude-plugins-official",
        "Claude Code's plugin directory",
    ),
    ("openai/plugins", "Codex's curated plugins"),
];

/// How a marketplace reached this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketplaceKind {
    /// Added from a git repository — updatable (Ctrl+U) and removable.
    Git,
    /// Added from a local folder — removable, always current.
    Folder,
    /// The project's own catalog, listed without being added.
    Project,
}

/// One marketplace as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogMarketplace {
    pub name: String,
    /// Its tab's label.
    pub label: String,
    /// Where it comes from, said for the header (`github · acme/tools`).
    pub source: String,
    pub kind: MarketplaceKind,
    /// Why its catalog could not be read, when it could not.
    pub error: Option<String>,
}

/// Where one plugin stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginState {
    /// Listed, not installed.
    Available,
    /// Installed and on.
    Enabled,
    /// Installed and off.
    Disabled,
    /// Listed, but its source is one this build cannot install (`npm`, …).
    Unsupported(String),
    /// Installed, but it no longer loads — with why.
    Broken(String),
}

impl PluginState {
    /// Is it installed (on, off or broken)?
    #[must_use]
    pub const fn installed(&self) -> bool {
        matches!(self, Self::Enabled | Self::Disabled | Self::Broken(_))
    }
}

/// A plugin's components, as its detail page lists them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComponentSummary {
    pub skills: Vec<String>,
    pub commands: Vec<String>,
    pub agents: Vec<String>,
    /// Each hook event and how many handlers it has.
    pub hooks: Vec<(String, usize)>,
    pub servers: Vec<String>,
    /// What did not load, one line each.
    pub problems: Vec<String>,
}

impl ComponentSummary {
    /// The summary of a loaded plugin.
    #[must_use]
    pub fn of(plugin: &LoadedPlugin) -> Self {
        let named = |command: bool| {
            plugin
                .skills
                .iter()
                .filter(|skill| skill.plugin.as_ref().is_some_and(|o| o.command) == command)
                .map(|skill| skill.name.clone())
                .collect()
        };
        Self {
            skills: named(false),
            commands: named(true),
            agents: plugin
                .agents
                .iter()
                .map(|agent| agent.name.clone())
                .collect(),
            hooks: plugin.hook_counts(),
            servers: plugin.server_names(),
            problems: plugin.errors.clone(),
        }
    }
}

/// One plugin as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogPlugin {
    pub name: String,
    pub marketplace: String,
    pub display_name: Option<String>,
    /// The row's one-line description.
    pub summary: Option<String>,
    /// The detail page's whole description.
    pub description: Option<String>,
    pub version: Option<String>,
    pub author: Option<String>,
    pub category: Option<String>,
    pub keywords: Vec<String>,
    pub homepage: Option<String>,
    pub state: PluginState,
    /// Where it installs from, said (`./plugins/lint`, `git · acme/lint`).
    pub source: String,
    /// The detail page's `Format` row, when known.
    pub format: Option<String>,
    /// Its components, when they can be read — an installed plugin's, or a
    /// local source's; `None` for a git source not yet fetched.
    pub components: Option<ComponentSummary>,
}

impl CatalogPlugin {
    /// `name@marketplace`.
    #[must_use]
    pub fn id(&self) -> PluginId {
        PluginId::new(&self.name, &self.marketplace)
    }

    /// The name the page shows: the display name, else the name.
    #[must_use]
    pub fn title(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.name)
    }
}

/// A suggested marketplace on the Add tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// What the Add field would take — `owner/repo`.
    pub source: String,
    pub description: String,
    /// Already added under this name.
    pub added: Option<String>,
}

/// Everything the page browses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginCatalog {
    pub marketplaces: Vec<CatalogMarketplace>,
    pub plugins: Vec<CatalogPlugin>,
    pub suggestions: Vec<Suggestion>,
}

impl PluginCatalog {
    /// The plugin `id`.
    #[must_use]
    pub fn plugin(&self, id: &PluginId) -> Option<&CatalogPlugin> {
        self.plugins
            .iter()
            .find(|plugin| plugin.name == id.name && plugin.marketplace == id.marketplace)
    }

    /// The marketplace `name`.
    #[must_use]
    pub fn marketplace(&self, name: &str) -> Option<&CatalogMarketplace> {
        self.marketplaces.iter().find(|m| m.name == name)
    }

    /// How many plugins are installed.
    #[must_use]
    pub fn installed_count(&self) -> usize {
        self.plugins.iter().filter(|p| p.state.installed()).count()
    }
}

/// The marketplace a catalog at `root` describes, with the plugins it lists
/// folded against what `file` says is installed.
fn listed_plugins(
    marketplace: &Marketplace,
    root: &Path,
    file: &PluginsFile,
    paths: &PluginPaths,
    set: &PluginSet,
) -> Vec<CatalogPlugin> {
    marketplace
        .entries
        .iter()
        .map(|entry| catalog_plugin(&marketplace.name, entry, root, file, paths, set))
        .collect()
}

/// One entry, as the page shows it: an installed plugin loaded from its
/// installed root, a local one from its folder (so its components and its
/// manifest's description show before installing), a git one from what the
/// entry says.
fn catalog_plugin(
    marketplace: &str,
    entry: &MarketplaceEntry,
    root: &Path,
    file: &PluginsFile,
    paths: &PluginPaths,
    set: &PluginSet,
) -> CatalogPlugin {
    let id = PluginId::new(&entry.name, marketplace);
    let data = paths.data_dir(&id);
    let installed = file.plugin(&id);
    let loaded = match (installed, &entry.source) {
        (Some(record), _) => Some(load_plugin(
            &record.root,
            &id,
            &data,
            record.entry.as_deref().or(Some(&entry.raw)),
        )),
        (None, EntrySource::Local(path)) => Some(load_plugin(path, &id, &data, Some(&entry.raw))),
        (None, _) => None,
    };
    let state = match (installed, &entry.source, &loaded) {
        (Some(record), _, loaded) => {
            let problem = loaded.as_ref().and_then(|l| l.as_ref().err());
            installed_state(&id, record.enabled, problem.map(String::as_str), set)
        }
        (None, EntrySource::Unsupported(kind), _) => PluginState::Unsupported(kind.clone()),
        (None, _, _) => PluginState::Available,
    };
    let plugin = loaded.and_then(Result::ok);
    let manifest = plugin.as_ref().map(|p| &p.manifest);
    CatalogPlugin {
        name: entry.name.clone(),
        marketplace: marketplace.to_string(),
        display_name: entry
            .display_name
            .clone()
            .or_else(|| manifest.and_then(|m| m.display_name.clone())),
        summary: entry
            .description
            .clone()
            .or_else(|| manifest.and_then(|m| m.summary().map(str::to_string))),
        description: manifest
            .and_then(|m| m.description.clone())
            .or_else(|| entry.description.clone()),
        version: installed
            .and_then(|r| r.version.clone())
            .or_else(|| manifest.and_then(|m| m.version.clone()))
            .or_else(|| entry.version.clone()),
        author: entry
            .author
            .clone()
            .or_else(|| manifest.and_then(|m| m.author.clone())),
        category: entry
            .category
            .clone()
            .or_else(|| manifest.and_then(|m| m.category.clone())),
        keywords: if entry.keywords.is_empty() {
            manifest.map(|m| m.keywords.clone()).unwrap_or_default()
        } else {
            entry.keywords.clone()
        },
        homepage: entry
            .homepage
            .clone()
            .or_else(|| manifest.and_then(|m| m.homepage.clone())),
        state,
        source: entry.source.label(root),
        format: plugin.as_ref().map(|p| p.format.label().to_string()),
        components: plugin.as_ref().map(ComponentSummary::of),
    }
}

/// Where an installed plugin stands: `error` when it does not load — as
/// the page reads it, or as the session's `set` found when it is on (a
/// name another plugin already has) — else `enabled` or `disabled`. The
/// page never calls a plugin enabled that the session left off.
fn installed_state(
    id: &PluginId,
    enabled: bool,
    problem: Option<&str>,
    set: &PluginSet,
) -> PluginState {
    match (problem, enabled) {
        (Some(why), _) => PluginState::Broken(why.to_string()),
        (None, false) => PluginState::Disabled,
        (None, true) => match set.failure(id) {
            Some(why) => PluginState::Broken(why.to_string()),
            None => PluginState::Enabled,
        },
    }
}

/// Build the page's snapshot: every added marketplace (its catalog read
/// where it is), the project's own catalog at `project` when it has one,
/// every installed plugin whose marketplace is gone (so it can still be
/// removed), and the suggestions, each marked when already added. An
/// enabled plugin the session's `set` left off is shown as the error it is.
#[must_use]
pub fn build_catalog(
    file: &PluginsFile,
    paths: &PluginPaths,
    set: &PluginSet,
    project: Option<&Path>,
    home: Option<&Path>,
) -> PluginCatalog {
    let mut catalog = PluginCatalog::default();
    for (name, record) in &file.marketplaces {
        let kind = if record.source.is_git() {
            MarketplaceKind::Git
        } else {
            MarketplaceKind::Folder
        };
        let source = record.source.label(home);
        match read_marketplace(&record.root) {
            Ok(marketplace) => {
                catalog.marketplaces.push(CatalogMarketplace {
                    name: name.clone(),
                    label: marketplace.label().to_string(),
                    source,
                    kind,
                    error: None,
                });
                catalog.plugins.extend(listed_plugins(
                    &marketplace,
                    &record.root,
                    file,
                    paths,
                    set,
                ));
            }
            Err(error) => catalog.marketplaces.push(CatalogMarketplace {
                name: name.clone(),
                label: name.clone(),
                source,
                kind,
                error: Some(error),
            }),
        }
    }
    if let Some(project) = project
        && find_catalog(project).is_some()
        && let Ok(marketplace) = read_marketplace(project)
        && catalog.marketplace(&marketplace.name).is_none()
    {
        catalog.marketplaces.push(CatalogMarketplace {
            name: marketplace.name.clone(),
            label: format!("{} (this project)", marketplace.label()),
            source: format!("folder · {}", crate::ui::display_cwd(project, home)),
            kind: MarketplaceKind::Project,
            error: None,
        });
        catalog
            .plugins
            .extend(listed_plugins(&marketplace, project, file, paths, set));
    }
    for (id, record) in file.installed() {
        if catalog.plugin(&id).is_some() {
            continue;
        }
        let loaded = load_plugin(
            &record.root,
            &id,
            &paths.data_dir(&id),
            record.entry.as_deref(),
        );
        let problem = loaded.as_ref().err().map(String::as_str);
        let state = installed_state(&id, record.enabled, problem, set);
        let plugin = loaded.ok();
        catalog.plugins.push(CatalogPlugin {
            name: id.name.clone(),
            marketplace: id.marketplace.clone(),
            display_name: plugin
                .as_ref()
                .and_then(|p| p.manifest.display_name.clone()),
            summary: plugin
                .as_ref()
                .and_then(|p| p.manifest.summary().map(str::to_string)),
            description: plugin.as_ref().and_then(|p| p.manifest.description.clone()),
            version: record.version.clone(),
            author: plugin.as_ref().and_then(|p| p.manifest.author.clone()),
            category: None,
            keywords: Vec::new(),
            homepage: None,
            state,
            source: crate::ui::display_cwd(&record.root, home),
            format: plugin.as_ref().map(|p| p.format.label().to_string()),
            components: plugin.as_ref().map(ComponentSummary::of),
        });
    }
    let cwd = project.unwrap_or_else(|| Path::new("/"));
    catalog.suggestions = SUGGESTED_MARKETPLACES
        .iter()
        .map(|(source, description)| Suggestion {
            source: (*source).to_string(),
            description: (*description).to_string(),
            added: MarketplaceSource::parse(source, cwd, home)
                .ok()
                .and_then(|parsed| file.marketplace_with_source(&parsed).map(str::to_string)),
        })
        .collect();
    catalog
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::state::{InstalledRecord, MarketplaceRecord};
    use super::*;

    fn write(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, contents).expect("write");
    }

    /// A local marketplace: a Claude plugin with every component, a
    /// manifest-only one, a git one and an npm one.
    fn market(root: &Path) {
        write(
            root,
            ".claude-plugin/marketplace.json",
            r#"{"name": "acme", "plugins": [
                {"name": "lint", "source": "./plugins/lint", "description": "Lints on save."},
                {"name": "fmt", "source": "./plugins/fmt"},
                {"name": "remote", "source": {"source": "github", "repo": "acme/remote"}, "description": "Remote."},
                {"name": "pkg", "source": {"source": "npm", "package": "x"}}
            ]}"#,
        );
        write(
            root,
            "plugins/lint/.claude-plugin/plugin.json",
            r#"{"name": "lint", "version": "1.2.0", "description": "The long lint text.", "author": {"name": "Acme"}}"#,
        );
        write(
            root,
            "plugins/lint/skills/fix/SKILL.md",
            "---\ndescription: Fix.\n---\n",
        );
        write(root, "plugins/lint/commands/explain.md", "Explain.");
        write(
            root,
            "plugins/lint/agents/reviewer.md",
            "---\ndescription: Reviews.\n---\n",
        );
        write(
            root,
            "plugins/lint/hooks/hooks.json",
            r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "true"}]}]}}"#,
        );
        write(
            root,
            "plugins/lint/.mcp.json",
            r#"{"lsp": {"command": "lsp"}}"#,
        );
        write(
            root,
            "plugins/fmt/.codex-plugin/plugin.json",
            r#"{"name": "fmt", "interface": {"displayName": "Formatter", "shortDescription": "Formats."}}"#,
        );
        write(
            root,
            "plugins/fmt/skills/run/SKILL.md",
            "---\ndescription: Run.\n---\n",
        );
    }

    fn added(file: &mut PluginsFile, name: &str, root: &Path) {
        file.marketplaces.insert(
            name.to_string(),
            MarketplaceRecord {
                source: MarketplaceSource::Directory {
                    path: root.to_path_buf(),
                },
                root: root.to_path_buf(),
            },
        );
    }

    #[test]
    fn every_listed_plugin_is_shown_with_where_it_stands() {
        let home = tempfile::tempdir().expect("home");
        let root = tempfile::tempdir().expect("market");
        market(root.path());
        let paths = PluginPaths::under(home.path());
        let mut file = PluginsFile::default();
        added(&mut file, "acme", root.path());
        file.plugins.insert(
            "lint@acme".to_string(),
            InstalledRecord {
                enabled: false,
                version: Some("1.2.0".to_string()),
                root: root.path().join("plugins/lint"),
                entry: None,
            },
        );
        let catalog = build_catalog(&file, &paths, &PluginSet::default(), None, None);
        assert_eq!(catalog.marketplaces.len(), 1);
        assert_eq!(catalog.marketplaces[0].kind, MarketplaceKind::Folder);
        assert_eq!(catalog.installed_count(), 1);

        let lint = catalog
            .plugin(&PluginId::new("lint", "acme"))
            .expect("lint");
        assert_eq!(lint.state, PluginState::Disabled);
        assert_eq!(lint.summary.as_deref(), Some("Lints on save."));
        assert_eq!(lint.description.as_deref(), Some("The long lint text."));
        assert_eq!(lint.author.as_deref(), Some("Acme"));
        assert_eq!(lint.version.as_deref(), Some("1.2.0"));
        assert_eq!(lint.source, "./plugins/lint");
        assert_eq!(lint.format.as_deref(), Some("Claude Code plugin"));
        let parts = lint.components.as_ref().expect("components");
        assert_eq!(parts.skills, ["lint:fix"]);
        assert_eq!(parts.commands, ["lint:explain"]);
        assert_eq!(parts.agents, ["lint:reviewer"]);
        assert_eq!(parts.hooks, [("Stop".to_string(), 1)]);
        assert_eq!(parts.servers, ["plugin:lint:lsp"]);

        let fmt = catalog.plugin(&PluginId::new("fmt", "acme")).expect("fmt");
        assert_eq!(fmt.state, PluginState::Available);
        assert_eq!(fmt.title(), "Formatter");
        assert_eq!(
            fmt.summary.as_deref(),
            Some("Formats."),
            "a manifest's text fills a bare entry"
        );

        let remote = catalog
            .plugin(&PluginId::new("remote", "acme"))
            .expect("remote");
        assert_eq!(remote.state, PluginState::Available);
        assert_eq!(
            remote.components, None,
            "a git source is read once installed"
        );
        assert_eq!(remote.source, "git · acme/remote");

        let pkg = catalog.plugin(&PluginId::new("pkg", "acme")).expect("pkg");
        assert_eq!(pkg.state, PluginState::Unsupported("npm".to_string()));
    }

    #[test]
    fn a_broken_install_an_unreadable_catalog_and_an_orphan_all_still_show() {
        let home = tempfile::tempdir().expect("home");
        let root = tempfile::tempdir().expect("market");
        market(root.path());
        let paths = PluginPaths::under(home.path());
        let mut file = PluginsFile::default();
        added(&mut file, "acme", root.path());
        added(&mut file, "gone", &home.path().join("no-such-market"));
        file.plugins.insert(
            "lint@acme".to_string(),
            InstalledRecord {
                enabled: true,
                version: None,
                root: home.path().join("deleted"),
                entry: None,
            },
        );
        file.plugins.insert(
            "orphan@gone".to_string(),
            InstalledRecord {
                enabled: true,
                version: None,
                root: root.path().join("plugins/fmt"),
                entry: None,
            },
        );
        let catalog = build_catalog(&file, &paths, &PluginSet::default(), None, None);
        let gone = catalog.marketplace("gone").expect("listed");
        assert!(gone.error.is_some());
        let lint = catalog
            .plugin(&PluginId::new("lint", "acme"))
            .expect("lint");
        assert!(
            matches!(lint.state, PluginState::Broken(_)),
            "{:?}",
            lint.state
        );
        let orphan = catalog
            .plugin(&PluginId::new("orphan", "gone"))
            .expect("orphan");
        assert_eq!(orphan.state, PluginState::Enabled);
    }

    #[test]
    fn an_enabled_plugin_the_session_could_not_load_is_an_error_saying_why() {
        let home = tempfile::tempdir().expect("home");
        let root = tempfile::tempdir().expect("market");
        market(root.path());
        let paths = PluginPaths::under(home.path());
        let mut file = PluginsFile::default();
        added(&mut file, "acme", root.path());
        let lint = root.path().join("plugins/lint");
        for (id, enabled) in [("lint@acme", true), ("lint@zeta", true)] {
            file.plugins.insert(
                id.to_string(),
                InstalledRecord {
                    enabled,
                    version: None,
                    root: lint.clone(),
                    entry: None,
                },
            );
        }
        let set = PluginSet::load(&file, &paths);
        let catalog = build_catalog(&file, &paths, &set, None, None);
        let first = catalog
            .plugin(&PluginId::new("lint", "acme"))
            .expect("first");
        assert_eq!(first.state, PluginState::Enabled);
        let second = catalog
            .plugin(&PluginId::new("lint", "zeta"))
            .expect("orphan");
        assert_eq!(
            second.state,
            PluginState::Broken(
                "its name `lint` is already lint@acme's — only one plugin of a name loads"
                    .to_string()
            ),
            "the page must not call a plugin enabled that the session left off"
        );
    }

    #[test]
    fn the_projects_own_catalog_is_listed_without_being_added() {
        let home = tempfile::tempdir().expect("home");
        let project = tempfile::tempdir().expect("project");
        market(project.path());
        let catalog = build_catalog(
            &PluginsFile::default(),
            &PluginPaths::under(home.path()),
            &PluginSet::default(),
            Some(project.path()),
            None,
        );
        assert_eq!(catalog.marketplaces.len(), 1);
        assert_eq!(catalog.marketplaces[0].kind, MarketplaceKind::Project);
        assert_eq!(catalog.marketplaces[0].label, "acme (this project)");
        assert_eq!(catalog.plugins.len(), 4);
    }

    #[test]
    fn a_suggestion_already_added_says_under_what_name() {
        let home = tempfile::tempdir().expect("home");
        let mut file = PluginsFile::default();
        file.marketplaces.insert(
            "claude-plugins-official".to_string(),
            MarketplaceRecord {
                source: MarketplaceSource::Git {
                    url: "https://github.com/anthropics/claude-plugins-official.git".to_string(),
                    reference: None,
                },
                root: PathBuf::from("/nowhere"),
            },
        );
        let catalog = build_catalog(
            &file,
            &PluginPaths::under(home.path()),
            &PluginSet::default(),
            None,
            None,
        );
        assert_eq!(catalog.suggestions.len(), 2);
        assert_eq!(
            catalog.suggestions[0].added.as_deref(),
            Some("claude-plugins-official")
        );
        assert_eq!(catalog.suggestions[1].added, None);
    }
}
