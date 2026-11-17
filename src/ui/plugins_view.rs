//! The `/plugins` page. See `docs/plugins.md` *The `/plugins` page*.
//!
//! Codex's tabbed popup drawn in this app's picker family. The list page is
//! the `/skills` page's frame — the title in the pages' title dress over a
//! dim line, the `❯` search line, rows with a status column, the `(n/total)`
//! counter and the highlighted row's description — with a **tab strip**
//! between the header and the search line: a chip per tab, the current one
//! on the accent (the ask modal's chip), scrolling behind dim `‹`/`›` when
//! the marketplaces outrun the width. The detail page is the `/mcp` detail
//! page's shape: numbered actions over aligned facts.
//!
//! A terminal too short for the list page gets the family's ladder
//! (`docs/view-flow.md` *A page that sheds rows before it flows*): the
//! description cut to a row, then the description, counter and meta row
//! gone, then the header — the **tab strip staying with the search line**,
//! Codex's tabs-stay-longest order — then `compact_page`'s rungs.

use super::model_view::{
    Description, compact_page, compact_page_with_header, first_page_that_fits, list_counter_line,
    list_window, marked_row_head, model_description_rows, model_placeholder_row, model_rule,
    model_wrapped_rows, picker_page, placeholder_window, row_head_cols, search_line,
};
use super::theme::*;
use super::wrap::{cols, ellipsize, wrap_text};
use super::*;

use crate::app::{AddRow, PluginsMenu, PluginsPage, PluginsTab, REMOVE_ACTIONS, detail_actions};
use crate::plugins::{CatalogPlugin, MarketplaceKind, PluginState};

/// How many rows the whole page's list shows (Codex's popup reserves eight).
const PLUGINS_LIST_ROWS: usize = 8;

/// The status words' column: wide enough for the longest.
fn state_word_cols() -> usize {
    [
        PLUGINS_ENABLED,
        PLUGINS_DISABLED,
        PLUGINS_AVAILABLE,
        PLUGINS_UNSUPPORTED,
        PLUGINS_BROKEN,
    ]
    .iter()
    .map(|word| cols(word))
    .max()
    .unwrap_or(0)
}

/// A state's mark and word, each in its colour: only the `✔` is green and
/// only the `✗` red — the rest of the column is the dim the eye skims.
fn state_parts(state: &PluginState) -> (&'static str, Color, &'static str, Color) {
    match state {
        PluginState::Enabled => (
            PLUGINS_ENABLED_MARK,
            model_active_color(),
            PLUGINS_ENABLED,
            settings_value_color(),
        ),
        PluginState::Disabled => (
            PLUGINS_DISABLED_MARK,
            model_meta_color(),
            PLUGINS_DISABLED,
            settings_value_off_color(),
        ),
        PluginState::Available => (
            PLUGINS_AVAILABLE_MARK,
            model_meta_color(),
            PLUGINS_AVAILABLE,
            settings_value_off_color(),
        ),
        PluginState::Unsupported(_) => (
            PLUGINS_UNSUPPORTED_MARK,
            model_meta_color(),
            PLUGINS_UNSUPPORTED,
            settings_value_off_color(),
        ),
        PluginState::Broken(_) => (
            PLUGINS_BROKEN_MARK,
            plugins_error_color(),
            PLUGINS_BROKEN,
            plugins_error_color(),
        ),
    }
}

