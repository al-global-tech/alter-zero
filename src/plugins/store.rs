//! The filesystem-and-git half of plugins: adding, updating and removing
//! marketplaces, installing and uninstalling plugins (`docs/plugins.md`
//! *Installed plugins on disk*).
//!
//! Every operation runs on a worker thread at the boundary (a clone takes
//! seconds, a slow network far longer), so each one here is plain blocking
//! code, polled for cancellation and bounded in time. Three rules hold
//! throughout:
//!
//! - **Nothing outside `{config_home}/plugins/` is ever deleted.** A local
//!   marketplace's plugin loaded in place is only forgotten on uninstall.
//! - **A change lands whole or not at all.** A clone or a copy is staged
//!   beside its destination and renamed into place once it is known good —
//!   its catalog parses, its plugin loads — so a failure leaves nothing
//!   behind and a reinstall never leaves a half-copied plugin.
//! - **git never asks anything.** No credential prompt, no ssh passphrase,
//!   no host-key question: run detached from the terminal
//!   (`subprocess::spawn_shell_with`) with `GIT_TERMINAL_PROMPT=0` and ssh
//!   in batch mode, a private repository fails with git's own message
//!   instead of a prompt fighting the TUI for the keyboard.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::components::load_plugin;
use super::id::{PluginId, reserved_owner};
use super::marketplace::{EntrySource, Marketplace, find_catalog, parse_marketplace};
use super::source::MarketplaceSource;
use super::state::{InstalledRecord, MarketplaceRecord, PluginsFile, update_file};
use crate::stream::CancelToken;

/// How long one git command may run before it is stopped — a clone over a
/// slow link included, a hung connection excluded.
pub const GIT_TIMEOUT: Duration = Duration::from_secs(600);

/// How much of a git command's output is kept for its error message.
const GIT_OUTPUT_MAX_BYTES: usize = 16 * 1024;

/// Where plugins live on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPaths {
    /// `plugins.json`.
    pub file: PathBuf,
    /// The folder holding `marketplaces/`, `cache/` and `data/`.
    pub dir: PathBuf,
}

impl PluginPaths {
    #[must_use]
    pub const fn new(file: PathBuf, dir: PathBuf) -> Self {
        Self { file, dir }
    }

    /// `{config_home}/plugins.json` and `{config_home}/plugins/`.
    #[must_use]
    pub fn under(config_home: &Path) -> Self {
        Self::new(
            config_home.join("plugins.json"),
            config_home.join("plugins"),
        )
    }

    /// Where git marketplaces are cloned.
    #[must_use]
    pub fn marketplaces(&self) -> PathBuf {
        self.dir.join("marketplaces")
    }

    /// Where installed copies live.
    #[must_use]
    pub fn cache(&self) -> PathBuf {
        self.dir.join("cache")
    }

    /// The installed copy of `id`.
    #[must_use]
    pub fn install_root(&self, id: &PluginId) -> PathBuf {
        self.cache().join(&id.marketplace).join(&id.name)
    }

    /// The data folder of `id`.
    #[must_use]
    pub fn data_dir(&self, id: &PluginId) -> PathBuf {
        self.dir.join("data").join(id.data_dir_name())
    }

    /// Is `path` something this app put on disk — and so may delete?
    #[must_use]
    pub fn owns(&self, path: &Path) -> bool {
        path.starts_with(&self.dir) && path != self.dir
    }

    /// `plugins.json` as it is on disk; a missing file is an empty one.
    ///
    /// # Errors
    /// A file that cannot be read or does not parse, naming it.
    pub fn read(&self) -> Result<PluginsFile, String> {
        match std::fs::read_to_string(&self.file) {
            Ok(text) => {
                PluginsFile::parse(&text).map_err(|e| format!("{}: {e}", self.file.display()))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(PluginsFile::default()),
            Err(err) => Err(format!("{}: {err}", self.file.display())),
        }
    }

    /// Apply `change` over `plugins.json` as it is on disk now and write it
    /// back atomically; the file as written.
    ///
    /// # Errors
    /// A file that does not parse (left untouched) or cannot be written.
    pub fn update(&self, change: impl FnOnce(&mut PluginsFile)) -> Result<PluginsFile, String> {
        let existing = match std::fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(format!("{}: {err}", self.file.display())),
        };
        let text =
            update_file(&existing, change).map_err(|e| format!("{}: {e}", self.file.display()))?;
        crate::llm::mcp::write_config_file(&self.file, &text)
            .map_err(|e| format!("{}: {e}", self.file.display()))?;
        PluginsFile::parse(&text)
    }
}

