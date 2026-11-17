//! The inline `/plugins` page: browse every marketplace's plugins, install,
//! uninstall and switch them, and add, update and remove marketplaces
//! (`docs/plugins.md` *The `/plugins` page*).
//!
//! Codex's `/plugins` popup in this app's picker family: a tab per
//! marketplace between `All`/`Installed` and `+ Add`, the `/skills` page's
//! `❯` search line and status column, and a detail page of numbered actions
//! over the plugin's facts (the `/mcp` detail page's shape). Everything it
//! shows is the boundary's [`PluginCatalog`] snapshot — the page never reads
//! the disk — and everything it does is an [`Action::PluginOp`] the
//! boundary carries out, the slow ones on a worker while the page says so.

use super::views::TOOL_VIEW_PAGE;
use super::*;

use crate::plugins::{CatalogPlugin, MarketplaceKind, PluginCatalog, PluginId, PluginState};

/// How many rows PageUp/PageDown move (the `/settings` menu's page).
const PLUGINS_PAGE: usize = TOOL_VIEW_PAGE;

/// One tab of the page, in the strip's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginsTab {
    /// Every marketplace's plugins.
    All,
    /// The installed ones.
    Installed,
    /// One marketplace's, by name.
    Marketplace(String),
    /// The suggested catalogs and the field to add one.
    Add,
}

/// A row of the `+ Add` tab, whose search line is the source field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddRow {
    /// Add what is typed on the line.
    Typed(String),
    /// A suggested public catalog.
    Suggestion {
        source: String,
        description: String,
        /// Already added, under this name.
        added: Option<String>,
    },
}

/// What a detail page's numbered row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailAction {
    Back,
    Install,
    Enable,
    Disable,
    Uninstall,
}

impl DetailAction {
    /// The row's label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Back => "Back to plugins",
            Self::Install => "Install plugin",
            Self::Enable => "Enable plugin",
            Self::Disable => "Disable plugin",
            Self::Uninstall => "Uninstall plugin",
        }
    }

    /// What the row says it does.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Back => "Return to the plugin list",
            Self::Install => "Install it and turn it on",
            Self::Enable => "Load its skills, agents, hooks and servers",
            Self::Disable => "Keep it installed, stop loading it",
            Self::Uninstall => "Remove it from this machine",
        }
    }
}

/// The detail page's actions for `plugin`, each with why it cannot run when
/// it cannot (an `npm` source's Install).
#[must_use]
pub fn detail_actions(plugin: &CatalogPlugin) -> Vec<(DetailAction, Option<String>)> {
    let mut actions = vec![(DetailAction::Back, None)];
    match &plugin.state {
        PluginState::Available => actions.push((DetailAction::Install, None)),
        PluginState::Unsupported(kind) => actions.push((
            DetailAction::Install,
            Some(format!("{kind} plugin sources are not supported")),
        )),
        PluginState::Enabled => {
            actions.push((DetailAction::Disable, None));
            actions.push((DetailAction::Uninstall, None));
        }
        PluginState::Disabled => {
            actions.push((DetailAction::Enable, None));
            actions.push((DetailAction::Uninstall, None));
        }
        PluginState::Broken(_) => actions.push((DetailAction::Uninstall, None)),
    }
    actions
}

/// The remove confirmation's two rows.
pub const REMOVE_ACTIONS: [(&str, &str); 2] = [
    ("Remove marketplace", "Forget it and uninstall its plugins"),
    ("Back to plugins", "Keep it"),
];

/// Which page of the menu is up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginsPage {
    /// The tabs, the search line and the rows.
    List,
    /// One plugin's facts and actions.
    Detail { id: PluginId, selected: usize },
    /// Confirming a marketplace's removal.
    Remove {
        marketplace: String,
        selected: usize,
    },
}

/// The open `/plugins` page's state (`None` on [`App`] when closed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginsMenu {
    /// What the page browses — replaced whole after every operation.
    pub catalog: PluginCatalog,
    pub tab: PluginsTab,
    /// The highlighted row of the current tab's (filtered) rows.
    pub selected: usize,
    /// The type-to-search query — scoped to the tab, cleared by a switch.
    /// On the `+ Add` tab it is the source being typed.
    pub query: String,
    /// Why the last add failed, as git or the parser said it — shown under
    /// the `+ Add` tab's line, whose text is kept to fix.
    pub error: Option<String>,
    pub page: PluginsPage,
    /// The operation running on the worker, said (`Installing lint…`).
    pub busy: Option<String>,
    /// A one-time line in place of the header's summary — what a finished
    /// operation wants seen (`acme added — …`).
    pub notice: Option<String>,
    /// Whether the plugin system is on (`ALTER_ZERO_PLUGINS`); off, the page
    /// still opens, under a note saying nothing it lists loads.
    pub enabled: bool,
}

