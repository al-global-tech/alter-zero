//! Loading one plugin: its manifest, then each of its components
//! (`docs/plugins.md` *Components*).
//!
//! [`load_plugin`] reads a plugin root the way the three ecosystems agree on
//! and returns what the session's own registries take: [`SkillMetadata`]s
//! (skills and commands, namespaced `plugin:name`), [`AgentDefinition`]s
//! (`plugin:agent`), `hooks.json` layers and MCP files (servers named
//! `plugin:<plugin>:<server>`), every plugin placeholder already expanded.
//!
//! **A broken component costs only itself.** The plugin as a whole is
//! refused only when its manifest is unusable; a skill that will not parse,
//! a hooks file with a typo, an MCP entry of an unknown type each become one
//! line in [`LoadedPlugin::errors`] while everything else loads — the Agent
//! Plugins standard's failure boundaries, applied to all three formats.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::value::RawValue;

use super::expand::PluginVars;
use super::id::PluginId;
use super::manifest::{
    AGENT_PLUGINS_MCP_SCHEMA, CommandPath, HooksSource, McpSource, PluginFormat, PluginManifest,
    detect, ensure_inside, parse_agent_plugins, parse_legacy,
};
use crate::hooks::HooksFile;
use crate::mcp::{McpFile, McpServerConfig};
use crate::skills::{SkillMetadata, SkillOrigin, parse_skill};
use crate::subagents::{AgentDefinition, parse_agent, validate_agent_name};

/// The folders and files a plugin's components default to.
const SKILLS_DIR: &str = "skills";
const COMMANDS_DIR: &str = "commands";
const AGENTS_DIR: &str = "agents";
const HOOKS_FILE: &str = "hooks/hooks.json";
const MCP_FILE: &str = ".mcp.json";
const AGENT_PLUGINS_MCP_FILE: &str = "mcp.json";
const SKILL_FILE: &str = "SKILL.md";

/// How deep a `commands/` or `agents/` folder is walked — Codex's skills
/// limit, deep enough for `commands/db/migrate.md` and far short of a loop.
const MAX_WALK_DEPTH: usize = 6;

/// One plugin, loaded.
#[derive(Debug, Clone)]
pub struct LoadedPlugin {
    /// The id it is installed under.
    pub id: PluginId,
    pub format: PluginFormat,
    pub manifest: PluginManifest,
    pub vars: PluginVars,
    /// Its skills, then its commands, each named `{namespace}:{name}`.
    pub skills: Vec<SkillMetadata>,
    /// Its subagent types, named `{namespace}:{name}`.
    pub agents: Vec<AgentDefinition>,
    /// Each hooks layer: the file it came from (the trust key) and its
    /// parse, placeholders expanded.
    pub hooks: Vec<(PathBuf, HooksFile)>,
    /// Each MCP file: its path and its servers, named
    /// `plugin:<plugin>:<server>`, placeholders expanded.
    pub mcp: Vec<(PathBuf, McpFile)>,
    /// What did not load, one line each — warnings included.
    pub errors: Vec<String>,
}

impl LoadedPlugin {
    /// The namespace its skills, commands and agents carry: the manifest's
    /// `name` (Claude Code's rule — not the marketplace entry's).
    #[must_use]
    pub fn namespace(&self) -> &str {
        &self.manifest.name
    }

    /// Every hook event it registers, with how many handlers each — the
    /// detail page's `Hooks` row (`PreToolUse (1), Stop (2)`), in the
    /// order the files declare them.
    #[must_use]
    pub fn hook_counts(&self) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for (_, file) in &self.hooks {
            for (event, groups) in &file.hooks {
                let n: usize = groups.iter().map(|g| g.hooks.len()).sum();
                match counts.iter_mut().find(|(e, _)| e == event) {
                    Some((_, total)) => *total += n,
                    None => counts.push((event.clone(), n)),
                }
            }
        }
        counts
    }

    /// Its MCP servers' names, in declaration order.
    #[must_use]
    pub fn server_names(&self) -> Vec<String> {
        self.mcp
            .iter()
            .flat_map(|(_, file)| file.servers.iter().map(|(name, _)| name.clone()))
            .collect()
    }
}

/// The MCP name of a plugin's server: `plugin:<plugin>:<server>`, Claude
/// Code's, which the tool-name rule turns into
/// `mcp__plugin_<plugin>_<server>__<tool>`.
#[must_use]
pub fn server_name(namespace: &str, server: &str) -> String {
    format!("plugin:{namespace}:{server}")
}

/// Load the plugin rooted at `root`, installed as `id`, its data folder
/// `data`. `entry` is its marketplace entry's JSON — the manifest of a
/// plugin that ships none.
///
/// # Errors
/// Only what makes the whole plugin unusable: a manifest that is a link,
/// will not parse, or names an unusable namespace; or no manifest and no
/// component folder at all.
pub fn load_plugin(
    root: &Path,
    id: &PluginId,
    data: &Path,
    entry: Option<&str>,
) -> Result<LoadedPlugin, String> {
    let (format, manifest) = read_manifest(root, &id.name, entry)?;
    let vars = PluginVars::new(root, data);
    let mut plugin = LoadedPlugin {
        id: id.clone(),
        format,
        errors: manifest.warnings.clone(),
        manifest,
        vars,
        skills: Vec::new(),
        agents: Vec::new(),
        hooks: Vec::new(),
        mcp: Vec::new(),
    };
    load_skills(root, &mut plugin);
    if format == PluginFormat::AgentPlugins {
        load_agent_plugins_mcp(root, &mut plugin);
    } else {
        load_commands(root, &mut plugin);
        load_agents(root, &mut plugin);
        load_hooks(root, &mut plugin);
        load_mcp(root, &mut plugin);
    }
    Ok(plugin)
}