/// How git is run: the detach helper (the app's own binary, for a Mac with
/// no `setsid`) and the operation's cancel token.
#[derive(Debug, Clone, Copy, Default)]
pub struct Git<'a> {
    pub detach_helper: Option<&'a Path>,
    pub cancel: Option<&'a CancelToken>,
}

/// `arg` single-quoted for `sh`.
fn sh_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', r"'\''"))
}

/// Keep at most [`GIT_OUTPUT_MAX_BYTES`] of `reader`, its tail.
fn drain(mut reader: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut kept: Vec<u8> = Vec::new();
        let mut buf = [0_u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            kept.extend_from_slice(&buf[..n]);
            if kept.len() > GIT_OUTPUT_MAX_BYTES * 2 {
                kept.drain(..kept.len() - GIT_OUTPUT_MAX_BYTES);
            }
        }
        let start = kept.len().saturating_sub(GIT_OUTPUT_MAX_BYTES);
        String::from_utf8_lossy(&kept[start..]).into_owned()
    })
}

impl Git<'_> {
    /// Run `git {args}` (in `cwd` when given) and return its stdout.
    ///
    /// # Errors
    /// git's own message on a failure, or why it never finished: missing,
    /// cancelled, or over [`GIT_TIMEOUT`].
    pub fn run(&self, args: &[&str], cwd: Option<&Path>) -> Result<String, String> {
        let command = std::iter::once("git".to_string())
            .chain(args.iter().map(|arg| sh_quote(arg)))
            .collect::<Vec<_>>()
            .join(" ");
        let mut child = crate::subprocess::spawn_shell_with(self.detach_helper, &command, |cmd| {
            cmd.env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_OPTIONAL_LOCKS", "0")
                .env("LC_ALL", "C");
            for leaked in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
                cmd.env_remove(leaked);
            }
            if std::env::var_os("GIT_SSH_COMMAND").is_none() {
                cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
            }
            if let Some(cwd) = cwd {
                cmd.current_dir(cwd);
            }
        })
        .map_err(|e| format!("could not run git: {e}"))?;
        let stdout = child.stdout.take().map(drain);
        let stderr = child.stderr.take().map(drain);
        let started = Instant::now();
        let status = loop {
            if let Ok(Some(status)) = child.try_wait() {
                break status;
            }
            let cancelled = self.cancel.is_some_and(CancelToken::is_cancelled);
            if cancelled || started.elapsed() > GIT_TIMEOUT {
                crate::subprocess::kill_process_group(&mut child);
                let _ = child.wait();
                return Err(if cancelled {
                    "cancelled".to_string()
                } else {
                    format!(
                        "git {} took longer than {}s",
                        args[0],
                        GIT_TIMEOUT.as_secs()
                    )
                });
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let out = stdout.and_then(|h| h.join().ok()).unwrap_or_default();
        let err = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
        if status.success() {
            return Ok(out);
        }
        if status.code() == Some(127) {
            return Err("git is not installed".to_string());
        }
        let message = err
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("hint:"))
            .collect::<Vec<_>>()
            .join(" ");
        Err(if message.is_empty() {
            format!("git {} failed ({status})", args[0])
        } else {
            message
        })
    }

    /// A shallow checkout of `url` at `sha`, else `reference`, else the
    /// default branch, into the new folder `dest` — only `subdir` checked
    /// out when one is named (a sparse checkout of a monorepo's plugin).
    /// Fetch-by-commit works where `clone --branch` cannot take a SHA.
    ///
    /// # Errors
    /// git's message; `dest` is left for the caller to remove.
    pub fn checkout(
        &self,
        url: &str,
        reference: Option<&str>,
        sha: Option<&str>,
        subdir: Option<&str>,
        dest: &Path,
    ) -> Result<String, String> {
        std::fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        let dir = Some(dest);
        self.run(&["init", "-q"], dir)?;
        self.run(&["remote", "add", "origin", url], dir)?;
        let target = sha.or(reference).unwrap_or("HEAD");
        let mut fetch = vec!["fetch", "-q", "--depth", "1"];
        if subdir.is_some() {
            fetch.push("--filter=blob:none");
        }
        fetch.extend(["origin", target]);
        self.run(&fetch, dir)?;
        if let Some(subdir) = subdir {
            // The pattern file written directly rather than through
            // `git sparse-checkout set`, which wants a checked-out HEAD that
            // a fresh `init` does not have yet.
            self.run(&["config", "core.sparseCheckout", "true"], dir)?;
            let info = dest.join(".git").join("info");
            std::fs::create_dir_all(&info).map_err(|e| format!("{}: {e}", info.display()))?;
            std::fs::write(info.join("sparse-checkout"), format!("/{subdir}/\n"))
                .map_err(|e| format!("sparse-checkout: {e}"))?;
        }
        self.run(&["checkout", "-q", "--detach", "FETCH_HEAD"], dir)?;
        Ok(self.run(&["rev-parse", "HEAD"], dir)?.trim().to_string())
    }
}

