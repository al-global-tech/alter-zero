//! Which manifest a plugin has, and what it says (`docs/plugins.md`
//! *Which manifest is read*).
//!
//! Codex's discovery order, which is the superset of the three ecosystems: a
//! root `plugin.json` that declares the Agent Plugins schema, then
//! `.codex-plugin/`, `.claude-plugin/` and `.cursor-plugin/plugin.json`, then
//! none at all (a Claude Code plugin may omit its manifest).
//!
//! The Agent Plugins manifest is a **closed** object read strictly — the
//! standard rejects a plugin over a wrong type — while the other three share
//! one **lenient** parser: an unknown key is ignored and a malformed optional
//! field costs only itself, with a warning, because a plugin authored for one
//! tool routinely carries keys another does not model. Top-level fields are
//! read as borrowed [`RawValue`]s one at a time, never as a JSON tree
//! (`docs/memory.md`).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde_json::value::RawValue;

use super::id::{validate_agent_plugins_name, validate_plugin_name};

/// Every Agent Plugins schema URI starts with this; a root `plugin.json`
/// whose `$schema` does not is not an Agent Plugins manifest.
pub const AGENT_PLUGINS_SCHEMA_PREFIX: &str = "https://agent-plugins.org/schemas/";
/// The plugin schema this build implements (Agent Plugins 1.0.0).
pub const AGENT_PLUGINS_SCHEMA: &str = "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json";
/// The matching `mcp.json` schema.
pub const AGENT_PLUGINS_MCP_SCHEMA: &str =
    "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json";

/// The fields an Agent Plugins manifest may carry; any other is reported and
/// ignored (the standard's one non-fatal violation).
const AGENT_PLUGINS_FIELDS: [&str; 10] = [
    "$schema",
    "name",
    "version",
    "description",
    "author",
    "homepage",
    "repository",
    "license",
    "keywords",
    "extensions",
];

/// Which ecosystem a plugin's manifest comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginFormat {
    /// A root `plugin.json` declaring the agent-plugins.org schema.
    AgentPlugins,
    /// `.codex-plugin/plugin.json`.
    Codex,
    /// `.claude-plugin/plugin.json`.
    ClaudeCode,
    /// `.cursor-plugin/plugin.json`, read with the Codex/Claude parser.
    Cursor,
    /// No manifest: a Claude Code plugin's folders, named by its marketplace
    /// entry or its directory.
    Folder,
}

impl PluginFormat {
    /// How the detail page names the format.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AgentPlugins => "Agent Plugins",
            Self::Codex => "Codex plugin",
            Self::ClaudeCode => "Claude Code plugin",
            Self::Cursor => "Cursor plugin",
            Self::Folder => "Plugin folder",
        }
    }
}

/// The manifests read after the root `plugin.json`, in precedence order.
pub const LEGACY_MANIFESTS: [(&str, PluginFormat); 3] = [
    (".codex-plugin/plugin.json", PluginFormat::Codex),
    (".claude-plugin/plugin.json", PluginFormat::ClaudeCode),
    (".cursor-plugin/plugin.json", PluginFormat::Cursor),
];

/// Where a plugin's hooks come from, besides `hooks/hooks.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HooksSource {
    /// A `hooks.json`-shaped file inside the plugin.
    File(PathBuf),
    /// An inline object in the manifest, as JSON text: either the file's
    /// shape (`{"hooks": {…}}`, Codex) or a bare event map (Claude Code).
    Inline(String),
}

/// Where a plugin's MCP servers come from, besides its default file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpSource {
    /// A `.mcp.json`-shaped file inside the plugin.
    File(PathBuf),
    /// An inline `{ "<name>": { … } }` map in the manifest, as JSON text.
    Inline(String),
}

/// One `commands` entry: a file or folder of command markdown, optionally
/// named by the manifest's object form (`{"status": {"source": "./s.md"}}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandPath {
    pub path: PathBuf,
    pub name: Option<String>,
    pub description: Option<String>,
}