/// The tab strip: a ` label ` chip per tab, one space apart, the current
/// one on the accent. A strip wider than the terminal shows a window around
/// the current tab, a dim `‹`/`›` saying more lies that way. Never wraps —
/// one row at every width, so the page's height holds.
fn tab_strip(menu: &PluginsMenu, width: u16) -> Line<'static> {
    let tabs = menu.tabs();
    let current = menu.tab_index();
    let chips: Vec<String> = tabs
        .iter()
        .map(|tab| format!(" {} ", menu.tab_label(tab)))
        .collect();
    let room = (width as usize).saturating_sub(cols(MODEL_INDENT));
    let span_of = |range: &std::ops::Range<usize>| -> usize {
        chips[range.clone()].iter().map(|c| cols(c)).sum::<usize>() + range.len().saturating_sub(1)
    };
    let more = cols(PLUGINS_TAB_MORE_LEFT);
    let mut range = current..current + 1;
    let fits = |range: &std::ops::Range<usize>| {
        let marks =
            if range.start > 0 { more } else { 0 } + if range.end < chips.len() { more } else { 0 };
        span_of(range) + marks <= room
    };
    // Grow around the current tab, rightward first, while the window fits.
    loop {
        let mut grew = false;
        if range.end < chips.len() {
            let wider = range.start..range.end + 1;
            if fits(&wider) {
                range = wider;
                grew = true;
            }
        }
        if range.start > 0 {
            let wider = range.start - 1..range.end;
            if fits(&wider) {
                range = wider;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    let dim = Style::new().fg(model_meta_color());
    let chip = Style::new()
        .fg(plugins_tab_current_fg())
        .bg(plugins_tab_current_bg())
        .add_modifier(Modifier::BOLD);
    let mut spans = vec![Span::raw(MODEL_INDENT)];
    if range.start > 0 {
        spans.push(Span::styled(PLUGINS_TAB_MORE_LEFT, dim));
    }
    for (i, label) in chips.iter().enumerate().take(range.end).skip(range.start) {
        if i > range.start {
            spans.push(Span::raw(" "));
        }
        let text = ellipsize(label, room.max(1));
        spans.push(Span::styled(text, if i == current { chip } else { dim }));
    }
    if range.end < chips.len() {
        spans.push(Span::styled(PLUGINS_TAB_MORE_RIGHT, dim));
    }
    Line::from(spans)
}

/// The dim line under the title: what the tab holds and its counts — or,
/// while an operation runs, what it is doing (accent), or what one just
/// did (green).
fn subtitle(menu: &PluginsMenu) -> (String, Color) {
    if let Some(busy) = &menu.busy {
        return (busy.clone(), plugins_busy_color());
    }
    if let Some(notice) = &menu.notice {
        return (notice.clone(), plugins_notice_color());
    }
    let catalog = &menu.catalog;
    let text = match &menu.tab {
        PluginsTab::All if catalog.marketplaces.is_empty() => {
            "Add a marketplace to browse its plugins".to_string()
        }
        PluginsTab::All => format!(
            "Browse plugins from your marketplaces · {} installed · {} listed",
            catalog.installed_count(),
            catalog.plugins.len()
        ),
        PluginsTab::Installed => {
            let enabled = catalog
                .plugins
                .iter()
                .filter(|p| p.state == PluginState::Enabled)
                .count();
            format!(
                "Installed on this machine · {} installed · {enabled} enabled",
                catalog.installed_count()
            )
        }
        PluginsTab::Marketplace(name) => {
            let listed: Vec<&CatalogPlugin> = catalog
                .plugins
                .iter()
                .filter(|p| &p.marketplace == name)
                .collect();
            let installed = listed.iter().filter(|p| p.state.installed()).count();
            let source = catalog
                .marketplace(name)
                .map(|m| m.source.clone())
                .unwrap_or_default();
            format!("{source} · {installed} of {} installed", listed.len())
        }
        PluginsTab::Add => PLUGINS_ADD_SUBTITLE.to_string(),
    };
    (text, model_meta_color())
}

/// The header: the title, the subtitle (wrapped), the off note when the
/// plugin system is off, a gap, the tab strip. [`picker_page`] puts the gap
/// under it and then the search line.
fn header_lines(menu: &PluginsMenu, width: u16) -> Vec<Line<'static>> {
    let (text, color) = subtitle(menu);
    let mut lines = vec![super::header::page_title_line(PLUGINS_TITLE, width)];
    lines.extend(model_wrapped_rows(&text, color, width));
    if !menu.enabled {
        lines.extend(model_wrapped_rows(
            PLUGINS_OFF,
            plugins_error_color(),
            width,
        ));
    }
    lines.push(Line::default());
    lines.push(tab_strip(menu, width));
    lines
}

/// The key hint: the list's, led by Ctrl+U/Ctrl+R on a marketplace this
/// machine added; the `+ Add` tab's own.
fn hint_line(menu: &PluginsMenu, width: u16) -> Line<'static> {
    let text = match (&menu.tab, menu.removable_marketplace()) {
        (PluginsTab::Add, _) => PLUGINS_ADD_HINT.to_string(),
        (_, Some((_, MarketplaceKind::Git))) => format!("{PLUGINS_GIT_HINT}{PLUGINS_HINT}"),
        (_, Some(_)) => format!("{PLUGINS_FOLDER_HINT}{PLUGINS_HINT}"),
        _ => PLUGINS_HINT.to_string(),
    };
    model_placeholder_row(&text, model_meta_color(), width)
}