/// A fresh, unused path beside `dir` for staging — dotted so a listing of
/// `dir`'s parent never shows it as a marketplace or a plugin.
fn staging(parent: &Path, what: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    parent.join(format!(".{what}.staging-{}-{nanos}", std::process::id()))
}

/// Remove `path` if this app owns it; anything else is left alone.
fn remove_owned(paths: &PluginPaths, path: &Path) {
    if paths.owns(path) {
        let _ = std::fs::remove_dir_all(path);
    }
}

/// Copy `src` into the new folder `dst`: regular files and folders, `.git`
/// left out; a link followed only when it resolves inside `root` (the
/// plugin), copied as what it names, and dropped otherwise.
fn copy_tree(src: &Path, dst: &Path, root: &Path, depth: usize) -> Result<(), String> {
    if depth > 32 {
        return Err(format!("{} is nested too deeply", src.display()));
    }
    std::fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let entries = std::fs::read_dir(src).map_err(|e| format!("{}: {e}", src.display()))?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        let Ok(meta) = std::fs::symlink_metadata(&from) else {
            continue;
        };
        let resolved = if meta.file_type().is_symlink() {
            match std::fs::canonicalize(&from) {
                Ok(target) if target.starts_with(root) => target,
                _ => continue,
            }
        } else {
            from
        };
        if resolved.is_dir() {
            copy_tree(&resolved, &to, root, depth + 1)?;
        } else if resolved.is_file() {
            std::fs::copy(&resolved, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
    }
    Ok(())
}

/// Copy the plugin at `src` over `dest` as one step: staged beside it,
/// swapped in by rename, the old copy removed after.
fn install_copy(src: &Path, dest: &Path) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| format!("{} has no parent", dest.display()))?;
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let incoming = staging(parent, &name);
    let root = std::fs::canonicalize(src).map_err(|e| format!("{}: {e}", src.display()))?;
    if let Err(err) = copy_tree(&root, &incoming, &root, 0) {
        let _ = std::fs::remove_dir_all(&incoming);
        return Err(err);
    }
    let old = staging(parent, &format!("{name}.old"));
    let had_old = dest.exists();
    if had_old {
        std::fs::rename(dest, &old).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    if let Err(err) = std::fs::rename(&incoming, dest) {
        if had_old {
            let _ = std::fs::rename(&old, dest);
        }
        let _ = std::fs::remove_dir_all(&incoming);
        return Err(format!("{}: {err}", dest.display()));
    }
    if had_old {
        let _ = std::fs::remove_dir_all(&old);
    }
    Ok(())
}

/// What adding a marketplace did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddOutcome {
    /// Added under this name.
    Added(String),
    /// This source was already added, under this name.
    AlreadyAdded(String),
}

impl AddOutcome {
    /// The marketplace's name either way.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Added(name) | Self::AlreadyAdded(name) => name,
        }
    }
}

/// The catalog of the marketplace rooted at `root`.
///
/// # Errors
/// No catalog there, or one that does not parse.
pub fn read_marketplace(root: &Path) -> Result<Marketplace, String> {
    let catalog = find_catalog(root).ok_or_else(|| {
        format!(
            "no marketplace catalog in {} (looked for .claude-plugin/marketplace.json and .agents/plugins/marketplace.json)",
            root.display()
        )
    })?;
    let text =
        std::fs::read_to_string(&catalog).map_err(|e| format!("{}: {e}", catalog.display()))?;
    parse_marketplace(&text, root)
}

/// Refuse a catalog calling itself by a name another publisher reserves.
fn check_reserved(name: &str, source: &MarketplaceSource) -> Result<(), String> {
    let Some(owner) = reserved_owner(name) else {
        return Ok(());
    };
    let theirs = source
        .github_owner()
        .is_some_and(|actual| actual.eq_ignore_ascii_case(owner));
    if theirs {
        Ok(())
    } else {
        Err(format!(
            "the marketplace name `{name}` is reserved for github.com/{owner}, and this source is not theirs"
        ))
    }
}

/// Refuse a name already taken by a different source; `Some(name)` when
/// this very source is already added.
fn check_taken(
    file: &PluginsFile,
    name: &str,
    source: &MarketplaceSource,
) -> Result<Option<String>, String> {
    if let Some(existing) = file.marketplace_with_source(source) {
        return Ok(Some(existing.to_string()));
    }
    if file.marketplaces.contains_key(name) {
        return Err(format!(
            "a marketplace named `{name}` is already added from another source; remove it first"
        ));
    }
    Ok(None)
}

