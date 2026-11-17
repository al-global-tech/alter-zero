//! The `/plugins` page's state and key map (`docs/plugins.md`).

use super::*;

use crate::plugins::{
    CatalogMarketplace, CatalogPlugin, MarketplaceKind, PluginCatalog, PluginId, PluginState,
    Suggestion,
};

fn plugin(name: &str, marketplace: &str, state: PluginState, summary: &str) -> CatalogPlugin {
    CatalogPlugin {
        name: name.to_string(),
        marketplace: marketplace.to_string(),
        display_name: None,
        summary: Some(summary.to_string()),
        description: None,
        version: None,
        author: None,
        category: None,
        keywords: Vec::new(),
        homepage: None,
        state,
        source: "./plugins/x".to_string(),
        format: None,
        components: None,
    }
}

fn marketplace(name: &str, kind: MarketplaceKind) -> CatalogMarketplace {
    CatalogMarketplace {
        name: name.to_string(),
        label: name.to_string(),
        source: format!("github · acme/{name}"),
        kind,
        error: None,
    }
}

fn catalog() -> PluginCatalog {
    PluginCatalog {
        marketplaces: vec![
            marketplace("acme", MarketplaceKind::Git),
            marketplace("local", MarketplaceKind::Folder),
        ],
        plugins: vec![
            plugin(
                "zed",
                "acme",
                PluginState::Available,
                "Last alphabetically.",
            ),
            plugin("lint", "acme", PluginState::Enabled, "Lints on save."),
            plugin("fmt", "local", PluginState::Disabled, "Formats."),
            plugin(
                "pkg",
                "acme",
                PluginState::Unsupported("npm".to_string()),
                "Npm.",
            ),
        ],
        suggestions: vec![
            Suggestion {
                source: "anthropics/claude-plugins-official".to_string(),
                description: "Claude Code's plugin directory".to_string(),
                added: None,
            },
            Suggestion {
                source: "openai/plugins".to_string(),
                description: "Codex's curated plugins".to_string(),
                added: Some("openai-curated".to_string()),
            },
        ],
    }
}

fn plugins_app() -> App {
    let mut app = App::new();
    app.open_plugins_menu(catalog(), true);
    app
}

fn menu(app: &App) -> &PluginsMenu {
    app.plugins_menu.as_ref().expect("open")
}

fn row_names(app: &App) -> Vec<String> {
    menu(app)
        .plugin_rows()
        .iter()
        .map(|p| p.name.clone())
        .collect()
}