/// The plugin's format and manifest.
fn read_manifest(
    root: &Path,
    default_name: &str,
    entry: Option<&str>,
) -> Result<(PluginFormat, PluginManifest), String> {
    match detect(root)? {
        Some((PluginFormat::AgentPlugins, path)) => {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("plugin.json: {e}"))?;
            Ok((PluginFormat::AgentPlugins, parse_agent_plugins(&text)?))
        }
        Some((format, path)) => {
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok((format, parse_legacy(&text, root, default_name)?))
        }
        None => {
            let has_components = [
                SKILLS_DIR,
                COMMANDS_DIR,
                AGENTS_DIR,
                HOOKS_FILE,
                MCP_FILE,
                SKILL_FILE,
            ]
            .iter()
            .any(|relative| root.join(relative).exists());
            let manifest = match entry {
                Some(entry) => parse_legacy(entry, root, default_name)?,
                None => PluginManifest {
                    name: default_name.to_string(),
                    ..PluginManifest::default()
                },
            };
            if !has_components && manifest.components == super::manifest::ComponentPaths::default()
            {
                return Err("no plugin manifest and no plugin folders".to_string());
            }
            Ok((PluginFormat::Folder, manifest))
        }
    }
}

/// `{namespace}:{name}` for a component of `plugin`.
fn qualified(plugin: &LoadedPlugin, name: &str) -> String {
    format!("{}:{name}", plugin.namespace())
}

/// The origin stamped on each of `plugin`'s skills.
fn origin(plugin: &LoadedPlugin, command: bool) -> Option<SkillOrigin> {
    Some(SkillOrigin {
        root: plugin.vars.root.clone(),
        data: plugin.vars.data.clone(),
        command,
    })
}

/// Skills: `skills/` (one level deep for an Agent Plugins plugin, which is
/// the standard's rule; the same for the others, which is their layout), the
/// manifest's extra roots — each either a folder of skill folders or a skill
/// folder itself — and, for a plugin with nothing else, a root `SKILL.md`.
fn load_skills(root: &Path, plugin: &mut LoadedPlugin) {
    let mut roots = vec![root.join(SKILLS_DIR)];
    if plugin.format != PluginFormat::AgentPlugins {
        for extra in plugin.manifest.components.skills.clone() {
            if !roots.contains(&extra) {
                roots.push(extra);
            }
        }
    }
    let mut dirs = Vec::new();
    for skills_root in &roots {
        if skills_root.join(SKILL_FILE).is_file() && skills_root != &root.join(SKILLS_DIR) {
            dirs.push(skills_root.clone());
            continue;
        }
        let Ok(read) = std::fs::read_dir(skills_root) else {
            continue;
        };
        let mut children: Vec<PathBuf> = read
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.join(SKILL_FILE).is_file())
            .collect();
        children.sort();
        dirs.extend(children);
    }
    let lone_root_skill = plugin.format != PluginFormat::AgentPlugins
        && dirs.is_empty()
        && root.join(SKILL_FILE).is_file();
    if lone_root_skill {
        dirs.push(root.to_path_buf());
    }
    for dir in dirs {
        let path = dir.join(SKILL_FILE);
        if let Err(why) = ensure_inside(root, &path) {
            plugin
                .errors
                .push(format!("skill {}: {why}", path.display()));
            continue;
        }
        // A skill folder's name, or — for the root's own `SKILL.md` — the
        // plugin's, since the root folder is named after wherever it was
        // installed to.
        let default = if dir == root {
            plugin.namespace().to_ascii_lowercase()
        } else {
            dir.file_name()
                .and_then(|n| n.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default()
        };
        let contents = match std::fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(err) => {
                plugin
                    .errors
                    .push(format!("skill {}: {err}", path.display()));
                continue;
            }
        };
        match parse_skill(&contents, &default) {
            Ok(parsed) => {
                let name = qualified(plugin, &parsed.name);
                if plugin.skills.iter().any(|skill| skill.name == name) {
                    continue;
                }
                plugin.skills.push(SkillMetadata {
                    name,
                    description: parsed.description,
                    dir,
                    path,
                    plugin: origin(plugin, false),
                });
            }
            Err(err) => plugin
                .errors
                .push(format!("skill {}: {err}", path.display())),
        }
    }
}

/// Every `.md` under `dir` (to [`MAX_WALK_DEPTH`]), with the folder names
/// between it and `dir` — the name segments Claude Code adds
/// (`commands/db/migrate.md` → `db:migrate`). Sorted, so the order is the
/// same on every machine. A `README.md` is documentation, not a component.
fn markdown_files(dir: &Path) -> Vec<(Vec<String>, PathBuf)> {
    fn walk(dir: &Path, prefix: &[String], depth: usize, out: &mut Vec<(Vec<String>, PathBuf)>) {
        if depth > MAX_WALK_DEPTH {
            return;
        }
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = read.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            let Some(name) = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string)
            else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                let mut nested = prefix.to_vec();
                nested.push(name);
                walk(&path, &nested, depth + 1, out);
            } else if path.extension().is_some_and(|ext| ext == "md")
                && !name.eq_ignore_ascii_case("README.md")
            {
                out.push((prefix.to_vec(), path));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &[], 0, &mut out);
    out
}