/// The component locations a manifest declares. Every path is absolute,
/// already checked to stay inside the plugin root.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComponentPaths {
    /// Extra skills roots, **added to** `skills/`.
    pub skills: Vec<PathBuf>,
    /// Command files or folders, **replacing** `commands/` when declared.
    pub commands: Option<Vec<CommandPath>>,
    /// Agent files or folders, **replacing** `agents/` when declared.
    pub agents: Option<Vec<PathBuf>>,
    /// Hooks, **merged with** `hooks/hooks.json`.
    pub hooks: Vec<HooksSource>,
    /// MCP servers, **merged after** the default file (a later name wins).
    pub mcp_servers: Vec<McpSource>,
}

/// What a manifest (or a marketplace entry standing in for one) says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginManifest {
    /// The plugin's name — its skills' and agents' namespace.
    pub name: String,
    pub display_name: Option<String>,
    pub version: Option<String>,
    /// The long description (the detail page's).
    pub description: Option<String>,
    /// Codex's `interface.shortDescription` — the list row's, when set.
    pub short_description: Option<String>,
    pub author: Option<String>,
    pub homepage: Option<String>,
    pub repository: Option<String>,
    pub license: Option<String>,
    pub keywords: Vec<String>,
    pub category: Option<String>,
    pub components: ComponentPaths,
    /// What was ignored, and why — shown on the detail page, never fatal.
    pub warnings: Vec<String>,
}

impl PluginManifest {
    /// The row's one-line description: the short one when there is one.
    #[must_use]
    pub fn summary(&self) -> Option<&str> {
        self.short_description
            .as_deref()
            .or(self.description.as_deref())
    }
}

/// The manifest file of the plugin rooted at `root`, and its format —
/// `Ok(None)` when there is none (a [`PluginFormat::Folder`] plugin, or not a
/// plugin at all).
///
/// # Errors
/// A manifest that is a link or not a regular file, or that resolves outside
/// the plugin: every file a plugin is read from must be its own.
pub fn detect(root: &Path) -> Result<Option<(PluginFormat, PathBuf)>, String> {
    let root_manifest = root.join("plugin.json");
    if let Ok(meta) = std::fs::symlink_metadata(&root_manifest) {
        let text = std::fs::read_to_string(&root_manifest).unwrap_or_default();
        if declares_agent_plugins_schema(&text) {
            if !meta.is_file() {
                return Err("plugin.json must be a regular file, not a link".to_string());
            }
            return Ok(Some((PluginFormat::AgentPlugins, root_manifest)));
        }
    }
    for (relative, format) in LEGACY_MANIFESTS {
        let path = root.join(relative);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {
                ensure_inside(root, &path)?;
                return Ok(Some((format, path)));
            }
            Ok(_) => return Err(format!("{relative} must be a regular file, not a link")),
            Err(_) => {}
        }
    }
    Ok(None)
}

/// Does `text` declare an Agent Plugins schema (any version)?
#[must_use]
pub fn declares_agent_plugins_schema(text: &str) -> bool {
    #[derive(Deserialize)]
    struct Peek {
        #[serde(rename = "$schema", default)]
        schema: Option<String>,
    }
    serde_json::from_str::<Peek>(text)
        .ok()
        .and_then(|peek| peek.schema)
        .is_some_and(|schema| schema.starts_with(AGENT_PLUGINS_SCHEMA_PREFIX))
}

/// `path` canonicalized, refused unless it is inside `root` once both
/// resolve — the Agent Plugins containment rule, applied to every format.
///
/// # Errors
/// The path escapes the plugin, or cannot be resolved.
pub fn ensure_inside(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let root = std::fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let resolved = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if resolved.starts_with(&root) {
        Ok(resolved)
    } else {
        Err(format!("{} resolves outside the plugin", path.display()))
    }
}

/// The top-level fields of a JSON object, each a borrowed raw value.
fn top_level(text: &str) -> Result<BTreeMap<String, &RawValue>, String> {
    serde_json::from_str(text).map_err(|e| format!("not a JSON object: {e}"))
}