impl PluginsMenu {
    /// The tabs, in the strip's order.
    #[must_use]
    pub fn tabs(&self) -> Vec<PluginsTab> {
        let mut tabs = vec![PluginsTab::All, PluginsTab::Installed];
        tabs.extend(
            self.catalog
                .marketplaces
                .iter()
                .map(|m| PluginsTab::Marketplace(m.name.clone())),
        );
        tabs.push(PluginsTab::Add);
        tabs
    }

    /// The strip's label for `tab`.
    #[must_use]
    pub fn tab_label(&self, tab: &PluginsTab) -> String {
        match tab {
            PluginsTab::All => "All".to_string(),
            PluginsTab::Installed => format!("Installed {}", self.catalog.installed_count()),
            PluginsTab::Marketplace(name) => self
                .catalog
                .marketplace(name)
                .map_or_else(|| name.clone(), |m| m.label.clone()),
            PluginsTab::Add => "+ Add".to_string(),
        }
    }

    /// The current tab's position in [`Self::tabs`].
    #[must_use]
    pub fn tab_index(&self) -> usize {
        self.tabs()
            .iter()
            .position(|tab| *tab == self.tab)
            .unwrap_or(0)
    }

    /// The plugin rows of the current tab: every plugin it holds whose name,
    /// title, description, marketplace, category or keywords contain the
    /// query (case-insensitive) — installed first, then by title. Empty on
    /// the `+ Add` tab.
    #[must_use]
    pub fn plugin_rows(&self) -> Vec<&CatalogPlugin> {
        let query = self.query.to_lowercase();
        let mut rows: Vec<&CatalogPlugin> = self
            .catalog
            .plugins
            .iter()
            .filter(|plugin| match &self.tab {
                PluginsTab::All => true,
                PluginsTab::Installed => plugin.state.installed(),
                PluginsTab::Marketplace(name) => &plugin.marketplace == name,
                PluginsTab::Add => false,
            })
            .filter(|plugin| query.is_empty() || matches_query(plugin, &query))
            .collect();
        rows.sort_by_key(|plugin| (!plugin.state.installed(), plugin.title().to_lowercase()));
        rows
    }

    /// The rows of the `+ Add` tab: what is typed, else the suggestions.
    #[must_use]
    pub fn add_rows(&self) -> Vec<AddRow> {
        let typed = self.query.trim();
        if !typed.is_empty() {
            return vec![AddRow::Typed(typed.to_string())];
        }
        self.catalog
            .suggestions
            .iter()
            .map(|suggestion| AddRow::Suggestion {
                source: suggestion.source.clone(),
                description: suggestion.description.clone(),
                added: suggestion.added.clone(),
            })
            .collect()
    }

    /// How many rows the current tab has.
    #[must_use]
    pub fn row_count(&self) -> usize {
        match self.tab {
            PluginsTab::Add => self.add_rows().len(),
            _ => self.plugin_rows().len(),
        }
    }

    /// The highlighted plugin, on a plugin tab.
    #[must_use]
    pub fn highlighted(&self) -> Option<&CatalogPlugin> {
        self.plugin_rows().get(self.selected).copied()
    }

    /// The plugin the detail page shows.
    #[must_use]
    pub fn detail_plugin(&self) -> Option<&CatalogPlugin> {
        match &self.page {
            PluginsPage::Detail { id, .. } => self.catalog.plugin(id),
            _ => None,
        }
    }

    /// The marketplace the current tab is — when it is one this machine
    /// added (and so one Ctrl+R removes); its kind says whether Ctrl+U can
    /// update it.
    #[must_use]
    pub fn removable_marketplace(&self) -> Option<(&str, MarketplaceKind)> {
        let PluginsTab::Marketplace(name) = &self.tab else {
            return None;
        };
        self.catalog
            .marketplace(name)
            .filter(|m| m.kind != MarketplaceKind::Project)
            .map(|m| (m.name.as_str(), m.kind))
    }

    /// Switch to the tab `delta` away, wrapping — the search cleared and the
    /// highlight back on the first row, Codex's rule.
    fn step_tab(&mut self, delta: isize) {
        let tabs = self.tabs();
        let next = wrap_step(self.tab_index(), tabs.len(), delta);
        self.tab = tabs[next].clone();
        self.query.clear();
        self.selected = 0;
        self.notice = None;
        self.error = None;
    }
}