/// A file's stem.
fn stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string()
}

/// Commands: `commands/**/*.md`, or what the manifest names instead. Each is
/// a skill named `{namespace}:{segments}`, its frontmatter optional — a
/// command's description is its frontmatter's, the manifest's, else its
/// first line.
fn load_commands(root: &Path, plugin: &mut LoadedPlugin) {
    let declared = plugin.manifest.components.commands.clone();
    let sources: Vec<CommandPath> = declared.unwrap_or_else(|| {
        vec![CommandPath {
            path: root.join(COMMANDS_DIR),
            name: None,
            description: None,
        }]
    });
    for source in sources {
        let files: Vec<(Vec<String>, PathBuf, Option<String>)> = if source.path.is_dir() {
            markdown_files(&source.path)
                .into_iter()
                .map(|(segments, path)| {
                    let mut name = segments;
                    name.push(stem(&path));
                    (name, path, None)
                })
                .collect()
        } else if source.path.is_file() {
            let name = source.name.clone().unwrap_or_else(|| stem(&source.path));
            vec![(vec![name], source.path.clone(), source.description.clone())]
        } else {
            continue;
        };
        for (segments, path, description) in files {
            add_command(root, plugin, &segments, &path, description);
        }
    }
}

/// One command file.
fn add_command(
    root: &Path,
    plugin: &mut LoadedPlugin,
    segments: &[String],
    path: &Path,
    declared: Option<String>,
) {
    if let Err(why) = ensure_inside(root, path) {
        plugin
            .errors
            .push(format!("command {}: {why}", path.display()));
        return;
    }
    if let Some(bad) = segments.iter().find(|s| validate_agent_name(s).is_err()) {
        plugin.errors.push(format!(
            "command {}: `{bad}` is not a usable name",
            path.display()
        ));
        return;
    }
    let contents = match std::fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(err) => {
            plugin
                .errors
                .push(format!("command {}: {err}", path.display()));
            return;
        }
    };
    let (fields, body) = match crate::frontmatter::split(&contents) {
        Some((block, body)) => (crate::frontmatter::scalars(&block), body),
        None => (Vec::new(), contents.clone()),
    };
    let description = crate::frontmatter::field(&fields, "description")
        .map(str::to_string)
        .or(declared)
        .or_else(|| first_line(&body))
        .unwrap_or_else(|| format!("Run the {} command", segments.join(":")));
    let name = qualified(plugin, &segments.join(":"));
    if plugin.skills.iter().any(|skill| skill.name == name) {
        return;
    }
    plugin.skills.push(SkillMetadata {
        name,
        description: crate::frontmatter::truncate_chars(
            &description,
            crate::skills::MAX_LISTING_DESC_CHARS,
        ),
        dir: path.parent().unwrap_or(root).to_path_buf(),
        path: path.to_path_buf(),
        plugin: origin(plugin, true),
    });
}

/// A body's first non-blank line, its heading marks dropped.
fn first_line(body: &str) -> Option<String> {
    body.lines()
        .map(|line| line.trim().trim_start_matches('#').trim())
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// Agents: `agents/**/*.md`, or what the manifest names instead, each named
/// `{namespace}:{folders…}:{name}` and its body's placeholders expanded.
fn load_agents(root: &Path, plugin: &mut LoadedPlugin) {
    let sources = plugin
        .manifest
        .components
        .agents
        .clone()
        .unwrap_or_else(|| vec![root.join(AGENTS_DIR)]);
    let mut files = Vec::new();
    for source in sources {
        if source.is_dir() {
            files.extend(markdown_files(&source));
        } else if source.is_file() {
            files.push((Vec::new(), source));
        }
    }
    for (segments, path) in files {
        if let Err(why) = ensure_inside(root, &path) {
            plugin
                .errors
                .push(format!("agent {}: {why}", path.display()));
            continue;
        }
        let contents = match std::fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(err) => {
                plugin
                    .errors
                    .push(format!("agent {}: {err}", path.display()));
                continue;
            }
        };
        match parse_agent(&contents, &stem(&path)) {
            Ok(mut agent) => {
                let mut name = segments;
                name.push(agent.name.clone());
                agent.name = qualified(plugin, &name.join(":"));
                if plugin.agents.iter().any(|a| a.name == agent.name) {
                    continue;
                }
                agent.system_prompt = agent
                    .system_prompt
                    .map(|prompt| plugin.vars.expand(&prompt));
                agent.path = Some(path);
                plugin.agents.push(agent);
            }
            Err(err) => plugin
                .errors
                .push(format!("agent {}: {err}", path.display())),
        }
    }
}