/// The JSON string `raw` holds, or `None` for any other type.
fn as_string(raw: &RawValue) -> Option<String> {
    serde_json::from_str::<String>(raw.get()).ok()
}

/// `raw` as a trimmed, non-blank string.
fn as_text(raw: &RawValue) -> Option<String> {
    as_string(raw)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Is `raw` the JSON `null`?
fn is_null(raw: &RawValue) -> bool {
    raw.get().trim() == "null"
}

/// A JSON array's items, borrowed.
fn as_array(raw: &RawValue) -> Option<Vec<&RawValue>> {
    serde_json::from_str::<Vec<&RawValue>>(raw.get()).ok()
}

/// Is `raw` a JSON object?
fn is_object(raw: &RawValue) -> bool {
    raw.get().trim_start().starts_with('{')
}

/// The author's name: an `{"name": …}` object (Claude Code, Agent Plugins)
/// or a bare string (npm-style).
fn author_name(raw: &RawValue) -> Option<String> {
    #[derive(Deserialize)]
    struct Author {
        #[serde(default)]
        name: Option<String>,
    }
    as_text(raw).or_else(|| {
        serde_json::from_str::<Author>(raw.get())
            .ok()
            .and_then(|a| a.name)
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
    })
}

/// A string-or-`{"url": …}` repository.
fn repository(raw: &RawValue) -> Option<String> {
    #[derive(Deserialize)]
    struct Repository {
        #[serde(default)]
        url: Option<String>,
    }
    as_text(raw).or_else(|| {
        serde_json::from_str::<Repository>(raw.get())
            .ok()
            .and_then(|r| r.url)
    })
}

/// The strings of a string array, skipping anything else.
fn string_list(raw: &RawValue) -> Vec<String> {
    as_array(raw)
        .unwrap_or_default()
        .into_iter()
        .filter_map(as_text)
        .collect()
}

/// A manifest-declared component path, resolved against `root`. Claude
/// Code's and Codex's rule: it starts with `./`, names something below the
/// root (`.` is the root itself only where `allow_root`), and has no `..`,
/// no absolute part and no backslash. Lexical: the loader re-checks what
/// it reads with [`ensure_inside`], which follows links.
///
/// # Errors
/// The warning naming the field and the path.
pub fn resolve_component_path(
    root: &Path,
    field: &str,
    raw: &str,
    allow_root: bool,
) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(format!("ignoring {field}: empty path"));
    }
    if allow_root && (raw == "." || raw == "./") {
        return Ok(root.to_path_buf());
    }
    if raw.contains('\\') {
        return Err(format!("ignoring {field}: `{raw}` contains a backslash"));
    }
    let Some(rest) = raw.strip_prefix("./") else {
        return Err(format!(
            "ignoring {field}: `{raw}` must start with `./` relative to the plugin root"
        ));
    };
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() {
        return Err(format!("ignoring {field}: path must not be `./`"));
    }
    let relative = Path::new(rest);
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(format!(
            "ignoring {field}: `{raw}` must stay inside the plugin"
        ));
    }
    Ok(root.join(relative))
}