/// Does `plugin` match the (already lowercased) query?
fn matches_query(plugin: &CatalogPlugin, query: &str) -> bool {
    let fields = [
        Some(plugin.name.as_str()),
        Some(plugin.title()),
        plugin.summary.as_deref(),
        Some(plugin.marketplace.as_str()),
        plugin.category.as_deref(),
    ];
    fields
        .into_iter()
        .flatten()
        .chain(plugin.keywords.iter().map(String::as_str))
        .any(|field| field.to_lowercase().contains(query))
}

impl App {
    /// Open the `/plugins` page over the boundary's snapshot, on `All`.
    /// Abandons the composer's bands (they share the composer the page takes
    /// over); the page is inline, never an overlay.
    pub fn open_plugins_menu(&mut self, catalog: PluginCatalog, enabled: bool) {
        self.shortcuts_open = false;
        self.command_menu = None;
        self.file_search = None;
        self.skill_picker = None;
        self.backtrack = Backtrack::default();
        self.plugins_menu = Some(PluginsMenu {
            catalog,
            tab: PluginsTab::All,
            selected: 0,
            query: String::new(),
            error: None,
            page: PluginsPage::List,
            busy: None,
            notice: None,
            enabled,
        });
    }

    /// Dismiss the page; the composer returns.
    pub fn close_plugins_menu(&mut self) {
        self.plugins_menu = None;
    }

    /// Re-inject the catalog after an operation, keeping the page where the
    /// user left it: the same tab (`All` if its marketplace went), search,
    /// highlight (clamped) and page (the list if its plugin went). A detail
    /// page keeps its highlight only on the same action — Enable and Disable
    /// being one switch — and otherwise goes back to `Back`, so an Enter
    /// pressed again after Install never lands on the Disable row that took
    /// its place.
    pub fn update_plugins_catalog(&mut self, catalog: PluginCatalog) {
        let Some(menu) = self.plugins_menu.as_mut() else {
            return;
        };
        let was = menu.detail_plugin().map(|plugin| {
            detail_actions(plugin)
                .into_iter()
                .map(|(action, _)| action)
                .collect::<Vec<_>>()
        });
        menu.catalog = catalog;
        if !menu.tabs().contains(&menu.tab) {
            menu.tab = PluginsTab::All;
            menu.query.clear();
            menu.selected = 0;
        }
        let now = menu.detail_plugin().map(detail_actions);
        if let PluginsPage::Detail { selected, .. } = &mut menu.page {
            match (was, now) {
                (Some(was), Some(now)) => {
                    let same = |a: DetailAction, b: DetailAction| {
                        a == b
                            || matches!(
                                (a, b),
                                (DetailAction::Enable, DetailAction::Disable)
                                    | (DetailAction::Disable, DetailAction::Enable)
                            )
                    };
                    let kept = matches!(
                        (was.get(*selected), now.get(*selected)),
                        (Some(&a), Some(&(b, _))) if same(a, b)
                    );
                    if !kept {
                        *selected = 0;
                    }
                }
                _ => menu.page = PluginsPage::List,
            }
        }
        if let PluginsPage::Remove { marketplace, .. } = &menu.page
            && menu.catalog.marketplace(marketplace).is_none()
        {
            menu.page = PluginsPage::List;
        }
        menu.selected = menu.selected.min(menu.row_count().saturating_sub(1));
    }

    /// The worker finished: the header stops saying it is busy. A failed add
    /// keeps its text on the `+ Add` tab's line with `error` under it; a
    /// marketplace just added gets its own tab, opened, under `notice`.
    pub fn finish_plugin_op(
        &mut self,
        focus: Option<String>,
        notice: Option<String>,
        error: Option<String>,
    ) {
        let Some(menu) = self.plugins_menu.as_mut() else {
            return;
        };
        menu.busy = None;
        if error.is_some() {
            menu.error = error;
            return;
        }
        if let Some(name) = focus {
            let tab = PluginsTab::Marketplace(name);
            if menu.tabs().contains(&tab) {
                menu.tab = tab;
                menu.query.clear();
                menu.selected = 0;
                menu.error = None;
            }
        }
        menu.notice = notice;
    }

    /// Start `op`, saying `label` in the header until it finishes — or, with
    /// one already running, refuse with a toast: one operation at a time.
    fn start_plugin_op(&mut self, op: PluginOp, label: String) -> Action {
        let Some(menu) = self.plugins_menu.as_mut() else {
            return Action::None;
        };
        if let Some(busy) = &menu.busy {
            return Action::Toast(format!("{busy} — wait for it to finish"));
        }
        if !matches!(op, PluginOp::SetEnabled { .. }) {
            menu.busy = Some(label);
        }
        menu.notice = None;
        Action::PluginOp(op)
    }