fn ctrl_key(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

#[test]
fn slash_plugins_opens_the_page_through_the_boundary() {
    let mut app = App::new();
    type_chars(&mut app, "/plugins");
    assert_eq!(app.on_key(key(KeyCode::Enter)), Action::OpenPluginsMenu);
}

#[test]
fn the_page_opens_on_all_with_installed_plugins_first() {
    let app = plugins_app();
    assert_eq!(menu(&app).tab, PluginsTab::All);
    assert_eq!(row_names(&app), ["fmt", "lint", "pkg", "zed"]);
    let tabs: Vec<String> = menu(&app)
        .tabs()
        .iter()
        .map(|tab| menu(&app).tab_label(tab))
        .collect();
    assert_eq!(tabs, ["All", "Installed 2", "acme", "local", "+ Add"]);
}

#[test]
fn arrows_and_tab_walk_the_tabs_clearing_the_search() {
    let mut app = plugins_app();
    type_chars(&mut app, "li");
    assert_eq!(row_names(&app), ["lint"]);
    app.on_key(key(KeyCode::Right));
    assert_eq!(menu(&app).tab, PluginsTab::Installed);
    assert_eq!(menu(&app).query, "", "a tab switch clears the search");
    assert_eq!(row_names(&app), ["fmt", "lint"]);
    app.on_key(key(KeyCode::Tab));
    assert_eq!(menu(&app).tab, PluginsTab::Marketplace("acme".to_string()));
    assert_eq!(row_names(&app), ["lint", "pkg", "zed"]);
    app.on_key(key(KeyCode::BackTab));
    assert_eq!(menu(&app).tab, PluginsTab::Installed);
    app.on_key(key(KeyCode::Left));
    app.on_key(key(KeyCode::Left));
    assert_eq!(menu(&app).tab, PluginsTab::Add, "the strip wraps");
}

#[test]
fn the_search_matches_names_descriptions_and_marketplaces() {
    let mut app = plugins_app();
    type_chars(&mut app, "save");
    assert_eq!(row_names(&app), ["lint"]);
    app.on_key(key(KeyCode::Esc));
    assert_eq!(menu(&app).query, "", "Esc clears the search first");
    type_chars(&mut app, "LOCAL");
    assert_eq!(row_names(&app), ["fmt"]);
    app.on_key(key(KeyCode::Backspace));
    assert_eq!(menu(&app).query, "LOCA");
}

#[test]
fn space_switches_an_installed_plugin_and_explains_one_that_is_not() {
    let mut app = plugins_app();
    // fmt (disabled) is the first row.
    assert_eq!(
        app.on_key(key(KeyCode::Char(' '))),
        Action::PluginOp(PluginOp::SetEnabled {
            id: PluginId::new("fmt", "local"),
            enabled: true,
        })
    );
    assert_eq!(menu(&app).busy, None, "a switch is immediate, never busy");
    app.on_key(key(KeyCode::Down));
    assert_eq!(
        app.on_key(key(KeyCode::Char(' '))),
        Action::PluginOp(PluginOp::SetEnabled {
            id: PluginId::new("lint", "acme"),
            enabled: false,
        })
    );
    app.on_key(key(KeyCode::Down));
    let Action::Toast(text) = app.on_key(key(KeyCode::Char(' '))) else {
        panic!("a toast");
    };
    assert!(text.contains("is not installed"), "{text}");
    assert_eq!(menu(&app).query, "", "space never types");
}

#[test]
fn enter_opens_the_detail_page_whose_actions_follow_the_state() {
    let mut app = plugins_app();
    app.on_key(key(KeyCode::Down)); // lint, enabled
    app.on_key(key(KeyCode::Enter));
    assert!(matches!(
        &menu(&app).page,
        PluginsPage::Detail { id, selected: 0 } if *id == PluginId::new("lint", "acme")
    ));
    let lint = menu(&app).detail_plugin().expect("shown").clone();
    let actions: Vec<DetailAction> = detail_actions(&lint).into_iter().map(|(a, _)| a).collect();
    assert_eq!(
        actions,
        [
            DetailAction::Back,
            DetailAction::Disable,
            DetailAction::Uninstall
        ]
    );
    assert_eq!(
        app.on_key(key(KeyCode::Char('3'))),
        Action::PluginOp(PluginOp::Uninstall(PluginId::new("lint", "acme")))
    );
    assert_eq!(menu(&app).busy.as_deref(), Some("Uninstalling lint…"));
}

#[test]
fn install_runs_on_the_worker_and_a_second_operation_waits() {
    let mut app = plugins_app();
    app.on_key(key(KeyCode::End)); // zed, available
    app.on_key(key(KeyCode::Enter));
    app.on_key(key(KeyCode::Down));
    assert_eq!(
        app.on_key(key(KeyCode::Enter)),
        Action::PluginOp(PluginOp::Install {
            marketplace: "acme".to_string(),
            plugin: "zed".to_string(),
        })
    );
    assert_eq!(menu(&app).busy.as_deref(), Some("Installing zed…"));
    let Action::Toast(text) = app.on_key(key(KeyCode::Enter)) else {
        panic!("refused");
    };
    assert!(text.contains("wait for it to finish"), "{text}");
    app.finish_plugin_op(None, None, None);
    assert_eq!(menu(&app).busy, None);
}

#[test]
fn an_unsupported_source_explains_why_it_cannot_install() {
    let mut app = plugins_app();
    type_chars(&mut app, "pkg");
    app.on_key(key(KeyCode::Enter));
    app.on_key(key(KeyCode::Down));
    assert_eq!(
        app.on_key(key(KeyCode::Enter)),
        Action::Toast("npm plugin sources are not supported".to_string())
    );
    assert_eq!(menu(&app).busy, None);
}

#[test]
fn esc_walks_back_from_a_page_then_closes_and_ctrl_c_always_closes() {
    let mut app = plugins_app();
    app.on_key(key(KeyCode::Enter));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(menu(&app).page, PluginsPage::List));
    assert_eq!(app.on_key(key(KeyCode::Esc)), Action::ClosePluginsMenu);
    assert!(app.plugins_menu.is_none());

    let mut app = plugins_app();
    app.on_key(key(KeyCode::Enter));
    assert_eq!(app.on_key(ctrl('c')), Action::ClosePluginsMenu);
    assert!(app.plugins_menu.is_none());
}

#[test]
fn the_add_tab_offers_the_suggestions_until_a_source_is_typed() {
    let mut app = plugins_app();
    app.on_key(key(KeyCode::Left));
    assert_eq!(menu(&app).tab, PluginsTab::Add);
    assert_eq!(menu(&app).add_rows().len(), 2);
    assert_eq!(
        app.on_key(key(KeyCode::Enter)),
        Action::PluginOp(PluginOp::AddMarketplace(
            "anthropics/claude-plugins-official".to_string()
        ))
    );
    app.finish_plugin_op(None, None, None);
    app.on_key(key(KeyCode::Down));
    assert_eq!(
        app.on_key(key(KeyCode::Enter)),
        Action::Toast("Already added as openai-curated".to_string())
    );
    type_chars(&mut app, "acme/tools");
    assert_eq!(
        menu(&app).add_rows(),
        [AddRow::Typed("acme/tools".to_string())]
    );
    assert_eq!(
        app.on_key(key(KeyCode::Enter)),
        Action::PluginOp(PluginOp::AddMarketplace("acme/tools".to_string()))
    );
}