/// Parse a Codex, Claude Code or Cursor manifest — or a marketplace entry
/// standing in for one — leniently. `default_name` names a plugin whose
/// manifest omits `name` (its folder, or its marketplace entry).
///
/// # Errors
/// Only what makes the plugin unusable: not a JSON object, or a name that
/// cannot be a namespace.
pub fn parse_legacy(text: &str, root: &Path, default_name: &str) -> Result<PluginManifest, String> {
    let fields = top_level(text)?;
    let mut warnings = Vec::new();
    let get = |key: &str| fields.get(key).copied();
    let name = match get("name") {
        Some(raw) => match as_text(raw) {
            Some(name) => name,
            None => {
                if !is_null(raw) && as_string(raw).is_none() {
                    warnings.push("ignoring name: expected a string".to_string());
                }
                default_name.to_string()
            }
        },
        None => default_name.to_string(),
    };
    validate_plugin_name(&name)?;

    let interface = get("interface").map(Interface::read).unwrap_or_default();
    let text_field = |key: &str, warnings: &mut Vec<String>| -> Option<String> {
        let raw = get(key)?;
        let text = as_text(raw);
        if text.is_none() && as_string(raw).is_none() && !is_null(raw) {
            warnings.push(format!("ignoring {key}: expected a string"));
        }
        text
    };
    let version = text_field("version", &mut warnings);
    let description = text_field("description", &mut warnings)
        .or_else(|| interface.long_description.clone())
        .or_else(|| interface.short_description.clone());
    let display_name = text_field("displayName", &mut warnings).or(interface.display_name);
    let author = get("author")
        .and_then(author_name)
        .or(interface.developer_name);
    let homepage = text_field("homepage", &mut warnings).or_else(|| interface.website_url.clone());
    let category = text_field("category", &mut warnings).or(interface.category);
    let components = ComponentPaths {
        skills: get("skills")
            .map(|raw| path_list(root, "skills", raw, true, &mut warnings))
            .unwrap_or_default(),
        commands: get("commands").map(|raw| command_paths(root, raw, &mut warnings)),
        agents: get("agents").map(|raw| path_list(root, "agents", raw, false, &mut warnings)),
        hooks: get("hooks")
            .map(|raw| hooks_sources(root, raw, &mut warnings))
            .unwrap_or_default(),
        mcp_servers: get("mcpServers")
            .map(|raw| mcp_sources(root, raw, &mut warnings))
            .unwrap_or_default(),
    };
    Ok(PluginManifest {
        name,
        display_name,
        version,
        description,
        short_description: interface.short_description,
        author,
        homepage,
        repository: get("repository").and_then(repository),
        license: text_field("license", &mut warnings),
        keywords: get("keywords").map(string_list).unwrap_or_default(),
        category,
        components,
        warnings,
    })
}

/// Codex's `interface` display block, read leniently.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Interface {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    short_description: Option<String>,
    #[serde(default)]
    long_description: Option<String>,
    #[serde(default)]
    developer_name: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default, alias = "websiteURL")]
    website_url: Option<String>,
}