    /// Space on a plugin row, or Enable/Disable on its page: switch it.
    fn toggle_plugin(&mut self, plugin: &CatalogPlugin) -> Action {
        let enabled = match plugin.state {
            PluginState::Enabled => false,
            PluginState::Disabled => true,
            PluginState::Broken(_) => {
                return Action::Toast(format!(
                    "{} does not load — Enter shows why",
                    plugin.title()
                ));
            }
            PluginState::Available | PluginState::Unsupported(_) => {
                return Action::Toast(format!(
                    "{} is not installed — Enter opens it to install",
                    plugin.title()
                ));
            }
        };
        self.start_plugin_op(
            PluginOp::SetEnabled {
                id: plugin.id(),
                enabled,
            },
            String::new(),
        )
    }

    /// Keys while the `/plugins` page is open — it owns every key (routed at
    /// the top of [`on_key`](App::on_key)); Ctrl+C closes it, never quits.
    pub(super) fn on_key_plugins(&mut self, key: KeyEvent) -> Action {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.close_plugins_menu();
            return Action::ClosePluginsMenu;
        }
        let Some(menu) = self.plugins_menu.as_ref() else {
            return Action::None;
        };
        match menu.page {
            PluginsPage::List => self.on_key_plugins_list(key),
            PluginsPage::Detail { .. } => self.on_key_plugins_detail(key),
            PluginsPage::Remove { .. } => self.on_key_plugins_remove(key),
        }
    }

    /// The list: tabs, search, rows.
    fn on_key_plugins_list(&mut self, key: KeyEvent) -> Action {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let Some(menu) = self.plugins_menu.as_mut() else {
            return Action::None;
        };
        let len = menu.row_count();
        let last = len.saturating_sub(1);
        match key.code {
            KeyCode::Left | KeyCode::BackTab => menu.step_tab(-1),
            KeyCode::Tab if shift => menu.step_tab(-1),
            KeyCode::Right | KeyCode::Tab => menu.step_tab(1),
            KeyCode::Up => menu.selected = wrap_step(menu.selected, len, -1),
            KeyCode::Down => menu.selected = wrap_step(menu.selected, len, 1),
            KeyCode::PageUp => menu.selected = menu.selected.saturating_sub(PLUGINS_PAGE),
            KeyCode::PageDown => menu.selected = (menu.selected + PLUGINS_PAGE).min(last),
            KeyCode::Home => menu.selected = 0,
            KeyCode::End => menu.selected = last,
            KeyCode::Enter => return self.activate_plugins_row(),
            KeyCode::Char(' ') => {
                let Some(plugin) = menu.highlighted().cloned() else {
                    return Action::None;
                };
                return self.toggle_plugin(&plugin);
            }
            KeyCode::Char('u') if ctrl => {
                return match menu.removable_marketplace() {
                    Some((name, MarketplaceKind::Git)) => {
                        let name = name.to_string();
                        let label = format!("Updating {name}…");
                        self.start_plugin_op(PluginOp::UpdateMarketplace(name), label)
                    }
                    Some((name, _)) => {
                        Action::Toast(format!("{name} is a local folder — it is always current"))
                    }
                    None => Action::None,
                };
            }
            KeyCode::Char('r') if ctrl => {
                if let Some((name, _)) = menu.removable_marketplace() {
                    menu.page = PluginsPage::Remove {
                        marketplace: name.to_string(),
                        selected: 0,
                    };
                }
            }
            KeyCode::Esc => {
                if menu.query.is_empty() {
                    self.close_plugins_menu();
                    return Action::ClosePluginsMenu;
                }
                menu.query.clear();
                menu.selected = 0;
                menu.error = None;
            }
            KeyCode::Backspace => {
                menu.query.pop();
                menu.selected = 0;
                menu.error = None;
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                menu.query.push(c);
                menu.selected = 0;
                menu.error = None;
            }
            _ => {}
        }
        Action::None
    }

    /// Enter on the list: a plugin's detail page, or — on the `+ Add` tab —
    /// the typed source or the highlighted suggestion added.
    fn activate_plugins_row(&mut self) -> Action {
        let Some(menu) = self.plugins_menu.as_mut() else {
            return Action::None;
        };
        if menu.tab == PluginsTab::Add {
            let Some(row) = menu.add_rows().get(menu.selected).cloned() else {
                return Action::None;
            };
            return match row {
                AddRow::Suggestion {
                    added: Some(name), ..
                } => Action::Toast(format!("Already added as {name}")),
                AddRow::Typed(source) | AddRow::Suggestion { source, .. } => {
                    menu.error = None;
                    let label = format!("Adding {source}…");
                    self.start_plugin_op(PluginOp::AddMarketplace(source), label)
                }
            };
        }
        if let Some(plugin) = menu.highlighted() {
            menu.page = PluginsPage::Detail {
                id: plugin.id(),
                selected: 0,
            };
        }
        Action::None
    }

    /// The detail page: ↑/↓ over its actions, Enter or a digit runs one, Esc
    /// goes back to the list as it was.
    fn on_key_plugins_detail(&mut self, key: KeyEvent) -> Action {
        let Some(menu) = self.plugins_menu.as_mut() else {
            return Action::None;
        };
        let Some(plugin) = menu.detail_plugin().cloned() else {
            menu.page = PluginsPage::List;
            return Action::None;
        };
        let actions = detail_actions(&plugin);
        let PluginsPage::Detail { selected, .. } = &mut menu.page else {
            return Action::None;
        };
        match key.code {
            KeyCode::Up => *selected = wrap_step(*selected, actions.len(), -1),
            KeyCode::Down => *selected = wrap_step(*selected, actions.len(), 1),
            KeyCode::Esc | KeyCode::Backspace => menu.page = PluginsPage::List,
            KeyCode::Enter => {
                let index = *selected;
                return self.run_detail_action(&plugin, &actions, index);
            }
            KeyCode::Char(c @ '1'..='9') => {
                let index = (c as usize) - ('1' as usize);
                if index < actions.len() {
                    *selected = index;
                    return self.run_detail_action(&plugin, &actions, index);
                }
            }
            _ => {}
        }
        Action::None
    }

    /// Run the detail page's action `index`.
    fn run_detail_action(
        &mut self,
        plugin: &CatalogPlugin,
        actions: &[(DetailAction, Option<String>)],
        index: usize,
    ) -> Action {
        let Some((action, unavailable)) = actions.get(index) else {
            return Action::None;
        };
        if let Some(why) = unavailable {
            return Action::Toast(why.clone());
        }
        match action {
            DetailAction::Back => {
                if let Some(menu) = self.plugins_menu.as_mut() {
                    menu.page = PluginsPage::List;
                }
                Action::None
            }
            DetailAction::Install => self.start_plugin_op(
                PluginOp::Install {
                    marketplace: plugin.marketplace.clone(),
                    plugin: plugin.name.clone(),
                },
                format!("Installing {}…", plugin.title()),
            ),
            DetailAction::Enable | DetailAction::Disable => self.toggle_plugin(plugin),
            DetailAction::Uninstall => self.start_plugin_op(
                PluginOp::Uninstall(plugin.id()),
                format!("Uninstalling {}…", plugin.title()),
            ),
        }
    }

    /// The remove confirmation.
    fn on_key_plugins_remove(&mut self, key: KeyEvent) -> Action {
        let Some(menu) = self.plugins_menu.as_mut() else {
            return Action::None;
        };
        let PluginsPage::Remove {
            marketplace,
            selected,
        } = &mut menu.page
        else {
            return Action::None;
        };
        let choice = match key.code {
            KeyCode::Up => {
                *selected = wrap_step(*selected, REMOVE_ACTIONS.len(), -1);
                None
            }
            KeyCode::Down => {
                *selected = wrap_step(*selected, REMOVE_ACTIONS.len(), 1);
                None
            }
            KeyCode::Enter => Some(*selected),
            KeyCode::Char('1') => Some(0),
            KeyCode::Char('2') => Some(1),
            KeyCode::Esc | KeyCode::Backspace => Some(1),
            _ => None,
        };
        match choice {
            Some(0) => {
                let name = marketplace.clone();
                menu.page = PluginsPage::List;
                let label = format!("Removing {name}…");
                self.start_plugin_op(PluginOp::RemoveMarketplace(name), label)
            }
            Some(_) => {
                menu.page = PluginsPage::List;
                Action::None
            }
            None => Action::None,
        }
    }

    /// A bracketed paste while the page is open: onto the search line (the
    /// `+ Add` tab's source) — its first line, since a newline would end it —
    /// never the composer underneath.
    pub fn paste_into_plugins_page(&mut self, pasted: &str) {
        let Some(menu) = self.plugins_menu.as_mut() else {
            return;
        };
        if menu.page != PluginsPage::List {
            return;
        }
        menu.query
            .push_str(pasted.lines().next().unwrap_or_default().trim());
        menu.selected = 0;
        menu.error = None;
    }
}