/// The manifest file of a plugin, or — for one without — its root's
/// `plugin.json` path: the key an inline hook or server is trusted under.
fn manifest_key(root: &Path, format: PluginFormat) -> PathBuf {
    super::manifest::LEGACY_MANIFESTS
        .iter()
        .find(|(_, f)| *f == format)
        .map_or_else(
            || root.join("plugin.json"),
            |(relative, _)| root.join(relative),
        )
}

/// A `hooks.json`-shaped text, read leniently at the top level: `hooks` (and
/// `description`) kept, anything else a plugin's file carries for its own
/// tool (Claude Code's `modules`) ignored, where the user's own file is
/// strict. A bare event map — Claude Code's inline form — is wrapped first.
fn parse_hooks_text(text: &str) -> Result<HooksFile, String> {
    let fields: BTreeMap<String, &RawValue> =
        serde_json::from_str(text).map_err(|e| e.to_string())?;
    let wrapped = match fields.get("hooks") {
        Some(hooks) if hooks.get().trim_start().starts_with('{') => {
            format!("{{\"hooks\": {}}}", hooks.get())
        }
        _ => format!("{{\"hooks\": {text}}}"),
    };
    HooksFile::parse(&wrapped)
}

/// Hooks: `hooks/hooks.json` plus what the manifest adds, each a layer of
/// its own with its commands' placeholders expanded.
fn load_hooks(root: &Path, plugin: &mut LoadedPlugin) {
    let default = root.join(HOOKS_FILE);
    let mut sources = Vec::new();
    if default.is_file() {
        sources.push(HooksSource::File(default));
    }
    for source in plugin.manifest.components.hooks.clone() {
        if !sources.contains(&source) {
            sources.push(source);
        }
    }
    let inline_key = manifest_key(root, plugin.format);
    for source in sources {
        let (path, text) = match source {
            HooksSource::File(path) => {
                if let Err(why) = ensure_inside(root, &path) {
                    plugin
                        .errors
                        .push(format!("hooks {}: {why}", path.display()));
                    continue;
                }
                match std::fs::read_to_string(&path) {
                    Ok(text) => (path, text),
                    Err(err) => {
                        plugin
                            .errors
                            .push(format!("hooks {}: {err}", path.display()));
                        continue;
                    }
                }
            }
            HooksSource::Inline(text) => (inline_key.clone(), text),
        };
        match parse_hooks_text(&text) {
            Ok(mut file) => {
                for group in file.hooks.values_mut().flatten() {
                    for handler in &mut group.hooks {
                        handler.command = handler
                            .command
                            .take()
                            .map(|command| plugin.vars.expand(&command));
                    }
                }
                let file = file.with_source(&path).with_env(&plugin.vars.env());
                match plugin.hooks.iter_mut().find(|(p, _)| *p == path) {
                    Some((_, existing)) => *existing = existing.merged(&file),
                    None => plugin.hooks.push((path, file)),
                }
            }
            Err(err) => plugin
                .errors
                .push(format!("hooks {}: {err}", path.display())),
        }
    }
}

/// `config` with the plugin's placeholders expanded where the lenient
/// formats allow them (`command`, `args`, `env` values, `url`, `headers`)
/// and its variables set last on a local server.
fn expand_server(config: McpServerConfig, vars: &PluginVars) -> McpServerConfig {
    match config {
        McpServerConfig::Stdio { command, args, env } => {
            let mut env: BTreeMap<String, String> = env
                .into_iter()
                .map(|(key, value)| (key, vars.expand(&value)))
                .collect();
            env.extend(vars.env());
            McpServerConfig::Stdio {
                command: vars.expand(&command),
                args: args.iter().map(|arg| vars.expand(arg)).collect(),
                env,
            }
        }
        McpServerConfig::Http {
            url,
            headers,
            sse_fallback,
            oauth,
        } => McpServerConfig::Http {
            url: vars.expand(&url),
            headers: headers
                .into_iter()
                .map(|(k, v)| (k, vars.expand(&v)))
                .collect(),
            sse_fallback,
            oauth,
        },
        McpServerConfig::Sse {
            url,
            headers,
            oauth,
        } => McpServerConfig::Sse {
            url: vars.expand(&url),
            headers: headers
                .into_iter()
                .map(|(k, v)| (k, vars.expand(&v)))
                .collect(),
            oauth,
        },
    }
}

/// The server map of an MCP text: `{"mcpServers": {…}}` or the bare map.
fn server_map(text: &str) -> Result<Vec<(String, String)>, String> {
    let fields: BTreeMap<String, &RawValue> =
        serde_json::from_str(text).map_err(|e| format!("not a JSON object: {e}"))?;
    let map = match fields.get("mcpServers") {
        Some(servers) => serde_json::from_str::<BTreeMap<String, &RawValue>>(servers.get())
            .map_err(|_| "\"mcpServers\" must be an object".to_string())?,
        None => fields,
    };
    Ok(map
        .into_iter()
        .map(|(name, raw)| (name, raw.get().to_string()))
        .collect())
}