/// Add the marketplace at `source`: a folder is read where it is, a git
/// repository cloned into `plugins/marketplaces/<name>/`.
///
/// # Errors
/// No catalog, a catalog that does not parse, a reserved or taken name, or
/// git's message.
pub fn add_marketplace(
    paths: &PluginPaths,
    source: &MarketplaceSource,
    git: &Git,
) -> Result<AddOutcome, String> {
    let file = paths.read()?;
    if let Some(existing) = file.marketplace_with_source(source) {
        return Ok(AddOutcome::AlreadyAdded(existing.to_string()));
    }
    match source {
        MarketplaceSource::Directory { path } => {
            if !path.is_dir() {
                return Err(format!("{} is not a folder", path.display()));
            }
            let root =
                std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let marketplace = read_marketplace(&root)?;
            check_reserved(&marketplace.name, source)?;
            if let Some(existing) = check_taken(&file, &marketplace.name, source)? {
                return Ok(AddOutcome::AlreadyAdded(existing));
            }
            let name = marketplace.name;
            paths.update(|file| {
                file.marketplaces.insert(
                    name.clone(),
                    MarketplaceRecord {
                        source: source.clone(),
                        root,
                    },
                );
            })?;
            Ok(AddOutcome::Added(name))
        }
        MarketplaceSource::Git { url, reference } => {
            let parent = paths.marketplaces();
            std::fs::create_dir_all(&parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            let incoming = staging(&parent, "marketplace");
            let result = (|| {
                git.checkout(url, reference.as_deref(), None, None, &incoming)?;
                let marketplace = read_marketplace(&incoming)?;
                check_reserved(&marketplace.name, source)?;
                if let Some(existing) = check_taken(&paths.read()?, &marketplace.name, source)? {
                    return Ok(AddOutcome::AlreadyAdded(existing));
                }
                let name = marketplace.name;
                let dest = parent.join(&name);
                remove_owned(paths, &dest);
                std::fs::rename(&incoming, &dest)
                    .map_err(|e| format!("{}: {e}", dest.display()))?;
                let recorded = paths.update(|file| {
                    file.marketplaces.insert(
                        name.clone(),
                        MarketplaceRecord {
                            source: source.clone(),
                            root: dest.clone(),
                        },
                    );
                });
                if let Err(err) = recorded {
                    remove_owned(paths, &dest);
                    return Err(err);
                }
                Ok(AddOutcome::Added(name))
            })();
            remove_owned(paths, &incoming);
            result
        }
    }
}

/// A marketplace the page can install from: its name, root, and whether it
/// is a local folder (whose relative plugins load in place).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketplaceRef {
    pub name: String,
    pub root: PathBuf,
    pub local: bool,
}

impl MarketplaceRef {
    /// The added marketplace `name`, from `file`.
    #[must_use]
    pub fn added(file: &PluginsFile, name: &str) -> Option<Self> {
        file.marketplaces.get(name).map(|record| Self {
            name: name.to_string(),
            root: record.root.clone(),
            local: !record.source.is_git(),
        })
    }
}