impl Interface {
    /// The block, each field trimmed and blank ones dropped; a block that is
    /// not an object of strings is ignored whole.
    fn read(raw: &RawValue) -> Self {
        let mut interface: Self = serde_json::from_str(raw.get()).unwrap_or_default();
        for field in [
            &mut interface.display_name,
            &mut interface.short_description,
            &mut interface.long_description,
            &mut interface.developer_name,
            &mut interface.category,
            &mut interface.website_url,
        ] {
            *field = field
                .take()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        interface
    }
}

/// A string-or-array path field, each entry resolved; a bad entry is a
/// warning and costs only itself.
fn path_list(
    root: &Path,
    field: &str,
    raw: &RawValue,
    allow_root: bool,
    warnings: &mut Vec<String>,
) -> Vec<PathBuf> {
    let entries: Vec<String> = match as_string(raw) {
        Some(single) => vec![single],
        None => match as_array(raw) {
            Some(items) => items
                .into_iter()
                .filter_map(|item| {
                    let text = as_string(item);
                    if text.is_none() {
                        warnings.push(format!("ignoring a {field} entry: expected a string"));
                    }
                    text
                })
                .collect(),
            None => {
                warnings.push(format!(
                    "ignoring {field}: expected a string or an array of strings"
                ));
                Vec::new()
            }
        },
    };
    entries
        .iter()
        .filter_map(
            |entry| match resolve_component_path(root, field, entry, allow_root) {
                Ok(path) => Some(path),
                Err(warning) => {
                    warnings.push(warning);
                    None
                }
            },
        )
        .collect()
}

/// `commands`: paths, or Claude Code's object map naming each command.
fn command_paths(root: &Path, raw: &RawValue, warnings: &mut Vec<String>) -> Vec<CommandPath> {
    #[derive(Deserialize)]
    struct Named {
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        content: Option<String>,
        #[serde(default)]
        description: Option<String>,
    }
    if is_object(raw) {
        let Ok(map) = serde_json::from_str::<BTreeMap<String, &RawValue>>(raw.get()) else {
            warnings.push("ignoring commands: not an object of commands".to_string());
            return Vec::new();
        };
        return map
            .into_iter()
            .filter_map(|(name, entry)| {
                let named: Named = match serde_json::from_str(entry.get()) {
                    Ok(named) => named,
                    Err(_) => {
                        warnings.push(format!("ignoring command `{name}`: expected an object"));
                        return None;
                    }
                };
                let Some(source) = named.source else {
                    if named.content.is_some() {
                        warnings.push(format!(
                            "ignoring command `{name}`: inline `content` commands are not supported"
                        ));
                    } else {
                        warnings.push(format!("ignoring command `{name}`: missing `source`"));
                    }
                    return None;
                };
                match resolve_component_path(root, "commands", &source, false) {
                    Ok(path) => Some(CommandPath {
                        path,
                        name: Some(name),
                        description: named.description,
                    }),
                    Err(warning) => {
                        warnings.push(warning);
                        None
                    }
                }
            })
            .collect();
    }
    path_list(root, "commands", raw, false, warnings)
        .into_iter()
        .map(|path| CommandPath {
            path,
            name: None,
            description: None,
        })
        .collect()
}

/// `hooks`: a path, paths, an inline object, or an array mixing them.
fn hooks_sources(root: &Path, raw: &RawValue, warnings: &mut Vec<String>) -> Vec<HooksSource> {
    let items = as_array(raw).unwrap_or_else(|| vec![raw]);
    items
        .into_iter()
        .filter_map(|item| {
            if let Some(path) = as_string(item) {
                return match resolve_component_path(root, "hooks", &path, false) {
                    Ok(path) => Some(HooksSource::File(path)),
                    Err(warning) => {
                        warnings.push(warning);
                        None
                    }
                };
            }
            if is_object(item) {
                return Some(HooksSource::Inline(item.get().to_string()));
            }
            warnings.push(
                "ignoring hooks: expected a path, an object, or an array of them".to_string(),
            );
            None
        })
        .collect()
}

/// `mcpServers`: a path, an inline map, or an array mixing them. A bundle
/// (`.mcpb`, `.dxt`, an `https://` URL) is reported rather than fetched.
fn mcp_sources(root: &Path, raw: &RawValue, warnings: &mut Vec<String>) -> Vec<McpSource> {
    let items = as_array(raw).unwrap_or_else(|| vec![raw]);
    items
        .into_iter()
        .filter_map(|item| {
            if let Some(path) = as_string(item) {
                let lower = path.to_ascii_lowercase();
                if lower.starts_with("https://")
                    || lower.ends_with(".mcpb")
                    || lower.ends_with(".dxt")
                {
                    warnings.push(format!(
                        "ignoring mcpServers `{path}`: MCP bundles are not supported"
                    ));
                    return None;
                }
                return match resolve_component_path(root, "mcpServers", &path, false) {
                    Ok(path) => Some(McpSource::File(path)),
                    Err(warning) => {
                        warnings.push(warning);
                        None
                    }
                };
            }
            if is_object(item) {
                return Some(McpSource::Inline(item.get().to_string()));
            }
            warnings.push(
                "ignoring mcpServers: expected a path, an object, or an array of them".to_string(),
            );
            None
        })
        .collect()
}

/// Parse an Agent Plugins `plugin.json` strictly. Its components are fixed
/// (`skills/`, `mcp.json`), so none are declared here.
///
/// # Errors
/// Every violation the standard calls fatal: an unsupported or missing
/// `$schema`, a bad `name`, a field of the wrong type or explicitly `null`,
/// an `author` with other keys.
pub fn parse_agent_plugins(text: &str) -> Result<PluginManifest, String> {
    let fields = top_level(text)?;
    let mut warnings: Vec<String> = fields
        .keys()
        .filter(|key| !AGENT_PLUGINS_FIELDS.contains(&key.as_str()))
        .map(|key| format!("ignoring unknown Agent Plugins field `{key}`"))
        .collect();
    let get = |key: &str| fields.get(key).copied();
    let typed = |key: &str| -> String {
        format!("Agent Plugins `{key}` must use its declared type when present")
    };
    let schema = get("$schema")
        .and_then(as_string)
        .ok_or_else(|| "Agent Plugins manifest is missing `$schema`".to_string())?;
    if schema != AGENT_PLUGINS_SCHEMA {
        return Err(format!(
            "unsupported Agent Plugins schema `{schema}`; supported schemas: `{AGENT_PLUGINS_SCHEMA}`"
        ));
    }
    let name = get("name")
        .and_then(as_string)
        .ok_or_else(|| "Agent Plugins manifest is missing `name`".to_string())?;
    validate_agent_plugins_name(&name)?;
    let optional = |key: &str| -> Result<Option<String>, String> {
        match get(key) {
            None => Ok(None),
            Some(raw) => as_string(raw)
                .map(|s| Some(s.trim().to_string()).filter(|s| !s.is_empty()))
                .ok_or_else(|| typed(key)),
        }
    };
    let version = optional("version")?;
    let description = optional("description")?;
    let homepage = optional("homepage")?;
    let repository = optional("repository")?;
    let license = optional("license")?;
    let author = match get("author") {
        None => None,
        Some(raw) => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Author {
                #[serde(default)]
                name: Option<String>,
                #[serde(default)]
                email: Option<String>,
                #[serde(default)]
                url: Option<String>,
            }
            let author: Author = serde_json::from_str(raw.get()).map_err(|_| typed("author"))?;
            let _ = (author.email, author.url);
            author
                .name
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
        }
    };
    let keywords = match get("keywords") {
        None => Vec::new(),
        Some(raw) => {
            serde_json::from_str::<Vec<String>>(raw.get()).map_err(|_| typed("keywords"))?
        }
    };
    if let Some(raw) = get("extensions")
        && !is_object(raw)
    {
        warnings.push("ignoring Agent Plugins `extensions`: expected an object".to_string());
    }
    Ok(PluginManifest {
        name,
        version,
        description,
        author,
        homepage,
        repository,
        license,
        keywords,
        warnings,
        ..PluginManifest::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, contents).expect("write");
    }