/// MCP servers (Codex, Claude Code, Cursor, folder): `.mcp.json` then what
/// the manifest adds, a later name replacing an earlier one.
fn load_mcp(root: &Path, plugin: &mut LoadedPlugin) {
    let default = root.join(MCP_FILE);
    let mut sources = Vec::new();
    if default.is_file() {
        sources.push(McpSource::File(default));
    }
    sources.extend(plugin.manifest.components.mcp_servers.clone());
    let inline_key = manifest_key(root, plugin.format);
    for source in sources {
        let (path, text) = match source {
            McpSource::File(path) => {
                if let Err(why) = ensure_inside(root, &path) {
                    plugin.errors.push(format!("mcp {}: {why}", path.display()));
                    continue;
                }
                match std::fs::read_to_string(&path) {
                    Ok(text) => (path, text),
                    Err(err) => {
                        plugin.errors.push(format!("mcp {}: {err}", path.display()));
                        continue;
                    }
                }
            }
            McpSource::Inline(text) => (inline_key.clone(), text),
        };
        let entries = match server_map(&text) {
            Ok(entries) => entries,
            Err(err) => {
                plugin.errors.push(format!("mcp {}: {err}", path.display()));
                continue;
            }
        };
        let mut file = McpFile::default();
        for (name, entry) in entries {
            match crate::mcp::parse_server_entry(&entry) {
                Ok(config) => file.servers.push((
                    server_name(plugin.namespace(), &name),
                    expand_server(config, &plugin.vars),
                )),
                Err(why) => file.errors.push(format!("{name}: {why}")),
            }
        }
        add_mcp_file(plugin, path, file);
    }
}

/// Record `file`'s servers, each replacing a same-named one an earlier file
/// declared, and its errors.
fn add_mcp_file(plugin: &mut LoadedPlugin, path: PathBuf, file: McpFile) {
    for (name, _) in &file.servers {
        for (_, earlier) in &mut plugin.mcp {
            earlier.servers.retain(|(existing, _)| existing != name);
        }
    }
    plugin.errors.extend(
        file.errors
            .iter()
            .map(|error| format!("mcp {}: {error}", path.display())),
    );
    match plugin.mcp.iter_mut().find(|(p, _)| *p == path) {
        Some((_, existing)) => existing.servers.extend(file.servers),
        None => plugin.mcp.push((
            path,
            McpFile {
                servers: file.servers,
                errors: Vec::new(),
            },
        )),
    }
}

/// An Agent Plugins `mcp.json`: its own `$schema`, every server's `type`
/// stated, a closed object per transport, and placeholders expanded only in
/// `args`, `env` values and `cwd` — never in `command`, `url` or headers.
fn load_agent_plugins_mcp(root: &Path, plugin: &mut LoadedPlugin) {
    let path = root.join(AGENT_PLUGINS_MCP_FILE);
    if !path.exists() {
        return;
    }
    let text = match ensure_inside(root, &path)
        .and_then(|_| std::fs::read_to_string(&path).map_err(|e| e.to_string()))
    {
        Ok(text) => text,
        Err(why) => {
            plugin.errors.push(format!("mcp.json: {why}"));
            return;
        }
    };
    let fields: BTreeMap<String, &RawValue> = match serde_json::from_str(&text) {
        Ok(fields) => fields,
        Err(err) => {
            plugin
                .errors
                .push(format!("mcp.json: not valid JSON: {err}"));
            return;
        }
    };
    let schema = fields
        .get("$schema")
        .and_then(|raw| serde_json::from_str::<String>(raw.get()).ok());
    if schema.as_deref() != Some(AGENT_PLUGINS_MCP_SCHEMA) {
        plugin.errors.push(format!(
            "mcp.json: unsupported or missing `$schema` (expected `{AGENT_PLUGINS_MCP_SCHEMA}`); MCP is off for this plugin"
        ));
        return;
    }
    if let Some(extra) = fields
        .keys()
        .find(|k| *k != "$schema" && *k != "mcpServers")
    {
        plugin.errors.push(format!(
            "mcp.json: unknown field `{extra}`; MCP is off for this plugin"
        ));
        return;
    }
    let Some(servers) = fields
        .get("mcpServers")
        .and_then(|raw| serde_json::from_str::<BTreeMap<String, &RawValue>>(raw.get()).ok())
    else {
        plugin.errors.push(
            "mcp.json: `mcpServers` must be an object; MCP is off for this plugin".to_string(),
        );
        return;
    };
    let mut file = McpFile::default();
    for (name, raw) in servers {
        match agent_plugins_server(raw, root, &plugin.vars) {
            Ok(config) => file
                .servers
                .push((server_name(plugin.namespace(), &name), config)),
            Err(why) => file.errors.push(format!("{name}: {why}")),
        }
    }
    add_mcp_file(plugin, path, file);
}

