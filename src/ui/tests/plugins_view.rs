//! The `/plugins` page's rendering (`docs/plugins.md`).

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::*;
use crate::plugins::{
    CatalogMarketplace, CatalogPlugin, ComponentSummary, MarketplaceKind, PluginCatalog,
    PluginState, Suggestion,
};
use crate::ui::plugins_view::plugins_view_lines;
use crate::ui::theme::{
    PLUGINS_ADD_HINT, PLUGINS_GIT_HINT, PLUGINS_HINT, PLUGINS_NO_MARKETPLACES, PLUGINS_NO_MATCH,
    PLUGINS_OFF, PLUGINS_TITLE, PLUGINS_TRUST_WARNING, model_active_color, plugins_error_color,
    plugins_tab_current_bg,
};
use crate::ui::wrap::cols;

/// A terminal tall enough for any whole page here.
const TALL: u16 = 200;

fn plugin(name: &str, marketplace: &str, state: PluginState) -> CatalogPlugin {
    CatalogPlugin {
        name: name.to_string(),
        marketplace: marketplace.to_string(),
        display_name: None,
        summary: Some(format!("What {name} does.")),
        description: Some(format!("The whole story of {name}, at length.")),
        version: Some("1.2.0".to_string()),
        author: Some("Acme".to_string()),
        category: None,
        keywords: Vec::new(),
        homepage: None,
        state,
        source: format!("./plugins/{name}"),
        format: Some("Claude Code plugin".to_string()),
        components: Some(ComponentSummary {
            skills: vec![format!("{name}:fix")],
            commands: Vec::new(),
            agents: vec![format!("{name}:reviewer")],
            hooks: vec![("Stop".to_string(), 1)],
            servers: vec![format!("plugin:{name}:lsp")],
            problems: Vec::new(),
        }),
    }
}

fn market(name: &str, kind: MarketplaceKind) -> CatalogMarketplace {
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
        marketplaces: vec![market("acme", MarketplaceKind::Git)],
        plugins: vec![
            plugin("lint", "acme", PluginState::Enabled),
            plugin("fmt", "acme", PluginState::Available),
            plugin(
                "broken",
                "acme",
                PluginState::Broken("no manifest".to_string()),
            ),
        ],
        suggestions: vec![Suggestion {
            source: "anthropics/claude-plugins-official".to_string(),
            description: "Claude Code's plugin directory".to_string(),
            added: None,
        }],
    }
}

fn plugins_app() -> App {
    let mut app = App::new();
    app.open_plugins_menu(catalog(), true);
    app
}

fn texts(app: &App, width: u16, height: u16) -> Vec<String> {
    plugins_view_lines(app, width, height)
        .iter()
        .map(|line| plain(line).trim_end().to_string())
        .collect()
}