/// Install `plugin` from `marketplace` and turn it on.
///
/// A relative source in a local marketplace is loaded in place; anything
/// else is copied into `plugins/cache/<marketplace>/<plugin>/`, a git source
/// fetched first. The plugin must load before anything is recorded, so a
/// broken one is refused rather than installed.
///
/// # Errors
/// The plugin is not listed, its source cannot be installed here, git's
/// message, or the plugin does not load.
pub fn install_plugin(
    paths: &PluginPaths,
    marketplace: &MarketplaceRef,
    plugin: &str,
    git: &Git,
) -> Result<(PluginId, InstalledRecord), String> {
    let catalog = read_marketplace(&marketplace.root)?;
    let entry = catalog
        .entry(plugin)
        .ok_or_else(|| format!("`{plugin}` is not in the {} marketplace", catalog.name))?
        .clone();
    let id = PluginId::new(&entry.name, &marketplace.name);
    let data = paths.data_dir(&id);
    let install_root = paths.install_root(&id);
    let (root, sha) = match &entry.source {
        EntrySource::Unsupported(kind) => {
            return Err(format!("{kind} plugin sources are not supported"));
        }
        EntrySource::Local(path) => {
            let source = super::manifest::ensure_inside(&marketplace.root, path)
                .map_err(|why| format!("`{plugin}`: {why}"))?;
            if marketplace.local {
                (source, None)
            } else {
                load_plugin(&source, &id, &data, Some(&entry.raw))?;
                install_copy(&source, &install_root)?;
                (install_root.clone(), None)
            }
        }
        EntrySource::Git {
            url,
            reference,
            sha,
            subdir,
        } => {
            let parent = paths.cache().join(&id.marketplace);
            std::fs::create_dir_all(&parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            let incoming = staging(&parent, &format!("{}.fetch", id.name));
            let result = (|| {
                let head = git.checkout(
                    url,
                    reference.as_deref(),
                    sha.as_deref(),
                    subdir.as_deref(),
                    &incoming,
                )?;
                let source = match subdir {
                    Some(subdir) => incoming.join(subdir),
                    None => incoming.clone(),
                };
                if !source.is_dir() {
                    return Err(format!(
                        "the repository has no folder `{}`",
                        subdir.as_deref().unwrap_or(".")
                    ));
                }
                load_plugin(&source, &id, &data, Some(&entry.raw))?;
                install_copy(&source, &install_root)?;
                Ok(head)
            })();
            remove_owned(paths, &incoming);
            (install_root.clone(), Some(result?))
        }
    };
    let loaded = load_plugin(&root, &id, &data, Some(&entry.raw))?;
    std::fs::create_dir_all(&data).map_err(|e| format!("{}: {e}", data.display()))?;
    let version = loaded
        .manifest
        .version
        .clone()
        .or(entry.version)
        .or_else(|| sha.map(|sha| sha.chars().take(12).collect()));
    let record = InstalledRecord {
        enabled: true,
        version,
        root,
        entry: (loaded.format == super::manifest::PluginFormat::Folder).then_some(entry.raw),
    };
    paths.update(|file| {
        file.plugins.insert(id.key(), record.clone());
    })?;
    Ok((id, record))
}

/// Uninstall `id`: forget it, and delete its installed copy when this app
/// made one. Its data folder is kept, so a reinstall picks up where it was.
///
/// # Errors
/// It is not installed, or `plugins.json` cannot be written.
pub fn uninstall_plugin(paths: &PluginPaths, id: &PluginId) -> Result<(), String> {
    let file = paths.read()?;
    let record = file
        .plugin(id)
        .ok_or_else(|| format!("{id} is not installed"))?
        .clone();
    paths.update(|file| {
        file.plugins.remove(&id.key());
    })?;
    if record.root.starts_with(paths.cache()) {
        remove_owned(paths, &record.root);
    }
    Ok(())
}

/// Turn `id` on or off.
///
/// # Errors
/// It is not installed, or `plugins.json` cannot be written.
pub fn set_enabled(paths: &PluginPaths, id: &PluginId, enabled: bool) -> Result<(), String> {
    let mut found = false;
    paths.update(|file| found = file.set_enabled(id, enabled))?;
    if found {
        Ok(())
    } else {
        Err(format!("{id} is not installed"))
    }
}

/// What updating a marketplace did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateOutcome {
    /// Whether its catalog moved.
    pub changed: bool,
    /// The installed plugins copied from it again.
    pub reinstalled: Vec<PluginId>,
    /// Those that failed to, with why (each keeps the copy it had).
    pub failed: Vec<(PluginId, String)>,
}

/// Fetch the ref a git marketplace was added at, move its clone there, and
/// reinstall every plugin copied from it — a plugin copied from an old
/// catalog would otherwise never move.
///
/// # Errors
/// It is not an added git marketplace, or git's message.
pub fn update_marketplace(
    paths: &PluginPaths,
    name: &str,
    git: &Git,
) -> Result<UpdateOutcome, String> {
    let file = paths.read()?;
    let record = file
        .marketplaces
        .get(name)
        .ok_or_else(|| format!("no marketplace named `{name}` is added"))?;
    let MarketplaceSource::Git { reference, .. } = &record.source else {
        return Err(format!("{name} is a local folder; it is always current"));
    };
    let root = record.root.clone();
    let dir = Some(root.as_path());
    let before = git.run(&["rev-parse", "HEAD"], dir)?;
    let target = reference.as_deref().unwrap_or("HEAD");
    git.run(&["fetch", "-q", "--depth", "1", "origin", target], dir)?;
    git.run(&["reset", "-q", "--hard", "FETCH_HEAD"], dir)?;
    git.run(&["clean", "-qfdx"], dir)?;
    let after = git.run(&["rev-parse", "HEAD"], dir)?;
    let mut outcome = UpdateOutcome {
        changed: before.trim() != after.trim(),
        ..UpdateOutcome::default()
    };
    let marketplace = MarketplaceRef {
        name: name.to_string(),
        root,
        local: false,
    };
    for id in file.plugins_of(name) {
        let copied = file
            .plugin(&id)
            .is_some_and(|record| record.root.starts_with(paths.cache()));
        if !copied {
            continue;
        }
        let enabled = file.plugin(&id).is_some_and(|r| r.enabled);
        match install_plugin(paths, &marketplace, &id.name, git) {
            Ok(_) => {
                if !enabled {
                    let _ = set_enabled(paths, &id, false);
                }
                outcome.reinstalled.push(id);
            }
            Err(why) => outcome.failed.push((id, why)),
        }
    }
    Ok(outcome)
}

