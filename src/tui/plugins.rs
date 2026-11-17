//! Plugins' boundary half (`docs/plugins.md`): loading the enabled plugins
//! at startup and at every turn start, and folding a change — an install, a
//! removal, a switch — into every registry a plugin contributes to.

use std::path::PathBuf;

use alter_zero::app::{PluginOp, ToastKind};
use alter_zero::plugins::{
    AddOutcome, Git, MarketplaceRef, MarketplaceSource, PluginCatalog, PluginId, PluginPaths,
    PluginSet, UpdateOutcome,
};
use alter_zero::stream::CancelToken;

use super::Session;
use super::config;

/// The enabled plugins, loaded from `paths` — empty with the plugin system
/// off (`ALTER_ZERO_PLUGINS`) or nowhere to install to. The second return is
/// a `plugins.json` that will not be read, which turns plugins off for the
/// session loudly rather than guessing at what it said.
pub(crate) fn load_plugin_set(paths: Option<&PluginPaths>) -> (PluginSet, Option<String>) {
    if !config::plugins_on() {
        return (PluginSet::default(), None);
    }
    let Some(paths) = paths else {
        return (PluginSet::default(), None);
    };
    match paths.read() {
        Ok(file) => (PluginSet::load(&file, paths), None),
        Err(error) => (
            PluginSet::default(),
            Some(format!("{error} — plugins are off for this session")),
        ),
    }
}

impl Session<'_> {
    /// Re-read the enabled plugins — at every turn start, before the skills
    /// and agents walks take their share, so a plugin edited on disk (one
    /// being developed in a local marketplace) is picked up the way a
    /// `SKILL.md` is. Its hooks and servers are not rebound here: those
    /// change only through `/plugins`, where the review can ask about them.
    pub(crate) fn rescan_plugins(&mut self) {
        let (plugins, error) = load_plugin_set(self.plugin_paths.as_ref());
        self.plugins = plugins;
        let mut problems: Vec<String> = error.into_iter().collect();
        problems.extend(self.plugins.errors());
        self.report_plugin_errors(problems);
    }

    /// Fold a change to the installed plugins — an install, a removal, a
    /// switch — into every registry a plugin contributes to, at once
    /// (`docs/plugins.md` *When a change takes effect*): the skills and
    /// agents (re-walked, their listing re-rendered), the hooks (rebound to
    /// the trusted share), the MCP servers (a removed plugin's stopped, a new
    /// one's added). Then the review opens over the page for whatever the
    /// change brought that waits for a decision — installing is the moment
    /// the user sees a plugin's hook commands and servers in full.
    pub(crate) fn apply_plugin_change(&mut self) {
        self.rescan_skills();
        self.rescan_agents();
        self.trust
            .set_plugins(super::trust::PluginLayer::of(&self.plugins));
        self.models.set_hooks_file(self.trust.runner_hooks());
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let (entries, held, _) = super::mcp::plugin_servers(&self.trust, home.as_deref());
        self.mcp.replace_plugin_servers(entries, held);
        self.sync_setting_availability();
        let pages = self.review_pages(true, true);
        if !pages.is_empty() {
            self.app.open_requested_review(pages);
        }
        self.frame.schedule_frame();
    }

    /// Toast each plugin problem not already toasted — once, the
    /// `reported_skill_errors` rule: a problem fixed and back reports again.
    pub(crate) fn report_plugin_errors(&mut self, problems: Vec<String>) {
        let fresh: Vec<&String> = problems
            .iter()
            .filter(|problem| !self.reported_plugin_errors.contains(*problem))
            .collect();
        if let Some(first) = fresh.first() {
            let more = fresh.len() - 1;
            let text = if more == 0 {
                format!("Plugin: {first}")
            } else {
                format!("Plugin: {first} (+{more} more)")
            };
            self.toast(text, ToastKind::Error);
        }
        self.reported_plugin_errors = problems.into_iter().collect();
    }
}

/// What one of the page's worker operations came to.
#[derive(Debug)]
pub(crate) enum PluginOpOutcome {
    Added(AddOutcome),
    Updated(String, UpdateOutcome),
    Removed(String, Vec<PluginId>),
    Installed(PluginId),
    Uninstalled(PluginId),
    Switched(PluginId, bool),
}

/// A worker's report: the operation and how it ended.
#[derive(Debug)]
pub(crate) struct PluginOpResult {
    pub(crate) op: PluginOp,
    pub(crate) outcome: Result<PluginOpOutcome, String>,
}

/// Everything a worker needs, owned — it outlives no borrow of the session.
struct OpContext {
    paths: PluginPaths,
    cwd: PathBuf,
    home: Option<PathBuf>,
    project: Option<PathBuf>,
    helper: Option<PathBuf>,
}