/// The name column for `rows`: the widest title, capped so the status and
/// some of the description keep their seats.
fn name_column(rows: &[&CatalogPlugin], width: u16) -> usize {
    let fixed = row_head_cols() + PLUGINS_COLUMN_GAP + 2 + state_word_cols();
    let cap = ((width as usize).saturating_sub(fixed) * 2 / 5).max(8);
    rows.iter()
        .map(|p| cols(p.title()))
        .max()
        .unwrap_or(0)
        .min(cap)
}

/// One plugin row: `→ {title}  {mark} {state}  {description}` — on the
/// `All` and `Installed` tabs the description led by its marketplace.
fn plugin_row(
    plugin: &CatalogPlugin,
    selected: bool,
    name_width: usize,
    with_marketplace: bool,
    width: u16,
) -> Line<'static> {
    let name = ellipsize(plugin.title(), name_width.max(1));
    let mut spans = marked_row_head(&name, selected);
    spans.push(Span::raw(" ".repeat(
        name_width.saturating_sub(cols(&name)) + PLUGINS_COLUMN_GAP,
    )));
    let (mark, mark_color, word, word_color) = state_parts(&plugin.state);
    spans.push(Span::styled(mark, Style::new().fg(mark_color)));
    spans.push(Span::raw(" "));
    let state_cols = state_word_cols();
    spans.push(Span::styled(
        format!("{word:<state_cols$}"),
        Style::new().fg(word_color),
    ));
    let used = row_head_cols() + name_width + PLUGINS_COLUMN_GAP + 2 + state_cols;
    let room = (width as usize).saturating_sub(used + PLUGINS_COLUMN_GAP);
    let summary = plugin.summary.as_deref().unwrap_or_default();
    let text = match (with_marketplace, summary.is_empty()) {
        (true, true) => plugin.marketplace.clone(),
        (true, false) => format!("{}{FOOTER_SEPARATOR}{summary}", plugin.marketplace),
        (false, _) => summary.to_string(),
    };
    if room >= 6 && !text.is_empty() {
        spans.push(Span::raw(" ".repeat(PLUGINS_COLUMN_GAP)));
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        spans.push(Span::styled(
            ellipsize(&flat, room),
            Style::new().fg(model_meta_color()),
        ));
    }
    Line::from(spans)
}

/// The window of plugin rows riding the selection.
fn plugin_window(
    menu: &PluginsMenu,
    rows: &[&CatalogPlugin],
    selected: usize,
    max: usize,
    width: u16,
) -> (usize, Vec<Line<'static>>, usize) {
    let (above, range, below) = list_window(rows.len(), selected, max);
    let name_width = name_column(rows, width);
    let with_marketplace = matches!(menu.tab, PluginsTab::All | PluginsTab::Installed);
    let lines = rows[range.clone()]
        .iter()
        .zip(range)
        .map(|(plugin, i)| plugin_row(plugin, i == selected, name_width, with_marketplace, width))
        .collect();
    (above, lines, below)
}

/// One row of the `+ Add` tab: `→ {source}  {description}`, an added
/// suggestion's description its `✔ added as …`.
fn add_row(row: &AddRow, selected: bool, name_width: usize, width: u16) -> Line<'static> {
    let (name, description, added) = match row {
        AddRow::Typed(source) => (source.as_str(), PLUGINS_ADD_TYPED.to_string(), false),
        AddRow::Suggestion {
            source,
            description,
            added,
        } => match added {
            Some(name) => (source.as_str(), format!("added as {name}"), true),
            None => (source.as_str(), description.clone(), false),
        },
    };
    let shown = ellipsize(name, name_width.max(1));
    let mut spans = marked_row_head(&shown, selected);
    spans.push(Span::raw(" ".repeat(
        name_width.saturating_sub(cols(&shown)) + PLUGINS_COLUMN_GAP,
    )));
    let room = (width as usize).saturating_sub(row_head_cols() + name_width + PLUGINS_COLUMN_GAP);
    if added {
        spans.push(Span::styled(
            PLUGINS_ENABLED_MARK,
            Style::new().fg(model_active_color()),
        ));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::styled(
        ellipsize(
            &description,
            room.saturating_sub(if added { 2 } else { 0 }).max(1),
        ),
        Style::new().fg(model_meta_color()),
    ));
    Line::from(spans)
}

