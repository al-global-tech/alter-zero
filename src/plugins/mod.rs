//! Plugins — bundles of skills, commands, subagent types, hooks and MCP
//! servers, installed from marketplaces and switched on and off as one thing
//! (`docs/plugins.md`).
//!
//! Three plugin formats load here — the Agent Plugins standard
//! (agent-plugins.org), Codex's `.codex-plugin` and Claude Code's
//! `.claude-plugin` — and two marketplace catalog locations, which share one
//! shape. The pure half (formats, names, the state file) is unit-tested from
//! fixtures; the loader reads a plugin root and is tested against temp
//! folders.
//!
//! - `id` — plugin and marketplace names and the `name@marketplace` id.
//! - `expand` — the `${CLAUDE_PLUGIN_ROOT}`/`${PLUGIN_ROOT}` placeholders.
//! - `manifest` — which manifest a plugin has, and its three parsers.
//! - `components` — a plugin root's skills, commands, agents, hooks and
//!   MCP servers, loaded.
//! - `marketplace` — catalogs and their entries' sources.
//! - `source` — the Add field's grammar, and how a marketplace's origin is
//!   stored.
//! - `state` — `plugins.json`.
//! - `set` — the session's enabled plugins, loaded.
//! - `catalog` — what the `/plugins` page browses, built from the above.
//! - `store` — the filesystem-and-git half: add, update and remove
//!   marketplaces; install, uninstall, enable and disable plugins.

mod catalog;
mod components;
mod expand;
mod id;
mod manifest;
mod marketplace;
mod set;
mod source;
mod state;
mod store;

pub use self::catalog::{
    CatalogMarketplace, CatalogPlugin, ComponentSummary, MarketplaceKind, PluginCatalog,
    PluginState, SUGGESTED_MARKETPLACES, Suggestion, build_catalog,
};
pub use self::components::{LoadedPlugin, load_plugin, server_name};
pub use self::expand::{DATA_ENV, PluginVars, ROOT_ENV};
pub use self::id::{
    MAX_AGENT_PLUGINS_NAME_LEN, MAX_NAME_LEN, PluginId, reserved_owner,
    validate_agent_plugins_name, validate_marketplace_name, validate_plugin_name,
};
pub use self::manifest::{
    AGENT_PLUGINS_MCP_SCHEMA, AGENT_PLUGINS_SCHEMA, AGENT_PLUGINS_SCHEMA_PREFIX, CommandPath,
    ComponentPaths, HooksSource, LEGACY_MANIFESTS, McpSource, PluginFormat, PluginManifest,
    declares_agent_plugins_schema, detect, ensure_inside, parse_agent_plugins, parse_legacy,
    resolve_component_path,
};
pub use self::marketplace::{
    CATALOG_PATHS, EntrySource, Marketplace, MarketplaceEntry, catalog_root, find_catalog,
    github_shorthand, github_url, normalize_git_url, parse_marketplace,
};
pub use self::set::PluginSet;
pub use self::source::MarketplaceSource;
pub use self::state::{InstalledRecord, MarketplaceRecord, PluginsFile, update_file};
pub use self::store::{
    AddOutcome, GIT_TIMEOUT, Git, MarketplaceRef, PluginPaths, UpdateOutcome, add_marketplace,
    install_plugin, read_marketplace, remove_marketplace, set_enabled, uninstall_plugin,
    update_marketplace,
};