/// Remove marketplace `name`: uninstall every plugin installed from it,
/// delete its clone, forget it. The plugins it uninstalled, in id order.
///
/// # Errors
/// It is not added, or `plugins.json` cannot be written.
pub fn remove_marketplace(paths: &PluginPaths, name: &str) -> Result<Vec<PluginId>, String> {
    let file = paths.read()?;
    let record = file
        .marketplaces
        .get(name)
        .ok_or_else(|| format!("no marketplace named `{name}` is added"))?
        .clone();
    let plugins = file.plugins_of(name);
    for id in &plugins {
        uninstall_plugin(paths, id)?;
    }
    paths.update(|file| {
        file.marketplaces.remove(name);
    })?;
    if record.source.is_git() && record.root.starts_with(paths.marketplaces()) {
        remove_owned(paths, &record.root);
    }
    Ok(plugins)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(path, contents).expect("write");
    }

    /// A local marketplace with one in-tree plugin.
    fn local_market(root: &Path) {
        write(
            root,
            ".claude-plugin/marketplace.json",
            r#"{"name": "local-m", "owner": {"name": "t"}, "plugins": [
                {"name": "lint", "source": "./plugins/lint", "description": "Lints."},
                {"name": "npm-one", "source": {"source": "npm", "package": "x"}}
            ]}"#,
        );
        write(
            root,
            "plugins/lint/.claude-plugin/plugin.json",
            r#"{"name": "lint", "version": "1.0.0"}"#,
        );
        write(
            root,
            "plugins/lint/skills/fix/SKILL.md",
            "---\ndescription: Fix.\n---\nBody",
        );
    }

    fn paths(home: &Path) -> PluginPaths {
        PluginPaths::under(home)
    }

    fn git_ok() -> bool {
        crate::checkpoint::git_available()
    }

    /// A git repository at `dir` holding `files`, one commit.
    fn git_repo(dir: &Path, files: &[(&str, &str)]) {
        for (relative, contents) in files {
            write(dir, relative, contents);
        }
        let git = Git::default();
        git.run(&["init", "-q"], Some(dir)).expect("init");
        git.run(&["add", "-A"], Some(dir)).expect("add");
        git.run(
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "-m",
                "init",
            ],
            Some(dir),
        )
        .expect("commit");
    }

    #[test]
    fn a_local_marketplace_is_added_where_it_is_and_only_once() {
        let home = tempfile::tempdir().expect("home");
        let market = tempfile::tempdir().expect("market");
        local_market(market.path());
        let paths = paths(home.path());
        let source = MarketplaceSource::Directory {
            path: market.path().to_path_buf(),
        };
        assert_eq!(
            add_marketplace(&paths, &source, &Git::default()),
            Ok(AddOutcome::Added("local-m".to_string()))
        );
        assert_eq!(
            add_marketplace(&paths, &source, &Git::default()),
            Ok(AddOutcome::AlreadyAdded("local-m".to_string()))
        );
        let file = paths.read().expect("read");
        assert_eq!(
            file.marketplaces["local-m"].root,
            std::fs::canonicalize(market.path()).expect("canonical")
        );
        assert!(!paths.marketplaces().exists(), "a folder is never cloned");
    }

    #[test]
    fn a_folder_without_a_catalog_is_refused_and_nothing_is_recorded() {
        let home = tempfile::tempdir().expect("home");
        let empty = tempfile::tempdir().expect("empty");
        let paths = paths(home.path());
        let source = MarketplaceSource::Directory {
            path: empty.path().to_path_buf(),
        };
        let err = add_marketplace(&paths, &source, &Git::default()).expect_err("refused");
        assert!(err.contains("no marketplace catalog"), "{err}");
        assert_eq!(paths.read(), Ok(PluginsFile::default()));
    }

    #[test]
    fn a_reserved_name_from_someone_else_is_refused() {
        let home = tempfile::tempdir().expect("home");
        let market = tempfile::tempdir().expect("market");
        write(
            market.path(),
            ".claude-plugin/marketplace.json",
            r#"{"name": "claude-plugins-official", "plugins": []}"#,
        );
        let err = add_marketplace(
            &paths(home.path()),
            &MarketplaceSource::Directory {
                path: market.path().to_path_buf(),
            },
            &Git::default(),
        )
        .expect_err("refused");
        assert!(err.contains("reserved for github.com/anthropics"), "{err}");
    }

    #[test]
    fn a_local_marketplaces_plugin_installs_in_place_and_uninstalls_without_deleting_it() {
        let home = tempfile::tempdir().expect("home");
        let market = tempfile::tempdir().expect("market");
        local_market(market.path());
        let paths = paths(home.path());
        let root = std::fs::canonicalize(market.path()).expect("canonical");
        let mref = MarketplaceRef {
            name: "local-m".to_string(),
            root: root.clone(),
            local: true,
        };
        let (id, record) =
            install_plugin(&paths, &mref, "lint", &Git::default()).expect("installs");
        assert_eq!(id.key(), "lint@local-m");
        assert_eq!(record.root, root.join("plugins/lint"));
        assert_eq!(record.version.as_deref(), Some("1.0.0"));
        assert!(record.enabled);
        assert!(paths.data_dir(&id).is_dir(), "the data folder is made");
        assert_eq!(paths.read().expect("read").plugin(&id), Some(&record));

        set_enabled(&paths, &id, false).expect("off");
        assert!(
            !paths
                .read()
                .expect("read")
                .plugin(&id)
                .expect("installed")
                .enabled
        );

        uninstall_plugin(&paths, &id).expect("uninstalls");
        assert!(paths.read().expect("read").plugin(&id).is_none());
        assert!(
            root.join("plugins/lint/skills/fix/SKILL.md").is_file(),
            "the source is never deleted"
        );
    }

    #[test]
    fn an_unsupported_or_unlisted_plugin_is_refused() {
        let home = tempfile::tempdir().expect("home");
        let market = tempfile::tempdir().expect("market");
        local_market(market.path());
        let mref = MarketplaceRef {
            name: "local-m".to_string(),
            root: market.path().to_path_buf(),
            local: true,
        };
        let paths = paths(home.path());
        let err = install_plugin(&paths, &mref, "npm-one", &Git::default()).expect_err("npm");
        assert!(
            err.contains("npm plugin sources are not supported"),
            "{err}"
        );
        let err = install_plugin(&paths, &mref, "ghost", &Git::default()).expect_err("ghost");
        assert!(err.contains("is not in the local-m marketplace"), "{err}");
    }

    #[test]
    fn a_plugin_that_does_not_load_is_never_installed() {
        let home = tempfile::tempdir().expect("home");
        let market = tempfile::tempdir().expect("market");
        write(
            market.path(),
            ".claude-plugin/marketplace.json",
            r#"{"name": "m", "plugins": [{"name": "empty", "source": "./plugins/empty"}]}"#,
        );
        std::fs::create_dir_all(market.path().join("plugins/empty")).expect("mkdir");
        let paths = paths(home.path());
        let mref = MarketplaceRef {
            name: "m".to_string(),
            root: market.path().to_path_buf(),
            local: true,
        };
        assert!(install_plugin(&paths, &mref, "empty", &Git::default()).is_err());
        assert!(paths.read().expect("read").plugins.is_empty());
    }

    #[test]
    fn a_git_marketplace_is_cloned_its_plugins_copied_and_removal_cleans_up() {
        if !git_ok() {
            return;
        }
        let home = tempfile::tempdir().expect("home");
        let upstream = tempfile::tempdir().expect("upstream");
        git_repo(
            upstream.path(),
            &[
                (
                    ".agents/plugins/marketplace.json",
                    r#"{"name": "remote-m", "plugins": [{"name": "fmt", "source": {"source": "local", "path": "./plugins/fmt"}}]}"#,
                ),
                (
                    "plugins/fmt/.codex-plugin/plugin.json",
                    r#"{"name": "fmt"}"#,
                ),
                (
                    "plugins/fmt/skills/run/SKILL.md",
                    "---\ndescription: Run.\n---\n",
                ),
            ],
        );
        let paths = paths(home.path());
        let url = format!("file://{}", upstream.path().display());
        let source = MarketplaceSource::Git {
            url,
            reference: None,
        };
        assert_eq!(
            add_marketplace(&paths, &source, &Git::default()),
            Ok(AddOutcome::Added("remote-m".to_string()))
        );
        let clone = paths.marketplaces().join("remote-m");
        assert!(clone.join(".agents/plugins/marketplace.json").is_file());
        let staged: Vec<_> = std::fs::read_dir(paths.marketplaces())
            .expect("dir")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
            .collect();
        assert!(staged.is_empty(), "no staging folder is left behind");

        let file = paths.read().expect("read");
        let mref = MarketplaceRef::added(&file, "remote-m").expect("added");
        assert!(!mref.local);
        let (id, record) = install_plugin(&paths, &mref, "fmt", &Git::default()).expect("installs");
        assert_eq!(record.root, paths.install_root(&id));
        assert!(record.root.join("skills/run/SKILL.md").is_file());
        assert!(!record.root.join(".git").exists());

        let outcome = update_marketplace(&paths, "remote-m", &Git::default()).expect("updates");
        assert!(!outcome.changed);
        assert_eq!(outcome.reinstalled, std::slice::from_ref(&id));

        assert_eq!(remove_marketplace(&paths, "remote-m"), Ok(vec![id.clone()]));
        assert!(!clone.exists());
        assert!(!paths.install_root(&id).exists());
        assert_eq!(paths.read(), Ok(PluginsFile::default()));
    }

    #[test]
    fn a_git_subdir_plugin_is_fetched_sparsely_and_versioned_by_commit() {
        if !git_ok() {
            return;
        }
        let home = tempfile::tempdir().expect("home");
        let market = tempfile::tempdir().expect("market");
        let upstream = tempfile::tempdir().expect("upstream");
        git_repo(
            upstream.path(),
            &[
                (
                    "plugins/tool/skills/go/SKILL.md",
                    "---\ndescription: Go.\n---\n",
                ),
                ("unrelated/big.txt", "not wanted"),
            ],
        );
        write(
            market.path(),
            ".claude-plugin/marketplace.json",
            &format!(
                r#"{{"name": "m", "plugins": [{{"name": "tool", "source": {{"source": "git-subdir", "url": "file://{}", "path": "plugins/tool"}}}}]}}"#,
                upstream.path().display()
            ),
        );
        let paths = paths(home.path());
        let mref = MarketplaceRef {
            name: "m".to_string(),
            root: market.path().to_path_buf(),
            local: true,
        };
        let (id, record) =
            install_plugin(&paths, &mref, "tool", &Git::default()).expect("installs");
        assert_eq!(record.root, paths.install_root(&id));
        assert!(record.root.join("skills/go/SKILL.md").is_file());
        assert_eq!(
            record.version.as_ref().map(String::len),
            Some(12),
            "{record:?}"
        );
        let leftovers: Vec<_> = std::fs::read_dir(paths.cache().join("m"))
            .expect("dir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, ["tool"], "the fetch is not left behind");
    }

    #[test]
    fn a_failed_clone_leaves_nothing_behind() {
        if !git_ok() {
            return;
        }
        let home = tempfile::tempdir().expect("home");
        let paths = paths(home.path());
        let missing = home.path().join("no-such-repo");
        let source = MarketplaceSource::Git {
            url: format!("file://{}", missing.display()),
            reference: None,
        };
        assert!(add_marketplace(&paths, &source, &Git::default()).is_err());
        let left: Vec<_> = std::fs::read_dir(paths.marketplaces())
            .map(|d| d.flatten().collect())
            .unwrap_or_default();
        assert!(left.is_empty());
        assert_eq!(paths.read(), Ok(PluginsFile::default()));
    }

    #[test]
    fn a_cancelled_git_command_stops() {
        if !git_ok() {
            return;
        }
        let cancel = CancelToken::new();
        cancel.cancel();
        let git = Git {
            detach_helper: None,
            cancel: Some(&cancel),
        };
        let tmp = tempfile::tempdir().expect("tmp");
        // `git --version` may finish before the first poll; a hung one
        // never does, so the outcome is either success or `cancelled`.
        match git.run(&["--version"], Some(tmp.path())) {
            Ok(out) => assert!(out.contains("git version")),
            Err(err) => assert_eq!(err, "cancelled"),
        }
    }

    #[test]
    fn shell_quoting_survives_quotes() {
        assert_eq!(sh_quote("plain"), "'plain'");
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn a_broken_state_file_is_never_written_over() {
        let home = tempfile::tempdir().expect("home");
        let paths = paths(home.path());
        std::fs::write(&paths.file, "{ broken").expect("write");
        assert!(paths.update(|file| file.plugins.clear()).is_err());
        assert_eq!(
            std::fs::read_to_string(&paths.file).expect("read"),
            "{ broken"
        );
    }

    #[test]
    fn the_paths_own_only_what_is_below_them() {
        let paths = PluginPaths::under(Path::new("/cfg"));
        assert!(paths.owns(Path::new("/cfg/plugins/cache/m/p")));
        assert!(!paths.owns(Path::new("/cfg/plugins")));
        assert!(!paths.owns(Path::new("/home/u/src/plugin")));
        assert_eq!(
            paths.data_dir(&PluginId::new("lint", "m")),
            PathBuf::from("/cfg/plugins/data/lint-m")
        );
    }
}