/// The window of the `+ Add` tab's rows.
fn add_window(
    rows: &[AddRow],
    selected: usize,
    max: usize,
    width: u16,
) -> (usize, Vec<Line<'static>>, usize) {
    let (above, range, below) = list_window(rows.len(), selected, max);
    let widest = rows
        .iter()
        .map(|row| match row {
            AddRow::Typed(source) | AddRow::Suggestion { source, .. } => cols(source),
        })
        .max()
        .unwrap_or(0);
    let name_width = widest.min(((width as usize).saturating_sub(row_head_cols()) * 3 / 5).max(8));
    let lines = rows[range.clone()]
        .iter()
        .zip(range)
        .map(|(row, i)| add_row(row, i == selected, name_width, width))
        .collect();
    (above, lines, below)
}

/// The highlighted plugin's meta row: `name@marketplace · v1.2.0 · Acme`.
fn meta_text(plugin: &CatalogPlugin) -> String {
    let mut parts = vec![plugin.id().to_string()];
    if let Some(version) = &plugin.version {
        parts.push(format!("v{}", version.trim_start_matches('v')));
    }
    if let Some(author) = &plugin.author {
        parts.push(author.clone());
    }
    parts.join(FOOTER_SEPARATOR)
}

/// What an empty list shows: why it is empty, and what to do.
fn placeholder_lines(menu: &PluginsMenu, width: u16) -> Vec<Line<'static>> {
    if let PluginsTab::Marketplace(name) = &menu.tab
        && let Some(error) = menu.catalog.marketplace(name).and_then(|m| m.error.clone())
    {
        return model_wrapped_rows(&error, plugins_error_color(), width);
    }
    let text = if !menu.query.is_empty() {
        PLUGINS_NO_MATCH
    } else {
        match &menu.tab {
            PluginsTab::All if menu.catalog.marketplaces.is_empty() => PLUGINS_NO_MARKETPLACES,
            PluginsTab::Installed => PLUGINS_NONE_INSTALLED,
            PluginsTab::Marketplace(_) => PLUGINS_EMPTY_MARKETPLACE,
            _ => PLUGINS_NO_MATCH,
        }
    };
    model_wrapped_rows(text, model_meta_color(), width)
}

/// The `+ Add` tab's failure, wrapped under its line.
fn error_lines(menu: &PluginsMenu, width: u16) -> Vec<Line<'static>> {
    match (&menu.tab, &menu.error) {
        (PluginsTab::Add, Some(error)) => model_wrapped_rows(error, plugins_error_color(), width),
        _ => Vec::new(),
    }
}