#[test]
fn a_failed_add_keeps_its_text_with_the_reason_under_it() {
    let mut app = plugins_app();
    app.on_key(key(KeyCode::Left));
    type_chars(&mut app, "acme/typo");
    app.on_key(key(KeyCode::Enter));
    app.finish_plugin_op(None, None, Some("repository not found".to_string()));
    assert_eq!(menu(&app).query, "acme/typo", "the text is kept to fix");
    assert_eq!(menu(&app).error.as_deref(), Some("repository not found"));
    assert_eq!(menu(&app).busy, None);
    app.on_key(key(KeyCode::Backspace));
    assert_eq!(menu(&app).error, None, "editing clears the reason");
    app.paste_into_plugins_page("o\nignored");
    assert_eq!(menu(&app).query, "acme/typo");
}

#[test]
fn a_marketplace_just_added_opens_its_own_tab_under_a_notice() {
    let mut app = plugins_app();
    app.on_key(key(KeyCode::Left));
    type_chars(&mut app, "acme/x");
    app.on_key(key(KeyCode::Enter));
    let mut more = catalog();
    more.marketplaces
        .push(marketplace("fresh", MarketplaceKind::Git));
    app.update_plugins_catalog(more);
    app.finish_plugin_op(
        Some("fresh".to_string()),
        Some("fresh added".to_string()),
        None,
    );
    assert_eq!(menu(&app).page, PluginsPage::List);
    assert_eq!(menu(&app).tab, PluginsTab::Marketplace("fresh".to_string()));
    assert_eq!(menu(&app).query, "");
    assert_eq!(menu(&app).notice.as_deref(), Some("fresh added"));
    app.on_key(key(KeyCode::Right));
    assert_eq!(menu(&app).notice, None, "the notice is one-time");
}

#[test]
fn ctrl_u_updates_a_git_marketplace_and_ctrl_r_asks_before_removing() {
    let mut app = plugins_app();
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right)); // acme (git)
    assert_eq!(
        app.on_key(ctrl_key('u')),
        Action::PluginOp(PluginOp::UpdateMarketplace("acme".to_string()))
    );
    app.finish_plugin_op(None, None, None);
    app.on_key(ctrl_key('r'));
    assert!(matches!(
        &menu(&app).page,
        PluginsPage::Remove { marketplace, selected: 0 } if marketplace == "acme"
    ));
    app.on_key(key(KeyCode::Esc));
    assert!(matches!(menu(&app).page, PluginsPage::List), "Esc keeps it");
    app.on_key(ctrl_key('r'));
    assert_eq!(
        app.on_key(key(KeyCode::Enter)),
        Action::PluginOp(PluginOp::RemoveMarketplace("acme".to_string()))
    );
    app.on_key(key(KeyCode::Right)); // local (folder)
    let Action::Toast(text) = app.on_key(ctrl_key('u')) else {
        panic!("explained");
    };
    assert!(text.contains("always current"), "{text}");
}

#[test]
fn a_refreshed_catalog_keeps_the_page_where_it_was() {
    let mut app = plugins_app();
    app.on_key(key(KeyCode::Right));
    app.on_key(key(KeyCode::Right)); // acme
    app.on_key(key(KeyCode::Down));
    let mut fewer = catalog();
    fewer.marketplaces.retain(|m| m.name != "local");
    app.update_plugins_catalog(fewer);
    assert_eq!(menu(&app).tab, PluginsTab::Marketplace("acme".to_string()));
    assert_eq!(menu(&app).selected, 1);
    let mut gone = catalog();
    gone.marketplaces.retain(|m| m.name != "acme");
    gone.plugins.retain(|p| p.marketplace != "acme");
    app.update_plugins_catalog(gone);
    assert_eq!(
        menu(&app).tab,
        PluginsTab::All,
        "a removed marketplace's tab goes"
    );
}

#[test]
fn a_detail_page_whose_actions_change_goes_back_to_back_but_a_switch_stays() {
    let mut app = plugins_app();
    app.on_key(key(KeyCode::End)); // zed, available: Back, Install
    app.on_key(key(KeyCode::Enter));
    app.on_key(key(KeyCode::Char('2')));
    let mut installed = catalog();
    installed.plugins[0].state = PluginState::Enabled;
    app.update_plugins_catalog(installed.clone());
    assert!(
        matches!(menu(&app).page, PluginsPage::Detail { selected: 0, .. }),
        "an install must not leave Enter on the new Disable row: {:?}",
        menu(&app).page
    );

    // Disable → Enable is the same switch in the same place: it stays lit.
    app.on_key(key(KeyCode::Down));
    let mut disabled = installed;
    disabled.plugins[0].state = PluginState::Disabled;
    app.update_plugins_catalog(disabled);
    assert!(
        matches!(menu(&app).page, PluginsPage::Detail { selected: 1, .. }),
        "{:?}",
        menu(&app).page
    );
}

#[test]
fn a_paste_never_reaches_the_composer_underneath() {
    let mut app = plugins_app();
    app.paste_into_plugins_page("lint");
    assert_eq!(menu(&app).query, "lint");
    assert_eq!(app.input.text(), "");
}

#[test]
fn the_page_masks_the_ctrl_b_hint() {
    let mut app = plugins_app();
    app.set_command_elapsed(Some(std::time::Duration::from_secs(9)));
    assert_eq!(app.background_hint_elapsed(), None);
}