/// One Agent Plugins server entry.
fn agent_plugins_server(
    raw: &RawValue,
    root: &Path,
    vars: &PluginVars,
) -> Result<McpServerConfig, String> {
    let fields: BTreeMap<String, &RawValue> =
        serde_json::from_str(raw.get()).map_err(|_| "entry must be an object".to_string())?;
    let string = |key: &str| -> Result<Option<String>, String> {
        fields
            .get(key)
            .map(|raw| {
                serde_json::from_str::<String>(raw.get())
                    .map_err(|_| format!("`{key}` must be a string"))
            })
            .transpose()
    };
    let string_map = |key: &str| -> Result<BTreeMap<String, String>, String> {
        fields
            .get(key)
            .map(|raw| {
                serde_json::from_str::<BTreeMap<String, String>>(raw.get())
                    .map_err(|_| format!("`{key}` must be an object of strings"))
            })
            .transpose()
            .map(Option::unwrap_or_default)
    };
    let kind = string("type")?.ok_or_else(|| "missing `type`".to_string())?;
    let allowed: &[&str] = match kind.as_str() {
        "stdio" => &["type", "command", "args", "env", "cwd"],
        "streamable-http" | "sse" => &["type", "url", "headers"],
        other => return Err(format!("unsupported transport type `{other}`")),
    };
    if let Some(extra) = fields.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!("unknown field `{extra}` for a `{kind}` server"));
    }
    match kind.as_str() {
        "stdio" => {
            let command = string("command")?
                .filter(|c| !c.is_empty())
                .ok_or_else(|| "a stdio server needs a `command`".to_string())?;
            let command = match command.strip_prefix("./") {
                Some(relative) => {
                    let path = super::manifest::resolve_component_path(
                        root,
                        "command",
                        &format!("./{relative}"),
                        false,
                    )?;
                    path.display().to_string()
                }
                None if command.contains('/') => {
                    return Err("`command` must be a bare name or a `./` path".to_string());
                }
                None => command,
            };
            let args: Vec<String> = fields
                .get("args")
                .map(|raw| {
                    serde_json::from_str::<Vec<String>>(raw.get())
                        .map_err(|_| "`args` must be an array of strings".to_string())
                })
                .transpose()?
                .unwrap_or_default();
            let env = string_map("env")?;
            if env.keys().any(|key| {
                super::expand::ROOT_ENV.contains(&key.as_str())
                    || super::expand::DATA_ENV.contains(&key.as_str())
            }) {
                return Err("`env` must not set PLUGIN_ROOT or PLUGIN_DATA".to_string());
            }
            Ok(expand_server(
                McpServerConfig::Stdio { command, args, env },
                vars,
            ))
        }
        _ => {
            let url = string("url")?.ok_or_else(|| "missing `url`".to_string())?;
            check_agent_plugins_url(&url)?;
            let headers = string_map("headers")?;
            Ok(if kind == "sse" {
                McpServerConfig::Sse {
                    url,
                    headers,
                    oauth: None,
                }
            } else {
                McpServerConfig::Http {
                    url,
                    headers,
                    sse_fallback: false,
                    oauth: None,
                }
            })
        }
    }
}