fn find(texts: &[String], needle: &str) -> usize {
    texts
        .iter()
        .position(|t| t.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} not on the page: {texts:#?}"))
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn the_list_reads_title_summary_tabs_search_and_rows() {
    let app = plugins_app();
    let texts = texts(&app, 90, TALL);
    assert_eq!(texts[1], format!("  {PLUGINS_TITLE}"));
    assert!(
        texts[2].starts_with("  Browse plugins from your marketplaces · 2 installed · 3 listed"),
        "{texts:#?}"
    );
    let tabs = find(&texts, " All ");
    assert!(texts[tabs].contains(" Installed 2 "), "{}", texts[tabs]);
    assert!(texts[tabs].contains(" acme "), "{}", texts[tabs]);
    assert!(texts[tabs].ends_with(" + Add"), "{}", texts[tabs]);
    assert_eq!(texts[tabs + 2], "  ❯");
    // Installed first, then by name; the selection marked.
    let first = find(&texts, "broken");
    assert!(texts[first].starts_with("  → broken"), "{}", texts[first]);
    assert!(texts[first].contains("✗ error"), "{}", texts[first]);
    assert!(texts[first + 1].contains("lint") && texts[first + 1].contains("✔ enabled"));
    assert!(texts[first + 2].contains("fmt") && texts[first + 2].contains("+ available"));
    assert!(
        texts[first + 1].contains("acme · What lint does."),
        "the All tab leads a description with its marketplace: {}",
        texts[first + 1]
    );
    find(&texts, "(1/3)");
    find(&texts, "broken@acme · v1.2.0 · Acme");
    find(&texts, "The whole story of broken");
    assert!(texts[texts.len() - 2].contains(PLUGINS_HINT));
}

#[test]
fn the_current_tab_is_a_chip_on_the_accent() {
    let app = plugins_app();
    let lines = plugins_view_lines(&app, 90, TALL);
    let strip = lines
        .iter()
        .find(|line| plain(line).contains(" Installed 2 "))
        .expect("the strip");
    let chip = strip
        .spans
        .iter()
        .find(|span| span.content == " All ")
        .expect("the All chip");
    assert_eq!(chip.style.bg, Some(plugins_tab_current_bg()));
    let other = strip
        .spans
        .iter()
        .find(|span| span.content == " acme ")
        .expect("acme");
    assert_eq!(other.style.bg, None, "only the current tab is filled");
}

#[test]
fn only_the_check_is_green_and_only_the_cross_red() {
    let app = plugins_app();
    let lines = plugins_view_lines(&app, 90, TALL);
    let color_of = |glyph: &str| {
        lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .find(|span| span.content == glyph)
            .and_then(|span| span.style.fg)
    };
    assert_eq!(color_of("✔"), Some(model_active_color()));
    assert_eq!(color_of("✗"), Some(plugins_error_color()));
}

#[test]
fn a_strip_too_wide_scrolls_around_the_current_tab() {
    let mut app = plugins_app();
    let menu = app.plugins_menu.as_mut().expect("open");
    for i in 0..8 {
        menu.catalog.marketplaces.push(market(
            &format!("marketplace-number-{i}"),
            MarketplaceKind::Folder,
        ));
    }
    for _ in 0..6 {
        press(&mut app, KeyCode::Right);
    }
    let texts = texts(&app, 60, TALL);
    let strip = &texts[find(&texts, "‹")];
    assert!(
        strip.contains(" marketplace-number-3 "),
        "the current tab is in view: {strip}"
    );
    assert!(strip.contains('‹') && strip.contains('›'), "{strip}");
    assert!(cols(strip) <= 60, "{strip}");
}

#[test]
fn a_git_marketplace_tab_leads_its_hint_with_update_and_remove() {
    let mut app = plugins_app();
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Right);
    let texts = texts(&app, 100, TALL);
    find(&texts, "github · acme/acme · 2 of 3 installed");
    let hint = &texts[texts.len() - 2];
    assert!(hint.starts_with(&format!("  {PLUGINS_GIT_HINT}")), "{hint}");
    assert!(
        !texts.iter().any(|t| t.contains("acme · What")),
        "a marketplace's own tab does not repeat its name"
    );
}

#[test]
fn the_add_tab_offers_suggestions_and_shows_a_failure_under_its_line() {
    let mut app = plugins_app();
    press(&mut app, KeyCode::Left);
    let page = texts(&app, 90, TALL);
    find(
        &page,
        "→ anthropics/claude-plugins-official  Claude Code's plugin directory",
    );
    assert!(page[page.len() - 2].contains(PLUGINS_ADD_HINT));
    for c in "acme/nope".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    app.finish_plugin_op(None, None, Some("repository not found".to_string()));
    let page = texts(&app, 90, TALL);
    let search = find(&page, "❯ acme/nope");
    assert_eq!(page[search + 2], "  repository not found");
    find(&page, "→ acme/nope");
}

#[test]
fn the_detail_page_lists_actions_over_facts_and_warns_before_installing() {
    let mut app = plugins_app();
    press(&mut app, KeyCode::End); // fmt, available
    app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let page = texts(&app, 90, TALL);
    find(&page, "fmt · available · acme");
    let back = find(&page, "❯ 1. Back to plugins");
    assert!(page[back + 1].contains("2. Install plugin"));
    let skills = find(&page, "Skills");
    assert!(page[skills].ends_with("fmt:fix"), "{}", page[skills]);
    // Each value starts in the action descriptions' column.
    let col = |text: &str, needle: &str| text.find(needle).map(|at| cols(&text[..at]));
    assert_eq!(col(&page[skills], "fmt:fix"), col(&page[back], "Return to"));
    find(&page, "Hooks");
    find(&page, "plugin:fmt:lsp");
    find(&page, PLUGINS_TRUST_WARNING);
    assert_frame_hugs_content("the detail page", &plugins_view_lines(&app, 90, TALL));
}

#[test]
fn an_installed_plugins_page_offers_its_switch_and_no_warning() {
    let mut app = plugins_app();
    press(&mut app, KeyCode::Down); // lint, enabled
    app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    let page = texts(&app, 90, TALL);
    find(&page, "2. Disable plugin");
    find(&page, "3. Uninstall plugin");
    assert!(!page.iter().any(|t| t.contains(PLUGINS_TRUST_WARNING)));
}

#[test]
fn the_remove_confirmation_names_what_goes_with_the_marketplace() {
    let mut app = plugins_app();
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Right);
    app.on_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    let page = texts(&app, 90, TALL);
    find(&page, "Remove the acme marketplace?");
    find(&page, "This also uninstalls its 2 plugins: lint, broken.");
    find(&page, "❯ 1. Remove marketplace");
    assert_frame_hugs_content("the remove page", &plugins_view_lines(&app, 90, TALL));
}