/// The list page: the first of the ladder's pages that fits `height`.
fn list_lines(menu: &PluginsMenu, width: u16, height: u16) -> Vec<Line<'static>> {
    let header = header_lines(menu, width);
    let search = search_line(&menu.query);
    let tabs = tab_strip(menu, width);
    let errors = error_lines(menu, width);
    let hint = hint_line(menu, width);
    let page = |mut body: Vec<Line<'static>>| {
        body.push(hint.clone());
        picker_page(&header, &search, body, width)
    };
    // The tail a compact page keeps: a failed add's first line, then the hint.
    let mut tail: Vec<Line<'static>> = errors.iter().take(1).cloned().collect();
    tail.push(hint.clone());
    let with_errors = |mut body: Vec<Line<'static>>| {
        let mut lines = vec![Line::default()];
        if !errors.is_empty() {
            lines.extend(errors.iter().cloned());
            lines.push(Line::default());
        }
        lines.append(&mut body);
        lines
    };
    let selected = menu.selected.min(menu.row_count().saturating_sub(1));
    if menu.tab == PluginsTab::Add {
        let rows = menu.add_rows();
        let window = |max| add_window(&rows, selected, max, width);
        let whole = || {
            let (_, lines, _) = window(PLUGINS_LIST_ROWS);
            let mut body = lines;
            body.push(Line::default());
            with_errors(body)
        };
        return first_page_that_fits(
            height,
            &[
                &|| page(whole()),
                &|| compact_page_with_header(&header, &search, &window, &tail, width),
                &|| compact_with_tabs(height, &tabs, &search, &window, &tail, width),
            ],
        );
    }
    let rows = menu.plugin_rows();
    if rows.is_empty() {
        let block = placeholder_lines(menu, width);
        let whole = || {
            let mut body = block.clone();
            body.push(Line::default());
            with_errors(body)
        };
        return first_page_that_fits(
            height,
            &[&|| page(whole()), &|| {
                compact_with_tabs(
                    height,
                    &tabs,
                    &search,
                    &|max| placeholder_window(&block, max),
                    std::slice::from_ref(&hint),
                    width,
                )
            }],
        );
    }
    let window = |max| plugin_window(menu, &rows, selected, max, width);
    let whole = |description: Description| {
        let (_, lines, _) = window(PLUGINS_LIST_ROWS);
        let mut body = lines;
        body.push(list_counter_line(selected, rows.len()));
        body.push(Line::default());
        let plugin = rows[selected];
        body.extend(model_description_rows(
            &meta_text(plugin),
            Description::OneRow,
            width,
        ));
        if let Some(text) = plugin.description.as_deref().or(plugin.summary.as_deref()) {
            body.extend(model_description_rows(text, description, width));
        }
        body.push(Line::default());
        with_errors(body)
    };
    first_page_that_fits(
        height,
        &[
            &|| page(whole(Description::Wrapped)),
            &|| page(whole(Description::OneRow)),
            &|| compact_page_with_header(&header, &search, &window, &tail, width),
            &|| compact_with_tabs(height, &tabs, &search, &window, &tail, width),
        ],
    )
}

/// A header-less compact page that keeps the tab strip above its search
/// line: [`compact_page`]'s rungs one row shorter, the strip set in over
/// the search line — the last thing but that line a short terminal sheds.
fn compact_with_tabs(
    height: u16,
    tabs: &Line<'static>,
    search: &Line<'static>,
    window: &dyn Fn(usize) -> (usize, Vec<Line<'static>>, usize),
    tail: &[Line<'static>],
    width: u16,
) -> Vec<Line<'static>> {
    if height < 2 {
        return compact_page(height, search, window, tail, width);
    }
    let mut page = compact_page(height - 1, search, window, tail, width);
    if let Some(at) = page.iter().position(|line| line == search) {
        page.insert(at, tabs.clone());
    }
    page
}

/// A numbered action row, the `/mcp` detail page's: `❯ 1. {label}` then its
/// description in the fact column — dim, with the reason, when it cannot
/// run.
fn action_row(
    index: usize,
    label: &str,
    description: &str,
    available: bool,
    selected: bool,
    width: u16,
) -> Line<'static> {
    let marker = if selected {
        Span::styled(HOOKS_MARKER, Style::new().fg(model_selected_color()))
    } else {
        Span::raw(" ".repeat(cols(HOOKS_MARKER)))
    };
    let style = match (selected, available) {
        (_, false) => Style::new().fg(model_meta_color()),
        (true, true) => Style::new()
            .fg(model_selected_color())
            .add_modifier(Modifier::BOLD),
        (false, true) => Style::new().fg(model_id_color()),
    };
    let number = format!("{}. ", index + 1);
    let label = format!("{label:<PLUGINS_FACT_COL$}");
    let used = cols(MODEL_INDENT) + cols(HOOKS_MARKER) + cols(&number) + cols(&label);
    let room = (width as usize).saturating_sub(used + 1).max(1);
    Line::from(vec![
        Span::raw(MODEL_INDENT),
        marker,
        Span::styled(number, style),
        Span::styled(label, style),
        Span::raw(" "),
        Span::styled(
            ellipsize(description, room),
            Style::new().fg(model_meta_color()),
        ),
    ])
}