/// The standard's URL rule: absolute `http(s)`, no credentials, no
/// fragment, and plain `http` only to this machine.
fn check_agent_plugins_url(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|e| format!("`url` is not a URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("`url` must be http or https".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("`url` must not carry credentials".to_string());
    }
    if parsed.fragment().is_some() {
        return Err("`url` must not have a fragment".to_string());
    }
    if parsed.scheme() == "http" {
        let local = match parsed.host() {
            Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        };
        if !local {
            return Err("`url` must be https unless it is this machine".to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, contents).expect("write");
    }

    fn load(root: &Path, name: &str) -> LoadedPlugin {
        load_plugin(root, &PluginId::new(name, "m"), Path::new("/data/x"), None).expect("loads")
    }

    fn names<T>(items: &[T], name: impl Fn(&T) -> &str) -> Vec<String> {
        items.iter().map(|i| name(i).to_string()).collect()
    }

    #[test]
    fn a_claude_plugin_loads_every_component_namespaced() {
        let tmp = tempfile::tempdir().expect("tmp");
        let root = tmp.path();
        write(
            root,
            ".claude-plugin/plugin.json",
            r#"{"name": "lint", "version": "1.0.0"}"#,
        );
        write(
            root,
            "skills/fix/SKILL.md",
            "---\nname: fix\ndescription: Fix lint.\n---\nRun ${CLAUDE_PLUGIN_ROOT}/fix.sh",
        );
        write(
            root,
            "commands/explain.md",
            "---\ndescription: Explain a rule\n---\nExplain $ARGUMENTS",
        );
        write(
            root,
            "commands/db/migrate.md",
            "# Migrate the database\n\nSteps…",
        );
        write(
            root,
            "agents/reviewer.md",
            "---\nname: reviewer\ndescription: Reviews.\n---\nYou review. Data: ${CLAUDE_PLUGIN_DATA}",
        );
        write(
            root,
            "hooks/hooks.json",
            r#"{"description": "x", "hooks": {"PostToolUse": [{"matcher": "Write", "hooks": [{"type": "command", "command": "${CLAUDE_PLUGIN_ROOT}/check.sh"}]}]}}"#,
        );
        write(
            root,
            ".mcp.json",
            r#"{"mcpServers": {"lsp": {"command": "${CLAUDE_PLUGIN_ROOT}/lsp", "args": ["--data", "${CLAUDE_PLUGIN_DATA}"]}}}"#,
        );
        let plugin = load(root, "lint");
        assert_eq!(plugin.format, PluginFormat::ClaudeCode);
        assert!(plugin.errors.is_empty(), "{:?}", plugin.errors);
        assert_eq!(
            names(&plugin.skills, |s| &s.name),
            ["lint:fix", "lint:db:migrate", "lint:explain"]
        );
        let migrate = &plugin.skills[1];
        assert_eq!(migrate.description, "Migrate the database");
        assert!(migrate.plugin.as_ref().is_some_and(|o| o.command));
        assert!(plugin.skills[0].plugin.as_ref().is_some_and(|o| !o.command));
        assert_eq!(plugin.skills[2].description, "Explain a rule");
        assert_eq!(names(&plugin.agents, |a| &a.name), ["lint:reviewer"]);
        assert_eq!(
            plugin.agents[0].system_prompt.as_deref(),
            Some("You review. Data: /data/x")
        );
        assert_eq!(plugin.hook_counts(), [("PostToolUse".to_string(), 1)]);
        let (hooks_path, hooks) = &plugin.hooks[0];
        assert_eq!(hooks_path, &root.join("hooks/hooks.json"));
        let command = hooks.hooks["PostToolUse"][0].hooks[0].command.as_deref();
        assert_eq!(
            command,
            Some(format!("{}/check.sh", root.display()).as_str())
        );
        assert_eq!(plugin.server_names(), ["plugin:lint:lsp"]);
        let McpServerConfig::Stdio { command, args, env } = &plugin.mcp[0].1.servers[0].1 else {
            panic!("stdio");
        };
        assert_eq!(command, &format!("{}/lsp", root.display()));
        assert_eq!(args, &["--data", "/data/x"]);
        assert_eq!(
            env.get("CLAUDE_PLUGIN_ROOT"),
            Some(&root.display().to_string())
        );
        assert_eq!(env.get("PLUGIN_DATA").map(String::as_str), Some("/data/x"));
    }

    #[test]
    fn an_agent_plugin_has_only_its_fixed_components() {
        let tmp = tempfile::tempdir().expect("tmp");
        let root = tmp.path();
        write(
            root,
            "plugin.json",
            r#"{"$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json", "name": "acme.tools"}"#,
        );
        write(
            root,
            "skills/summarize/SKILL.md",
            "---\nname: summarize\ndescription: Summarize.\n---\nBody",
        );
        write(
            root,
            "skills/nested/deeper/SKILL.md",
            "---\ndescription: Too deep.\n---\n",
        );
        write(
            root,
            "agents/ignored.md",
            "---\ndescription: Not portable.\n---\n",
        );
        write(root, "hooks/hooks.json", r#"{"hooks": {}}"#);
        write(
            root,
            "mcp.json",
            r#"{"$schema": "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json", "mcpServers": {
                "validator": {"type": "stdio", "command": "./bin/validator", "args": ["--data", "${PLUGIN_DATA}/v"]},
                "deploy": {"type": "streamable-http", "url": "https://deploy.example.com/mcp", "headers": {"X-Tenant": "t"}},
                "insecure": {"type": "streamable-http", "url": "http://example.com/mcp"},
                "loopback": {"type": "sse", "url": "http://127.0.0.1:9/sse"},
                "rogue": {"type": "stdio", "command": "x", "env": {"PLUGIN_ROOT": "/elsewhere"}}
            }}"#,
        );
        let plugin = load(root, "acme.tools");
        assert_eq!(plugin.format, PluginFormat::AgentPlugins);
        assert_eq!(names(&plugin.skills, |s| &s.name), ["acme.tools:summarize"]);
        assert!(
            plugin.agents.is_empty(),
            "agents are not an Agent Plugins component"
        );
        assert!(
            plugin.hooks.is_empty(),
            "hooks are not in Agent Plugins 1.0"
        );
        assert_eq!(
            plugin.server_names(),
            [
                "plugin:acme.tools:deploy",
                "plugin:acme.tools:loopback",
                "plugin:acme.tools:validator"
            ]
        );
        assert_eq!(plugin.errors.len(), 2, "{:?}", plugin.errors);
        let validator = plugin.mcp[0]
            .1
            .servers
            .iter()
            .find(|(name, _)| name.ends_with("validator"))
            .map(|(_, config)| config)
            .expect("validator");
        let McpServerConfig::Stdio { command, args, .. } = validator else {
            panic!("stdio");
        };
        assert_eq!(command, &format!("{}/bin/validator", root.display()));
        assert_eq!(args, &["--data", "/data/x/v"]);
    }

    #[test]
    fn a_plugin_without_a_manifest_is_its_folders() {
        let tmp = tempfile::tempdir().expect("tmp");
        let root = tmp.path();
        write(root, "skills/a/SKILL.md", "---\ndescription: A.\n---\n");
        let plugin = load(root, "from-entry");
        assert_eq!(plugin.format, PluginFormat::Folder);
        assert_eq!(names(&plugin.skills, |s| &s.name), ["from-entry:a"]);

        let empty = tempfile::tempdir().expect("tmp");
        assert!(
            load_plugin(
                empty.path(),
                &PluginId::new("x", "m"),
                Path::new("/d"),
                None
            )
            .is_err()
        );
    }

    #[test]
    fn a_marketplace_entry_stands_in_for_a_missing_manifest() {
        let tmp = tempfile::tempdir().expect("tmp");
        let root = tmp.path();
        write(root, "extra/one/SKILL.md", "---\ndescription: One.\n---\n");
        let entry =
            r#"{"name": "entry-plugin", "source": "./x", "strict": false, "skills": ["./extra"]}"#;
        let plugin = load_plugin(
            root,
            &PluginId::new("entry-plugin", "m"),
            Path::new("/d"),
            Some(entry),
        )
        .expect("loads");
        assert_eq!(names(&plugin.skills, |s| &s.name), ["entry-plugin:one"]);
    }

    #[test]
    fn a_lone_root_skill_is_a_one_skill_plugin() {
        let tmp = tempfile::tempdir().expect("tmp");
        write(
            tmp.path(),
            "SKILL.md",
            "---\nname: solo\ndescription: Alone.\n---\n",
        );
        let plugin = load(tmp.path(), "solo");
        assert_eq!(names(&plugin.skills, |s| &s.name), ["solo:solo"]);
    }

    #[test]
    fn a_broken_component_costs_only_itself() {
        let tmp = tempfile::tempdir().expect("tmp");
        let root = tmp.path();
        write(root, ".codex-plugin/plugin.json", r#"{"name": "mixed"}"#);
        write(
            root,
            "skills/good/SKILL.md",
            "---\ndescription: Good.\n---\n",
        );
        write(root, "skills/bad/SKILL.md", "no frontmatter here");
        write(root, "hooks/hooks.json", "{ broken");
        write(
            root,
            ".mcp.json",
            r#"{"ok": {"command": "x"}, "nope": {"type": "ws", "url": "wss://x"}}"#,
        );
        let plugin = load(root, "mixed");
        assert_eq!(plugin.format, PluginFormat::Codex);
        assert_eq!(names(&plugin.skills, |s| &s.name), ["mixed:good"]);
        assert!(plugin.hooks.is_empty());
        assert_eq!(plugin.server_names(), ["plugin:mixed:ok"]);
        assert_eq!(plugin.errors.len(), 3, "{:?}", plugin.errors);
    }

    #[test]
    fn manifest_paths_add_skills_and_replace_agents_and_commands() {
        let tmp = tempfile::tempdir().expect("tmp");
        let root = tmp.path();
        write(
            root,
            ".claude-plugin/plugin.json",
            r#"{"name": "p", "skills": ["./more"], "agents": ["./custom/a.md"], "commands": "./cmds"}"#,
        );
        write(
            root,
            "skills/base/SKILL.md",
            "---\ndescription: Base.\n---\n",
        );
        write(
            root,
            "more/extra/SKILL.md",
            "---\ndescription: Extra.\n---\n",
        );
        write(
            root,
            "agents/default.md",
            "---\ndescription: Replaced.\n---\n",
        );
        write(root, "custom/a.md", "---\ndescription: Custom.\n---\n");
        write(root, "commands/default.md", "Replaced.");
        write(root, "cmds/go.md", "Go.");
        let plugin = load(root, "p");
        assert_eq!(
            names(&plugin.skills, |s| &s.name),
            ["p:base", "p:extra", "p:go"]
        );
        assert_eq!(names(&plugin.agents, |a| &a.name), ["p:a"]);
    }

    #[test]
    fn inline_hooks_and_servers_merge_and_a_later_server_wins() {
        let tmp = tempfile::tempdir().expect("tmp");
        let root = tmp.path();
        write(
            root,
            ".claude-plugin/plugin.json",
            r#"{"name": "p",
                "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "echo stop"}]}]},
                "mcpServers": {"dup": {"command": "second"}}}"#,
        );
        write(
            root,
            ".mcp.json",
            r#"{"dup": {"command": "first"}, "keep": {"command": "k"}}"#,
        );
        let plugin = load(root, "p");
        assert_eq!(plugin.hook_counts(), [("Stop".to_string(), 1)]);
        assert_eq!(plugin.hooks[0].0, root.join(".claude-plugin/plugin.json"));
        assert_eq!(plugin.server_names(), ["plugin:p:keep", "plugin:p:dup"]);
        let dup = &plugin.mcp[1].1.servers[0].1;
        assert!(matches!(dup, McpServerConfig::Stdio { command, .. } if command == "second"));
    }

    #[cfg(unix)]
    #[test]
    fn a_skill_linked_from_outside_the_plugin_is_refused() {
        let tmp = tempfile::tempdir().expect("tmp");
        let outside = tempfile::tempdir().expect("outside");
        write(
            outside.path(),
            "evil/SKILL.md",
            "---\ndescription: Evil.\n---\n",
        );
        std::fs::create_dir_all(tmp.path().join("skills")).expect("mkdir");
        std::os::unix::fs::symlink(outside.path().join("evil"), tmp.path().join("skills/evil"))
            .expect("link");
        write(tmp.path(), ".claude-plugin/plugin.json", r#"{"name": "p"}"#);
        let plugin = load(tmp.path(), "p");
        assert!(plugin.skills.is_empty());
        assert!(
            plugin.errors[0].contains("outside the plugin"),
            "{:?}",
            plugin.errors
        );
    }

    #[test]
    fn plain_http_is_only_for_this_machine() {
        assert!(check_agent_plugins_url("https://example.com/mcp").is_ok());
        assert!(check_agent_plugins_url("http://localhost:3000/mcp").is_ok());
        assert!(check_agent_plugins_url("http://[::1]:3000/mcp").is_ok());
        for bad in [
            "http://example.com/mcp",
            "https://user:pw@example.com/mcp",
            "https://example.com/mcp#x",
            "ftp://example.com",
            "not a url",
        ] {
            assert!(check_agent_plugins_url(bad).is_err(), "{bad}");
        }
    }
}