#[test]
fn empty_lists_say_why() {
    let mut app = App::new();
    app.open_plugins_menu(PluginCatalog::default(), true);
    find(&texts(&app, 90, TALL), PLUGINS_NO_MARKETPLACES);
    let mut app = plugins_app();
    for c in "zzz".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    find(&texts(&app, 90, TALL), PLUGINS_NO_MATCH);
    let mut off = App::new();
    off.open_plugins_menu(catalog(), false);
    find(&texts(&off, 120, TALL), PLUGINS_OFF);
}

#[test]
fn every_list_page_hugs_its_frame_at_every_height() {
    let mut app = plugins_app();
    for tab in 0..4 {
        for height in [TALL, 24, 20, 16, 12, 9, 6, 4] {
            let lines = plugins_view_lines(&app, 80, height);
            assert!(
                lines.len() <= usize::from(height),
                "tab {tab} at {height} rows: {} rows",
                lines.len()
            );
            if plain(&lines[0]).starts_with('─') && plain(&lines[lines.len() - 1]).starts_with('─')
            {
                assert_frame_hugs_content(&format!("tab {tab} at {height} rows"), &lines);
            }
        }
        press(&mut app, KeyCode::Right);
    }
}

#[test]
fn a_short_terminal_keeps_the_tabs_and_the_search_line_longest() {
    let app = plugins_app();
    let page = texts(&app, 80, 8);
    assert!(page.len() <= 8, "{page:#?}");
    let search = find(&page, "❯");
    assert!(
        page[search - 1].contains(" Installed 2 "),
        "the tabs ride over it: {page:#?}"
    );
    find(&page, "→ broken");
    let tiny = texts(&app, 80, 1);
    assert_eq!(tiny.len(), 1);
    assert!(tiny[0].contains('❯'), "{tiny:?}");
}

#[test]
fn no_page_ever_stacks_two_blank_rows() {
    let mut app = plugins_app();
    for tab in 0..4 {
        let texts = texts(&app, 80, TALL);
        for pair in texts.windows(2) {
            assert!(
                !(pair[0].is_empty() && pair[1].is_empty()),
                "tab {tab} stacked two blank rows: {texts:#?}"
            );
        }
        press(&mut app, KeyCode::Right);
    }
}