/// The indent fact rows sit at: under an action's label, past `❯ 1. `.
fn fact_indent() -> String {
    format!("{MODEL_INDENT}{}", " ".repeat(cols(HOOKS_MARKER) + 3))
}

/// One fact row — `{label:<14} {value}` — the value wrapped under itself.
fn fact_rows(label: &str, value: &str, color: Color, width: u16) -> Vec<Line<'static>> {
    let indent = fact_indent();
    let head = format!("{label:<PLUGINS_FACT_COL$} ");
    let room = (width as usize)
        .saturating_sub(cols(&indent) + cols(&head))
        .max(8);
    wrap_text(value, u16::try_from(room).unwrap_or(u16::MAX))
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let lead = if i == 0 {
                Span::styled(head.clone(), Style::new().fg(mcp_detail_label_color()))
            } else {
                Span::raw(" ".repeat(cols(&head)))
            };
            Line::from(vec![
                Span::raw(indent.clone()),
                lead,
                Span::styled(row, Style::new().fg(color)),
            ])
        })
        .collect()
}

/// The detail page of `plugin`.
fn detail_lines(
    menu: &PluginsMenu,
    plugin: &CatalogPlugin,
    selected: usize,
    width: u16,
) -> Vec<Line<'static>> {
    let mut lines = vec![
        model_rule(width),
        super::header::page_title_line(PLUGINS_TITLE, width),
    ];
    let (_, _, word, word_color) = state_parts(&plugin.state);
    let title = ellipsize(
        plugin.title(),
        (width as usize).saturating_sub(cols(MODEL_INDENT)),
    );
    lines.push(Line::from(vec![
        Span::raw(MODEL_INDENT),
        Span::styled(
            title,
            Style::new()
                .fg(model_selected_color())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(FOOTER_SEPARATOR, Style::new().fg(model_meta_color())),
        Span::styled(word, Style::new().fg(word_color)),
        Span::styled(
            format!("{FOOTER_SEPARATOR}{}", plugin.marketplace),
            Style::new().fg(model_meta_color()),
        ),
    ]));
    if let Some(text) = plugin.description.as_deref().or(plugin.summary.as_deref()) {
        lines.extend(model_wrapped_rows(text, model_meta_color(), width));
    }
    if let Some(busy) = &menu.busy {
        lines.extend(model_wrapped_rows(busy, plugins_busy_color(), width));
    }
    lines.push(Line::default());
    for (i, (action, unavailable)) in detail_actions(plugin).iter().enumerate() {
        let description = unavailable.as_deref().unwrap_or(action.description());
        lines.push(action_row(
            i,
            action.label(),
            description,
            unavailable.is_none(),
            i == selected,
            width,
        ));
    }
    let value = mcp_detail_value_color();
    let mut fact = |label: &str, text: Option<String>, color: Color| {
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            lines.extend(fact_rows(label, &text, color, width));
        }
    };
    fact("Version", plugin.version.clone(), value);
    fact("Author", plugin.author.clone(), value);
    fact("Category", plugin.category.clone(), value);
    fact("Format", plugin.format.clone(), value);
    fact("Source", Some(plugin.source.clone()), value);
    fact("Homepage", plugin.homepage.clone(), value);
    if let PluginState::Broken(why) = &plugin.state {
        fact("Problem", Some(why.clone()), plugins_error_color());
    }
    match &plugin.components {
        Some(parts) => {
            let list = |names: &[String]| (!names.is_empty()).then(|| names.join(", "));
            fact("Skills", list(&parts.skills), value);
            fact("Commands", list(&parts.commands), value);
            fact("Agents", list(&parts.agents), value);
            fact(
                "Hooks",
                (!parts.hooks.is_empty()).then(|| {
                    parts
                        .hooks
                        .iter()
                        .map(|(event, n)| format!("{event} ({n})"))
                        .collect::<Vec<_>>()
                        .join(", ")
                }),
                value,
            );
            fact("MCP servers", list(&parts.servers), value);
            if !parts.problems.is_empty() {
                fact(
                    "Problems",
                    Some(parts.problems.join("; ")),
                    plugins_error_color(),
                );
            }
        }
        None if !matches!(plugin.state, PluginState::Unsupported(_)) => fact(
            "Components",
            Some("Listed once it is installed".to_string()),
            model_meta_color(),
        ),
        None => {}
    }
    if !plugin.state.installed() {
        lines.push(Line::default());
        lines.extend(model_wrapped_rows(
            PLUGINS_TRUST_WARNING,
            plugins_warning_color(),
            width,
        ));
    }
    lines.push(Line::default());
    lines.push(model_placeholder_row(
        PLUGINS_DETAIL_HINT,
        model_meta_color(),
        width,
    ));
    lines.push(model_rule(width));
    lines
}