/// The marketplace `name` an install reads from: an added one, else the
/// project's own catalog (loaded in place, a local folder).
fn marketplace_ref(context: &OpContext, name: &str) -> Result<MarketplaceRef, String> {
    let file = context.paths.read()?;
    if let Some(added) = MarketplaceRef::added(&file, name) {
        return Ok(added);
    }
    if let Some(project) = &context.project
        && let Ok(catalog) = alter_zero::plugins::read_marketplace(project)
        && catalog.name == name
    {
        return Ok(MarketplaceRef {
            name: name.to_string(),
            root: project.clone(),
            local: true,
        });
    }
    Err(format!("no marketplace named `{name}`"))
}

/// Run `op` — on the worker thread, blocking — and say how it ended.
fn run_op(
    op: &PluginOp,
    context: &OpContext,
    cancel: &CancelToken,
) -> Result<PluginOpOutcome, String> {
    let git = Git {
        detach_helper: context.helper.as_deref(),
        cancel: Some(cancel),
    };
    let paths = &context.paths;
    match op {
        PluginOp::AddMarketplace(input) => {
            let source = MarketplaceSource::parse(input, &context.cwd, context.home.as_deref())?;
            alter_zero::plugins::add_marketplace(paths, &source, &git).map(PluginOpOutcome::Added)
        }
        PluginOp::UpdateMarketplace(name) => {
            alter_zero::plugins::update_marketplace(paths, name, &git)
                .map(|outcome| PluginOpOutcome::Updated(name.clone(), outcome))
        }
        PluginOp::RemoveMarketplace(name) => alter_zero::plugins::remove_marketplace(paths, name)
            .map(|ids| PluginOpOutcome::Removed(name.clone(), ids)),
        PluginOp::Install {
            marketplace,
            plugin,
        } => {
            let market = marketplace_ref(context, marketplace)?;
            alter_zero::plugins::install_plugin(paths, &market, plugin, &git)
                .map(|(id, _)| PluginOpOutcome::Installed(id))
        }
        PluginOp::Uninstall(id) => alter_zero::plugins::uninstall_plugin(paths, id)
            .map(|()| PluginOpOutcome::Uninstalled(id.clone())),
        PluginOp::SetEnabled { id, enabled } => {
            alter_zero::plugins::set_enabled(paths, id, *enabled)
                .map(|()| PluginOpOutcome::Switched(id.clone(), *enabled))
        }
    }
}