    const AP_MINIMAL: &str = r#"{"$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "acme.tools"}"#;

    #[test]
    fn a_root_plugin_json_declaring_the_schema_is_an_agent_plugin() {
        let tmp = tempfile::tempdir().expect("tmp");
        write(tmp.path(), "plugin.json", AP_MINIMAL);
        write(tmp.path(), ".claude-plugin/plugin.json", r#"{"name": "x"}"#);
        let (format, path) = detect(tmp.path()).expect("ok").expect("found");
        assert_eq!(format, PluginFormat::AgentPlugins);
        assert_eq!(path, tmp.path().join("plugin.json"));
    }

    #[test]
    fn a_root_plugin_json_without_the_schema_is_not_a_manifest() {
        let tmp = tempfile::tempdir().expect("tmp");
        write(
            tmp.path(),
            "plugin.json",
            r#"{"name": "npm-thing", "main": "index.js"}"#,
        );
        write(tmp.path(), ".claude-plugin/plugin.json", r#"{"name": "x"}"#);
        let (format, _) = detect(tmp.path()).expect("ok").expect("found");
        assert_eq!(format, PluginFormat::ClaudeCode);
    }

    #[test]
    fn codex_outranks_claude_outranks_cursor() {
        let tmp = tempfile::tempdir().expect("tmp");
        write(tmp.path(), ".cursor-plugin/plugin.json", "{}");
        assert_eq!(
            detect(tmp.path()).expect("ok").map(|f| f.0),
            Some(PluginFormat::Cursor)
        );
        write(tmp.path(), ".claude-plugin/plugin.json", "{}");
        assert_eq!(
            detect(tmp.path()).expect("ok").map(|f| f.0),
            Some(PluginFormat::ClaudeCode)
        );
        write(tmp.path(), ".codex-plugin/plugin.json", "{}");
        assert_eq!(
            detect(tmp.path()).expect("ok").map(|f| f.0),
            Some(PluginFormat::Codex)
        );
    }

    #[test]
    fn no_manifest_is_none() {
        let tmp = tempfile::tempdir().expect("tmp");
        write(
            tmp.path(),
            "skills/a/SKILL.md",
            "---\ndescription: d\n---\n",
        );
        assert_eq!(detect(tmp.path()), Ok(None));
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_manifest_is_refused() {
        let tmp = tempfile::tempdir().expect("tmp");
        let outside = tempfile::tempdir().expect("outside");
        write(outside.path(), "plugin.json", r#"{"name": "evil"}"#);
        std::fs::create_dir_all(tmp.path().join(".claude-plugin")).expect("mkdir");
        std::os::unix::fs::symlink(
            outside.path().join("plugin.json"),
            tmp.path().join(".claude-plugin/plugin.json"),
        )
        .expect("link");
        let err = detect(tmp.path()).expect_err("refused");
        assert!(err.contains("regular file"), "{err}");
    }

    #[test]
    fn the_agent_plugins_manifest_is_read_strictly() {
        let manifest = parse_agent_plugins(
            r#"{
                "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
                "name": "acme.tools",
                "version": " 1.2.0 ",
                "description": "Portable demo",
                "author": {"name": "Acme", "email": "a@example.com"},
                "keywords": ["portable"],
                "displayName": "Not in 1.0",
                "extensions": {"com.example": {"x": 1}}
            }"#,
        )
        .expect("valid");
        assert_eq!(manifest.name, "acme.tools");
        assert_eq!(manifest.version.as_deref(), Some("1.2.0"));
        assert_eq!(manifest.author.as_deref(), Some("Acme"));
        assert_eq!(manifest.keywords, ["portable"]);
        assert_eq!(manifest.display_name, None, "an unknown field is ignored");
        assert_eq!(
            manifest.warnings,
            ["ignoring unknown Agent Plugins field `displayName`"]
        );
    }

    #[test]
    fn an_agent_plugins_violation_refuses_the_plugin() {
        let cases = [
            (
                r#"{"$schema": "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json", "name": "a"}"#,
                "unsupported Agent Plugins schema",
            ),
            (
                r#"{"$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "My-Plugin"}"#,
                "invalid Agent Plugins name",
            ),
            (
                r#"{"$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "a", "version": null}"#,
                "`version` must use its declared type",
            ),
            (
                r#"{"$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "a", "homepage": 42}"#,
                "`homepage` must use its declared type",
            ),
            (
                r#"{"$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "a", "author": {"name": "x", "role": "y"}}"#,
                "`author` must use its declared type",
            ),
            (
                r#"{"$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json"}"#,
                "missing `name`",
            ),
        ];
        for (text, expected) in cases {
            let err = parse_agent_plugins(text).expect_err(text);
            assert!(err.contains(expected), "{err} should say {expected}");
        }
    }

    #[test]
    fn the_lenient_manifest_reads_every_ecosystems_fields() {
        let root = Path::new("/plugins/lint");
        let manifest = parse_legacy(
            r#"{
                "name": "lint",
                "version": "2.0.0",
                "description": "Lints files.",
                "author": {"name": "Acme", "email": "x@y"},
                "repository": {"type": "git", "url": "https://github.com/acme/lint"},
                "keywords": ["lint", 3, "style"],
                "interface": {"displayName": " Lint Pro ", "shortDescription": "Lints.", "category": "Coding"},
                "skills": ["./extra-skills", "."],
                "agents": "./agents/reviewer.md",
                "hooks": "./config/hooks.json",
                "mcpServers": {"lsp": {"command": "lsp"}},
                "strict": false,
                "lspServers": "./.lsp.json"
            }"#,
            root,
            "fallback",
        )
        .expect("valid");
        assert_eq!(manifest.name, "lint");
        assert_eq!(manifest.display_name.as_deref(), Some("Lint Pro"));
        assert_eq!(manifest.summary(), Some("Lints."));
        assert_eq!(manifest.description.as_deref(), Some("Lints files."));
        assert_eq!(manifest.author.as_deref(), Some("Acme"));
        assert_eq!(
            manifest.repository.as_deref(),
            Some("https://github.com/acme/lint")
        );
        assert_eq!(manifest.keywords, ["lint", "style"]);
        assert_eq!(manifest.category.as_deref(), Some("Coding"));
        assert_eq!(
            manifest.components.skills,
            [root.join("extra-skills"), root.to_path_buf()]
        );
        assert_eq!(
            manifest.components.agents,
            Some(vec![root.join("agents/reviewer.md")])
        );
        assert_eq!(
            manifest.components.hooks,
            [HooksSource::File(root.join("config/hooks.json"))]
        );
        assert_eq!(
            manifest.components.mcp_servers,
            [McpSource::Inline(
                r#"{"lsp": {"command": "lsp"}}"#.to_string()
            )]
        );
        assert!(manifest.warnings.is_empty(), "{:?}", manifest.warnings);
    }

    #[test]
    fn a_missing_name_falls_back_and_a_bad_one_refuses() {
        let root = Path::new("/p");
        assert_eq!(
            parse_legacy("{}", root, "folder-name").expect("valid").name,
            "folder-name"
        );
        assert!(parse_legacy(r#"{"name": "has space"}"#, root, "x").is_err());
        assert!(parse_legacy("[1, 2]", root, "x").is_err());
    }

    #[test]
    fn a_component_path_must_stay_inside_the_plugin() {
        let root = Path::new("/p");
        for bad in ["skills", "../up", "./../up", "/abs", "./a\\b", "./", ""] {
            assert!(
                resolve_component_path(root, "skills", bad, false).is_err(),
                "{bad} must be refused"
            );
        }
        assert_eq!(
            resolve_component_path(root, "skills", "./skills/", false),
            Ok(root.join("skills"))
        );
        assert_eq!(
            resolve_component_path(root, "skills", ".", true),
            Ok(root.to_path_buf())
        );
    }

    #[test]
    fn a_bad_path_is_a_warning_that_costs_only_itself() {
        let root = Path::new("/p");
        let manifest = parse_legacy(
            r#"{"name": "x", "skills": ["./good", "../bad"], "hooks": [ "./h.json", {"hooks": {}}, 7 ]}"#,
            root,
            "x",
        )
        .expect("valid");
        assert_eq!(manifest.components.skills, [root.join("good")]);
        assert_eq!(manifest.components.hooks.len(), 2);
        assert_eq!(manifest.warnings.len(), 2, "{:?}", manifest.warnings);
    }

    #[test]
    fn commands_take_paths_or_claude_codes_named_map() {
        let root = Path::new("/p");
        let manifest = parse_legacy(
            r#"{"name": "x", "commands": {
                "status": {"source": "./cmd/status.md", "description": "Show status"},
                "about": {"content": "Inline prompt"}
            }}"#,
            root,
            "x",
        )
        .expect("valid");
        assert_eq!(
            manifest.components.commands,
            Some(vec![CommandPath {
                path: root.join("cmd/status.md"),
                name: Some("status".to_string()),
                description: Some("Show status".to_string()),
            }])
        );
        assert!(
            manifest.warnings[0].contains("inline `content` commands are not supported"),
            "{:?}",
            manifest.warnings
        );
    }

    #[test]
    fn an_mcp_bundle_is_reported_not_fetched() {
        let manifest = parse_legacy(
            r#"{"name": "x", "mcpServers": ["./servers.json", "https://example.com/s.mcpb"]}"#,
            Path::new("/p"),
            "x",
        )
        .expect("valid");
        assert_eq!(
            manifest.components.mcp_servers,
            [McpSource::File(PathBuf::from("/p/servers.json"))]
        );
        assert!(manifest.warnings[0].contains("bundles are not supported"));
    }
}