/// The remove confirmation for `marketplace`, naming what goes with it.
fn remove_lines(
    menu: &PluginsMenu,
    marketplace: &str,
    selected: usize,
    width: u16,
) -> Vec<Line<'static>> {
    let installed: Vec<&str> = menu
        .catalog
        .plugins
        .iter()
        .filter(|p| p.marketplace == marketplace && p.state.installed())
        .map(|p| p.name.as_str())
        .collect();
    let consequence = match installed.len() {
        0 => "Nothing is installed from it.".to_string(),
        1 => format!("This also uninstalls its plugin {}.", installed[0]),
        n => format!(
            "This also uninstalls its {n} plugins: {}.",
            installed.join(", ")
        ),
    };
    let mut lines = vec![
        model_rule(width),
        super::header::page_title_line(PLUGINS_TITLE, width),
    ];
    lines.extend(model_wrapped_rows(
        &format!("Remove the {marketplace} marketplace?"),
        model_id_color(),
        width,
    ));
    lines.extend(model_wrapped_rows(&consequence, model_meta_color(), width));
    lines.push(Line::default());
    for (i, (label, description)) in REMOVE_ACTIONS.iter().enumerate() {
        lines.push(action_row(
            i,
            label,
            description,
            true,
            i == selected,
            width,
        ));
    }
    lines.push(Line::default());
    lines.push(model_placeholder_row(
        PLUGINS_DETAIL_HINT,
        model_meta_color(),
        width,
    ));
    lines.push(model_rule(width));
    lines
}

/// The page as lines — the list page sized to `height` (its ladder), the
/// detail and remove pages whole (a framed page taller than the terminal
/// flows, `docs/view-flow.md`). Empty when the page is closed. What
/// [`render_plugins_menu`] paints and [`plugins_menu_rows`] counts.
pub(super) fn plugins_view_lines(app: &App, width: u16, height: u16) -> Vec<Line<'static>> {
    let Some(menu) = app.plugins_menu.as_ref() else {
        return Vec::new();
    };
    match &menu.page {
        PluginsPage::List => list_lines(menu, width, height),
        PluginsPage::Detail { selected, .. } => match menu.detail_plugin() {
            Some(plugin) => detail_lines(menu, plugin, *selected, width),
            None => list_lines(menu, width, height),
        },
        PluginsPage::Remove {
            marketplace,
            selected,
        } => remove_lines(menu, marketplace, *selected, width),
    }
}

/// The rows the page's own frame occupies on a terminal `height` rows tall.
pub(super) fn plugins_menu_rows(app: &App, width: u16, height: u16) -> u16 {
    u16::try_from(plugins_view_lines(app, width, height).len()).unwrap_or(u16::MAX)
}

/// The live region's height while the page is open, `None` when it isn't.
/// Like every sibling page it replaces the composer — and only the
/// composer: the streaming strip keeps its rows above it.
#[must_use]
pub fn plugins_menu_height(app: &App, width: u16, term_height: u16) -> Option<u16> {
    app.plugins_menu.as_ref()?;
    Some(super::layout::view_height(
        app,
        width,
        plugins_menu_rows(app, width, term_height),
        term_height,
    ))
}

/// Paint the page into the live region in place of the composer.
pub fn render_plugins_menu(area: Rect, buf: &mut Buffer, app: &App) {
    super::view_flow::render_framed_tail(
        area,
        buf,
        plugins_view_lines(app, area.width, area.height),
    );
}