impl Session<'_> {
    /// The project root whose own catalog `/plugins` lists — while the
    /// project config layer is on (`ALTER_ZERO_PROJECT_CONFIG`).
    fn plugin_project_root(&self) -> Option<PathBuf> {
        self.trust
            .project
            .as_ref()
            .map(|project| project.root.clone())
    }

    /// The page's snapshot, read now. A `plugins.json` that will not parse
    /// shows an empty page and says why.
    fn plugin_catalog(&mut self) -> PluginCatalog {
        let Some(paths) = self.plugin_paths.clone() else {
            return PluginCatalog::default();
        };
        let file = match paths.read() {
            Ok(file) => file,
            Err(error) => {
                self.toast(error, ToastKind::Error);
                alter_zero::plugins::PluginsFile::default()
            }
        };
        let home = std::env::var_os("HOME").map(PathBuf::from);
        alter_zero::plugins::build_catalog(
            &file,
            &paths,
            &self.plugins,
            self.plugin_project_root().as_deref(),
            home.as_deref(),
        )
    }

    /// `/plugins`: open the page over a fresh snapshot.
    pub(crate) fn open_plugins_menu(&mut self) {
        let catalog = self.plugin_catalog();
        let enabled = config::plugins_on() && self.plugin_paths.is_some();
        self.app.open_plugins_menu(catalog, enabled);
        self.frame.schedule_frame();
    }

    /// Re-read the snapshot into the open page, keeping its place.
    fn refresh_plugins_page(&mut self) {
        if self.app.plugins_menu.is_some() {
            let catalog = self.plugin_catalog();
            self.app.update_plugins_catalog(catalog);
        }
    }

    /// Carry out one of the page's operations: a switch at once, anything
    /// that clones or copies on a worker thread whose report comes back on
    /// the plugins channel (`on_plugin_result`).
    pub(crate) fn apply_plugin_op(&mut self, op: PluginOp) {
        let Some(paths) = self.plugin_paths.clone() else {
            self.app.finish_plugin_op(None, None, None);
            self.toast(
                "Plugins need a config home to install into",
                ToastKind::Error,
            );
            return;
        };
        if let PluginOp::SetEnabled { id, enabled } = &op {
            match alter_zero::plugins::set_enabled(&paths, id, *enabled) {
                Ok(()) => {
                    self.apply_plugin_change();
                    self.refresh_plugins_page();
                    let verb = if *enabled { "Enabled" } else { "Disabled" };
                    self.toast(format!("{verb} {}", id.name), ToastKind::Info);
                }
                Err(error) => self.toast(error, ToastKind::Error),
            }
            return;
        }
        let context = OpContext {
            paths,
            cwd: self.cwd.clone(),
            home: std::env::var_os("HOME").map(PathBuf::from),
            project: self.plugin_project_root(),
            helper: std::env::current_exe().ok(),
        };
        let cancel = CancelToken::new();
        self.plugins_cancel = Some(cancel.clone());
        let tx = self.plugins_tx.clone();
        std::thread::spawn(move || {
            // A panic must still answer, or the page would say it is busy
            // for the rest of the session.
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_op(&op, &context, &cancel)
            }))
            .unwrap_or_else(|_| Err("the operation failed unexpectedly".to_string()));
            if !cancel.is_cancelled() {
                let _ = tx.send(PluginOpResult { op, outcome });
            }
        });
    }

    /// Stop a running operation — at quit.
    pub(crate) fn cancel_plugin_op(&mut self) {
        if let Some(cancel) = self.plugins_cancel.take() {
            cancel.cancel();
        }
    }

    /// A worker's report: the page re-reads its snapshot (keeping its
    /// place), stops saying it is busy, and says what happened — a failed
    /// add under its own line, everything else as a toast — and every
    /// registry a plugin feeds is brought up to date.
    pub(crate) fn on_plugin_result(&mut self, result: PluginOpResult) {
        self.plugins_cancel = None;
        let (focus, notice, field_error, message, changed) = match result.outcome {
            Ok(PluginOpOutcome::Added(AddOutcome::Added(name))) => (
                Some(name.clone()),
                Some(format!(
                    "{name} added — pick a plugin and press Enter to install it"
                )),
                None,
                Ok(format!("Added the {name} marketplace")),
                false,
            ),
            Ok(PluginOpOutcome::Added(AddOutcome::AlreadyAdded(name))) => (
                Some(name.clone()),
                None,
                None,
                Ok(format!("{name} is already added")),
                false,
            ),
            Ok(PluginOpOutcome::Installed(id)) => (
                None,
                None,
                None,
                Ok(format!(
                    "Installed {} — it loads from the next turn",
                    id.name
                )),
                true,
            ),
            Ok(PluginOpOutcome::Uninstalled(id)) => (
                None,
                None,
                None,
                Ok(format!("Uninstalled {}", id.name)),
                true,
            ),
            Ok(PluginOpOutcome::Switched(id, enabled)) => {
                let verb = if enabled { "Enabled" } else { "Disabled" };
                (None, None, None, Ok(format!("{verb} {}", id.name)), true)
            }
            Ok(PluginOpOutcome::Removed(name, ids)) => {
                let text = match ids.len() {
                    0 => format!("Removed the {name} marketplace"),
                    1 => format!("Removed {name} and uninstalled its plugin"),
                    n => format!("Removed {name} and uninstalled its {n} plugins"),
                };
                (None, None, None, Ok(text), true)
            }
            Ok(PluginOpOutcome::Updated(name, outcome)) => {
                let message = match (outcome.failed.first(), outcome.changed) {
                    (Some((id, why)), _) => Err(format!("{name}: {id} did not update: {why}")),
                    (None, true) => Ok(format!(
                        "Updated {name} — {} plugin(s) reinstalled",
                        outcome.reinstalled.len()
                    )),
                    (None, false) => Ok(format!("{name} is up to date")),
                };
                (None, None, None, message, true)
            }
            Err(error) if matches!(result.op, PluginOp::AddMarketplace(_)) => {
                (None, None, Some(error), Err(String::new()), false)
            }
            Err(error) => (None, None, None, Err(error), false),
        };
        if changed {
            self.apply_plugin_change();
        }
        self.refresh_plugins_page();
        let page_open = self.app.plugins_menu.is_some();
        self.app
            .finish_plugin_op(focus, notice, field_error.clone());
        match message {
            Ok(text) => self.toast(text, ToastKind::Info),
            Err(error) if !error.is_empty() => self.toast(error, ToastKind::Error),
            // A failed add shows on its line; with the page gone, say it.
            Err(_) => {
                if !page_open {
                    self.toast(field_error.unwrap_or_default(), ToastKind::Error);
                }
            }
        }
        self.frame.schedule_frame();
    }
}
