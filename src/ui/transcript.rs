//! The Ctrl+O transcript overlay and the incremental cache behind it.
//!
//! [`TranscriptCache`] keeps a frozen prefix of per-item rendered rows so
//! opening the overlay on a long session is O(viewport), not O(history).
//! See `docs/tool-view-performance.md`.
//!
//! Beside the rows the same walk builds the page's **entry map**
//! ([`EntryMap`]): the row every cell opens on and its header in one row.
//! It is what lets the pager say where the reader is — the cell the window
//! opens inside pinned over its top row, ←/→ stepping from cell to cell, the
//! bottom rule counting the page — the Ctrl+D view's three aids
//! (`docs/context.md`), for the transcript. See `docs/transcript-pager.md`.

use super::agent::{AgentCellView, agent_cell_lines, agent_group_cells};
use super::assistant::expand_code_tabs;
use super::cached_lines::CachedLines;
use super::context_view::counted;
use super::conversation::is_shell_header;
use super::file_cell::{draft_cell_lines, generating_call};
use super::hook_cell::hook_report_full_lines;
use super::message::{compaction_full_lines, hook_note_lines, user_stamp_lines};
use super::reasoning::{reasoning_full_lines, reasoning_live_full_lines};
use super::theme::*;
use super::tool::{tool_full_lines, tool_header_pin};
use super::wrap::{clamp_spans, cols, ellipsize, truncate_cols};
use super::*;

/// Build the full conversation transcript shown in the tool-output view: the
/// startup header banner (docs/header.md — the overlay mirrors the inline
/// scrollback, which opens with it), then every user/assistant/error message
/// **and** every tool call's complete output, interleaved in the exact order
/// they happened (straight from `App::history`), followed by the live tail —
/// the in-progress reply and/or the running tool. A blank line separates
/// items. Tools are shown *expanded* here (the inline view collapses them).
/// Empty → the banner over a single placeholder line.
///
/// Only the **user** message shows its wall-clock `timestamp`: dim,
/// right-aligned on its own line below the message (`user_stamp_lines`) — the
/// **only** stamp displayed anywhere (AI replies, tools, and turn summaries
/// record one but never show it; the inline view never shows any; see
/// `docs/timestamps.md`).
///
/// [`transcript_page`]'s rows alone — what `/export` writes.
#[must_use]
pub fn transcript_lines(app: &App, width: u16) -> Vec<Line<'static>> {
    transcript_page(app, width).lines
}

/// The whole transcript as one built [`TranscriptPage`]: [`transcript_lines`]'
/// rows with the map of their entries. A fresh [`TranscriptCache`] refreshed
/// once — the incremental build *is* the only transcript implementation (one
/// code path, so the cached and from-scratch pages can never drift apart;
/// the draw loop reuses a long-lived cache instead of paying this full
/// build).
#[must_use]
pub fn transcript_page(app: &App, width: u16) -> TranscriptPage {
    let mut cache = TranscriptCache::new();
    cache.refresh(app, width);
    TranscriptPage {
        lines: cache.rows.owned_range(0..cache.rows.len()),
        entries: cache.entries,
    }
}

/// The line range the backtrack preview's highlighted user message occupies
/// in [`transcript_lines`]'s output — the scroll-into-view target
/// ([`backtrack_scroll`]); `None` when no preview is active. Computed by the
/// same walk that styles the highlight (a fresh [`TranscriptCache`]), so the
/// two can never drift. See `docs/backtrack.md`.
#[must_use]
pub fn transcript_selection(app: &App, width: u16) -> Option<Range<usize>> {
    let mut cache = TranscriptCache::new();
    cache.refresh(app, width);
    cache.selection
}

/// One built page of the Ctrl+O pager — the transcript's rows and the map of
/// the entries they hold: [`transcript_page`]'s whole conversation, or
/// [`agent_transcript_page`]'s viewed agent. The Ctrl+D view's
/// [`DebugBody`](super::DebugBody), for the transcript; the long-lived
/// [`TranscriptCache`] holds the same two things compactly and paints through
/// the same renderer.
#[derive(Default)]
pub struct TranscriptPage {
    /// The page's rows, top to bottom.
    pub lines: Vec<Line<'static>>,
    /// Where each entry opens and ends, and its header in one row.
    entries: EntryMap,
}

impl TranscriptPage {
    /// The row each entry opens on, ascending — what ←/→ step between
    /// ([`App::resolve_tool_jump`](crate::app::App::resolve_tool_jump)).
    #[must_use]
    pub fn entry_rows(&self) -> &[usize] {
        self.entries.starts()
    }

    /// The header pinned over the top row of a window opening at `scroll`,
    /// `rows` tall — [`EntryMap::pinned`], for the tests that read a pin
    /// without painting a page.
    #[cfg(test)]
    pub(super) fn pinned(&self, scroll: usize, rows: usize) -> Option<Line<'_>> {
        self.entries.pinned(scroll, rows)
    }
}

/// What an entry adds to the bottom rule's summary.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    /// A user prompt or an assistant reply.
    Message,
    /// A tool call: a backend tool, a task call, a launched subagent.
    Call,
    /// Every other cell — a `!` command, a thought, a notice, a hook's run.
    Other,
}

/// One entry as its walk step renders it, its rows counted inside that
/// step's [`Block`].
struct EntryDraft {
    rows: Range<usize>,
    /// The entry's header in one row — `None` for an entry whose first row
    /// is its own text (a message, a notice), which has nothing to pin.
    pin: Option<Line<'static>>,
    kind: EntryKind,
    /// Whether these rows carry on the entry flush above them instead of
    /// opening one: a `!` command's output under its `! command` header.
    continues: bool,
}

/// Rows with the entries they hold — what one step of the transcript walk
/// renders, so the map is built by the very walk that builds the rows and
/// the two can never disagree about where a cell is.
#[derive(Default)]
struct Block {
    lines: Vec<Line<'static>>,
    entries: Vec<EntryDraft>,
}

impl Block {
    /// Append `lines` as one entry — a ←/→ stop that pins `pin`.
    fn entry(&mut self, lines: Vec<Line<'static>>, pin: Option<Line<'static>>, kind: EntryKind) {
        let start = self.lines.len();
        self.lines.extend(lines);
        self.entries.push(EntryDraft {
            rows: start..self.lines.len(),
            pin,
            kind,
            continues: false,
        });
    }

    /// Append `lines` as an entry whose **first row is its header** — an
    /// agent's `● Agent(…)`, a thought's `Thought for …`, a hook run's
    /// `● Ran 1 Stop hook` — pinned as that row, cut with `…` at the width.
    fn headed(&mut self, lines: Vec<Line<'static>>, width: u16, kind: EntryKind) {
        let pin = lines
            .first()
            .map(|row| clamp_spans(row.spans.clone(), usize::from(width)));
        self.entry(lines, pin, kind);
    }

    /// Append `lines` as the rest of the entry flush above them — a `!`
    /// command's headerless output under its header (`docs/shell-command.md`).
    fn continuation(&mut self, lines: Vec<Line<'static>>) {
        let start = self.lines.len();
        self.lines.extend(lines);
        self.entries.push(EntryDraft {
            rows: start..self.lines.len(),
            pin: None,
            kind: EntryKind::Other,
            continues: true,
        });
    }

    /// Append rows that belong to no entry — the banner, a turn's summary,
    /// the pending backlog.
    fn plain(&mut self, lines: impl IntoIterator<Item = Line<'static>>) {
        self.lines.extend(lines);
    }

    /// Append `lines` to the entry just pushed — the pictures a cell shows
    /// under itself, which scroll and pin with it (`docs/images.md`).
    fn extend_last(&mut self, lines: Vec<Line<'static>>) {
        if lines.is_empty() {
            return;
        }
        self.lines.extend(lines);
        if let Some(last) = self.entries.last_mut() {
            last.rows.end = self.lines.len();
        }
    }

    /// The blank row that follows a cell.
    fn spacer(&mut self) {
        self.lines.push(Line::default());
    }

    /// Append `other` under this block, its entries moving down with its rows.
    fn append(&mut self, other: Self) {
        let base = self.lines.len();
        self.lines.extend(other.lines);
        self.entries
            .extend(other.entries.into_iter().map(|mut draft| {
                draft.rows = draft.rows.start + base..draft.rows.end + base;
                draft
            }));
    }
}

/// The map of a transcript page's **entries** — the cells a reader moves
/// between: a message, a tool call over its output, a `!` command, a thought,
/// an agent's cell, a notice. Three things read it, all through the pager
/// (`docs/transcript-pager.md`): the header pinned over the window's top row
/// ([`Self::pinned`]), the ←/→ step ([`Self::starts`]) and the bottom rule's
/// count ([`Self::summary`]).
///
/// Built beside the rows, by the same walk. The headers live in a
/// [`CachedLines`] of their own — one row a pinning entry — so the map of a
/// long session costs about its headers' text, like the rows it describes.
#[derive(Default)]
pub(super) struct EntryMap {
    /// The row each entry opens on, ascending.
    starts: Vec<usize>,
    /// Per entry, beside `starts`.
    spans: Vec<EntrySpan>,
    /// The entries' one-row headers; an entry names its row here.
    pins: CachedLines,
    /// How many entries are messages, and how many tool calls.
    messages: usize,
    calls: usize,
}

/// See [`EntryMap`].
struct EntrySpan {
    /// One past the entry's last row — the blank spacer after it excluded.
    end: usize,
    /// Its header's row in [`EntryMap::pins`], when it has one to pin.
    pin: Option<usize>,
}

/// Where an [`EntryMap`] stood: what a rebuilt live tail rewinds it to
/// ([`EntryMap::rewind`]).
#[derive(Clone, Copy, Default)]
struct EntryMark {
    entries: usize,
    pins: usize,
    /// The last entry's end — a tail can carry that entry on (a running `!`
    /// command's output under its committed header).
    last_end: usize,
    messages: usize,
    calls: usize,
}

impl EntryMap {
    /// Map `drafts`, whose rows start at row `base` of the page.
    fn extend(&mut self, base: usize, drafts: Vec<EntryDraft>) {
        for draft in drafts {
            let (start, end) = (base + draft.rows.start, base + draft.rows.end);
            // Rows flush under the entry above them are more of that entry.
            // (With nothing above to carry on — a headerless cell that lost
            // its header — they stand as an entry of their own, pinning
            // nothing.)
            if draft.continues
                && let Some(last) = self.spans.last_mut()
                && last.end == start
            {
                last.end = end;
                continue;
            }
            if start == end {
                continue;
            }
            let pin = draft.pin.map(|line| {
                let row = self.pins.len();
                self.pins.extend([line]);
                row
            });
            match draft.kind {
                EntryKind::Message => self.messages += 1,
                EntryKind::Call => self.calls += 1,
                EntryKind::Other => {}
            }
            self.starts.push(start);
            self.spans.push(EntrySpan { end, pin });
        }
    }

    /// Where the map stands now.
    fn mark(&self) -> EntryMark {
        EntryMark {
            entries: self.starts.len(),
            pins: self.pins.len(),
            last_end: self.spans.last().map_or(0, |span| span.end),
            messages: self.messages,
            calls: self.calls,
        }
    }

    /// Drop everything mapped since `mark` — the live tail's entries, and
    /// whatever the tail added to the entry it carried on.
    fn rewind(&mut self, mark: EntryMark) {
        self.starts.truncate(mark.entries);
        self.spans.truncate(mark.entries);
        self.pins.truncate(mark.pins);
        if let Some(last) = self.spans.last_mut() {
            last.end = mark.last_end;
        }
        self.messages = mark.messages;
        self.calls = mark.calls;
    }

    /// The row each entry opens on, ascending.
    pub(super) fn starts(&self) -> &[usize] {
        &self.starts
    }

    /// The header to **pin** over the top row of a window opening at
    /// `scroll`, `rows` tall: the entry the window opens inside, while its
    /// own first row is scrolled off above — so deep in a command's output
    /// the top row still says which command printed it. The Ctrl+D view's
    /// rule (`pinned_header`, `docs/context.md`), over entries whose
    /// headers can run to several rows: nothing on the entry's first row
    /// (its header is already on top), nor on its last (the pin would cover
    /// the only row of it left, a header stacked on the next cell), nor in
    /// a window too short to give a row up ([`PAGER_PIN_MIN_ROWS`]), nor for
    /// an entry with no header apart from its text.
    pub(super) fn pinned(&self, scroll: usize, rows: usize) -> Option<Line<'_>> {
        if rows < PAGER_PIN_MIN_ROWS {
            return None;
        }
        let index = self
            .starts
            .partition_point(|&start| start <= scroll)
            .checked_sub(1)?;
        let span = &self.spans[index];
        if self.starts[index] == scroll || scroll + 1 >= span.end {
            return None;
        }
        let pin = span.pin?;
        self.pins.range(pin..pin + 1).pop()
    }

    /// The lead of the bottom rule: `9 messages · 14 tool calls` — what the
    /// page holds, the Ctrl+D rule's `5 messages · ≈1.2k tokens` for the
    /// transcript. A count of nothing is left out; `None` with neither.
    fn summary(&self) -> Option<String> {
        let counts: Vec<String> = [
            (self.messages, PAGER_NOUN_MESSAGE),
            (self.calls, PAGER_NOUN_TOOL_CALL),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, noun)| counted(count, noun))
        .collect();
        (!counts.is_empty()).then(|| counts.join(CONTEXT_DETAIL_SEPARATOR))
    }
}

/// A `!` shell cell's header **in one row** — what the pager pins while the
/// window opens inside the command's output: the dark `! command` line
/// itself when the command fits it, else its first line cut with `…`.
fn shell_header_pin(command: &str, width: u16) -> Line<'static> {
    let room = usize::from(width.saturating_sub(BULLET_WIDTH).max(1));
    let command = expand_code_tabs(command);
    let first = command.split('\n').next().unwrap_or_default();
    let shown = if first.len() == command.len() {
        ellipsize(first, room)
    } else {
        let kept = truncate_cols(first, room.saturating_sub(cols(TOOL_HEADER_ELLIPSIS)));
        format!("{}{TOOL_HEADER_ELLIPSIS}", kept.trim_end())
    };
    let row = message_lines(Role::Shell, &shown, width)
        .into_iter()
        .next()
        .unwrap_or_default();
    // The dark line is the row's own style; keep it over the clamp, which
    // only bites on a terminal narrower than the bullet.
    let style = row.style;
    clamp_spans(row.spans, usize::from(width)).style(style)
}

/// One history item's transcript rows — the message (or the tool's *expanded*
/// output, or a summary/background notice) plus its trailing blank spacer —
/// with the entries they hold, self-contained so [`TranscriptCache`] can
/// render each committed item exactly once and only ever append. The spacer
/// is skipped after a shell command's header ([`is_shell_header`]): its
/// tool's `⎿` output sits flush below it, whether that tool is already in
/// history or still the running live tail, so the overlay renders the same
/// exec cell as the inline view — and the map reads the pair as one entry.
///
/// The second value is `Some(message-row count)` for a **user** message — the
/// span the Esc-Esc backtrack preview reverses (its timestamp line below stays
/// normal; see `docs/backtrack.md`) — `None` for everything else.
fn transcript_item_block(
    item: &HistoryItem,
    width: u16,
    paths: &PathDisplay,
) -> (Block, Option<usize>) {
    let mut block = Block::default();
    let mut user_rows = None;
    match item {
        HistoryItem::Message(m) => {
            let mut lines = message_lines(m.role, &m.text, width);
            let (pin, kind) = match m.role {
                Role::User => {
                    user_rows = Some(lines.len());
                    lines.extend(user_stamp_lines(&m.timestamp, width));
                    (None, EntryKind::Message)
                }
                Role::Assistant => (None, EntryKind::Message),
                // The dark `! command` line heads the exec cell whose output
                // the next item — its headerless tool — carries on.
                Role::Shell => (Some(shell_header_pin(&m.text, width)), EntryKind::Other),
                Role::Error | Role::System => (None, EntryKind::Other),
            };
            block.entry(lines, pin, kind);
        }
        HistoryItem::Tool(t) if t.shell => {
            block.continuation(tool_full_lines(t, width, paths));
        }
        HistoryItem::Tool(t) => block.entry(
            tool_full_lines(t, width, paths),
            Some(tool_header_pin(t, width, paths)),
            EntryKind::Call,
        ),
        // A task call is invisible inline but the transcript is the full
        // record: expand it as an ordinary tool cell —
        // `● TaskCreate(subject)` over its `⎿` result (docs/task-tools.md).
        HistoryItem::TaskCall(t) => {
            let call = t.as_tool_call();
            block.entry(
                tool_full_lines(&call, width, paths),
                Some(tool_header_pin(&call, width, paths)),
                EntryKind::Call,
            );
        }
        // Turn meta, not a cell: nothing to step onto, nothing to pin.
        HistoryItem::Summary(s) => block.plain(summary_lines(s, width)),
        // A notice is all headline — a stop, with no body to pin over.
        HistoryItem::Background(n) => {
            block.entry(background_notice_lines(n, width), None, EntryKind::Other)
        }
        // The transcript expands the group into one `● Agent({description})`
        // cell per subagent — prompt, nested tool headers, response, and the
        // Done/Interrupted footer (docs/agent-tool.md); the inline view shows
        // the collapsed tree cell. Each is an entry of its own.
        HistoryItem::AgentGroup(g) => {
            for (i, cell) in agent_group_cells(g, width, paths).into_iter().enumerate() {
                if i > 0 {
                    block.spacer();
                }
                block.headed(cell, width, EntryKind::Call);
            }
        }
        HistoryItem::AgentNotice(n) => {
            block.entry(agent_notice_lines(n, width), None, EntryKind::Other);
        }
        // The transcript expands the marker with its summary body — the
        // inline view keeps it collapsed (docs/compact.md).
        HistoryItem::Compaction(c) => {
            block.headed(compaction_full_lines(c, width), width, EntryKind::Other);
        }
        // The transcript is where a thought's whole chain-of-thought lives —
        // inline it is the one collapsed line (docs/thinking-stream.md).
        HistoryItem::Reasoning(r) => {
            block.headed(reasoning_full_lines(r, width), width, EntryKind::Other);
        }
        // What the hooks said, expanded — each hook that ran and what it
        // said (docs/hooks.md *The hook-run cell*); a note without a report
        // keeps its label over the text the model read.
        HistoryItem::HookNote(n) => {
            let lines = match &n.report {
                Some(report) => hook_report_full_lines(report, width),
                None => hook_note_lines(n, width),
            };
            block.headed(lines, width, EntryKind::Other);
        }
    }
    // The transcript draws the same pictures the inline view does — the
    // reserved rows are ordinary lines, so the overlay's paint stamps them
    // exactly as scrollback's does (`docs/images.md`). They are rows of the
    // cell that shows them.
    block.extend_last(super::image::image_block_lines(item, width));
    if !is_shell_header(item) {
        block.spacer();
    }
    (block, user_rows)
}

/// The Ctrl+O transcript of the **viewed agent's** session
/// (`docs/agent-tool.md`), or `None` when no agent view is up (the caller
/// falls back to the main [`TranscriptCache`]). The banner over the agent's
/// items (tools expanded, exactly like the main walk) and its live tail —
/// the in-progress reply and the live tool queue — mapped the way the main
/// page is, so the pager pins and steps through an agent's cells too. Built
/// fresh per draw: an agent transcript is bounded by one task's work, so the
/// incremental cache isn't warranted.
#[must_use]
pub fn agent_transcript_page(app: &App, width: u16) -> Option<TranscriptPage> {
    let run = app.viewed_agent()?;
    let paths = app.path_display();
    let mut page = Block::default();
    page.plain(header_lines(app, width));
    page.spacer();
    let chrome_rows = page.lines.len();
    for item in &run.history {
        page.append(transcript_item_block(item, width, paths).0);
    }
    if let Some(text) = run.streaming.as_deref().filter(|text| !text.is_empty()) {
        page.entry(
            message_lines(Role::Assistant, text, width),
            None,
            EntryKind::Message,
        );
        page.spacer();
    }
    // The agent's open thinking phase, whole — the main tail's order and its
    // reason: the pager has no row budget, unlike the strip's windowed block
    // (`docs/thinking-stream.md`, `docs/agent-view-streaming.md`).
    if let Some(text) = run.reasoning() {
        page.headed(
            reasoning_live_full_lines(text, width),
            width,
            EntryKind::Other,
        );
        page.spacer();
    }
    page.append(live_calls_block(
        &run.tool_queue,
        run.drafts(),
        width,
        paths,
    ));
    // …and what the user typed into this agent while it works — the messages
    // waiting for its next round boundary **and** the Tab follow-up turns
    // waiting for it to settle. The main tail's rule (`docs/queue.md`): the
    // Ctrl+O view never hides a pending message, so both sets gate it or a
    // follow-up queued on its own would be invisible here. `queued_lines`
    // reads the viewed agent's own sets, so this is that agent's backlog, not
    // the session's.
    if !run.queued.is_empty() || !run.followups.is_empty() {
        page.plain(queued_lines(app, width));
        page.spacer();
    }
    if page.lines.len() == chrome_rows {
        page.plain([Line::from(Span::styled(
            TOOL_VIEW_EMPTY.to_string(),
            Style::new().fg(tool_dim_color()),
        ))]);
    }
    let mut entries = EntryMap::default();
    entries.extend(0, page.entries);
    Some(TranscriptPage {
        lines: page.lines,
        entries,
    })
}

/// [`agent_transcript_page`]'s rows alone — what `/export` writes from inside
/// an agent session view.
#[must_use]
pub fn agent_transcript_lines(app: &App, width: u16) -> Option<Vec<Line<'static>>> {
    agent_transcript_page(app, width).map(|page| page.lines)
}

/// The pager's scrolling-body height: the screen less the title + footer chrome.
#[must_use]
pub fn tool_view_body_rows(screen_height: u16) -> usize {
    screen_height.saturating_sub(TOOL_VIEW_TITLE_ROWS + TOOL_VIEW_FOOTER_ROWS) as usize
}

/// The largest scroll offset for a transcript of `line_count` rows — the content
/// height minus the body window, so the last line can reach the bottom but not
/// past it. Pure over the count so the caller can reuse a cached line build (see
/// [`TranscriptCache`]) instead of rebuilding just to clamp.
#[must_use]
pub fn tool_view_max_scroll_for(line_count: usize, screen_height: u16) -> usize {
    line_count.saturating_sub(tool_view_body_rows(screen_height))
}

/// The largest the transcript scroll offset can be on a `screen_height`-row
/// screen. Convenience over [`tool_view_max_scroll_for`] that builds the
/// transcript itself (the draw loop instead reuses [`TranscriptCache`]).
#[must_use]
pub fn tool_view_max_scroll(app: &App, width: u16, screen_height: u16) -> usize {
    tool_view_max_scroll_for(transcript_lines(app, width).len(), screen_height)
}

/// Caches the Ctrl+O overlay's built transcript **incrementally**, so opening
/// the overlay, scrolling it, and following a live stream under it all avoid
/// re-rendering history — that walk is O(history) and, with real grammar
/// highlighting over every expanded tool cell, cost hundreds of ms on a big
/// resumed session (the old open re-highlighted everything on a blank alt
/// screen). Owned by the event loop like [`StreamRender`]; it is **retained
/// across overlay closes** (reopening is O(live tail)) and pre-warmed at the
/// boundary ([`warm`]) so the open itself renders nothing.
///
/// Committed history items are immutable and history only ever grows — every
/// other mutation (a `/clear`, a `/resume` load, a backtrack truncation, an
/// interrupt-undo pop) bumps [`App::history_generation`]. That makes
/// `(generation, width)` pin the **frozen prefix** exactly: the first `frozen_rows`
/// holds the banner chrome plus every committed item, rendered once
/// (`transcript_item_block`); each refresh truncates the volatile live tail
/// (in-progress reply, live tool queue, queued backlog) off the end and
/// re-renders just that. The page's `EntryMap` rides the same split: the
/// frozen items are mapped once, as they are rendered, and a refresh rewinds
/// the map to the frozen prefix's mark before mapping the new tail
/// (`docs/transcript-pager.md`). The Esc-Esc backtrack highlight — REVERSED rows
/// *inside* the frozen prefix — is applied as an in-place style diff
/// (`Self::restyle_selection`), never a re-render. A cheap `TranscriptSig`
/// short-circuits the refresh entirely while nothing changed, so a scroll
/// keypress is O(viewport). Rows live in compact text/style storage; only the
/// visible viewport expands into ratatui lines when the pager paints.
///
/// [`warm`]: Self::warm
#[derive(Default)]
pub struct TranscriptCache {
    /// Pins the frozen prefix: `(history generation, width, session cwd)` —
    /// any mismatch invalidates every rendered item (the cwd feeds the banner
    /// chrome above them). `None` until the first build.
    pub(super) key: Option<FrozenKey>,
    sig: Option<TranscriptSig>,
    /// The full transcript, compacted after rendering each item. The pager
    /// expands only its visible window; text and styles are stored once.
    rows: CachedLines,
    /// Materialized only by the explicit whole-transcript `lines` accessor.
    /// The interactive pager never fills this compatibility view.
    pub(super) expanded: Option<Vec<Line<'static>>>,
    /// Rows of banner chrome at the top of `rows` (the empty-transcript
    /// placeholder keys on "nothing beyond the banner").
    chrome_rows: usize,
    /// End of the frozen prefix in `rows`; the live tail is rebuilt above it.
    frozen_rows: usize,
    /// Per rendered history item: its row count (for selection offsets) and,
    /// for a user message, the reversible message-row span of the backtrack
    /// preview (`transcript_item_block`).
    items: Vec<RenderedItem>,
    /// The map of the page's entries, built beside `rows` by the same walk.
    entries: EntryMap,
    /// Where `entries` stood at the end of the frozen prefix — what a
    /// rebuilt live tail rewinds it to.
    frozen_entries: EntryMark,
    /// The frozen rows currently carrying the backtrack preview's REVERSED
    /// styling, so a selection step can undo exactly what it applied.
    reversed: Option<Range<usize>>,
    pub(super) selection: Option<Range<usize>>,
    /// Test-only: how many refreshes did any rebuild work — so a test can
    /// prove a scroll (unchanged signature) is a cache hit, not a rebuild.
    #[cfg(test)]
    pub(super) builds: usize,
    /// Test-only: how many history items were rendered, ever — so a test can
    /// prove the frozen prefix is reused, not re-rendered.
    #[cfg(test)]
    pub(super) item_renders: usize,
}

/// What pins [`TranscriptCache`]'s frozen prefix — see the struct docs.
#[derive(PartialEq, Eq)]
pub(super) struct FrozenKey {
    generation: u64,
    pub(super) width: u16,
    pub(super) cwd: Option<String>,
    /// The theme the rows were painted in — a `/theme` switch re-renders
    /// every frozen item, since their colours are baked into the rows
    /// (`docs/theme.md`).
    theme: crate::app::Theme,
}

/// One rendered history item's shape inside the frozen prefix.
struct RenderedItem {
    /// Rows this item occupies (message + stamp + spacer / expanded tool cell).
    pub(super) rows: usize,
    /// `Some(message-row count)` for a user message — the span the backtrack
    /// preview reverses; `None` otherwise.
    user_rows: Option<usize>,
}

/// The cheap fingerprint of every input to a [`TranscriptCache`] refresh — see
/// the struct docs for why lengths suffice (append-only history, plus the
/// generation catching every non-append mutation; a same-length replace after
/// an interrupt-undo pop would fool lengths alone).
#[derive(PartialEq, Eq)]
struct TranscriptSig {
    generation: u64,
    /// The active theme — the rows' colours depend on it (`docs/theme.md`).
    theme: crate::app::Theme,
    pub(super) width: u16,
    history_len: usize,
    /// Display length of the session cwd shown in the banner chrome (`None`
    /// before the boundary injects it) — set once at startup, but cheap to
    /// fingerprint, so a late injection can't leave a stale banner.
    cwd_len: Option<usize>,
    /// Live in-progress reply length (`None` when not streaming).
    streaming_len: Option<usize>,
    /// The open thinking phase's length (`None` outside one) — so a thought
    /// streaming under the overlay invalidates the tail exactly like a
    /// streaming tool's output, and Ctrl+O mid-think follows it rather than
    /// showing a frozen snapshot (`docs/thinking-stream.md`).
    reasoning_len: Option<usize>,
    /// The live tool queue's shape: `(number of live calls, front call status,
    /// front output length)`, `None` when none run. A **parallel batch** shrinks
    /// as each call commits (also bumping `history_len`) and the front flips
    /// `Waiting`→`Running` when it starts. The **front output length** changes as
    /// a running `bash` call **streams** its output
    /// ([`crate::stream::StreamEvent::ToolOutput`]) — so the Ctrl+O overlay
    /// rebuilds and tails the live output rather than showing a frozen snapshot
    /// (`docs/tool-streaming.md`); without it a single streaming call leaves the
    /// queue length and status unchanged and the overlay would go static. See
    /// `docs/parallel-tools.md`.
    pub(super) tool_queue: Option<(usize, ToolStatus, usize)>,
    /// The running call's revision ([`App::tool_revision`]): a terminal
    /// session's same-length redraw (`45%` → `46%`) or a refined header
    /// changes no length above (`docs/interactive-shell.md`).
    tool_revision: u64,
    /// The round's drafts' revision: a `write` streaming into its cell moves
    /// no length above, and the overlay follows it like a streaming tool's
    /// output (`docs/write-streaming.md`).
    drafts_revision: u64,
    /// How many messages are waiting above the box — the follow-up entries
    /// **and** the ones handed to the running turn. Both, because pushing onto
    /// `App::steered` changes no history length and no tool queue, so a
    /// signature blind to it would leave the overlay frozen on a page that no
    /// longer matches the strip (`docs/queue.md`).
    queued_len: usize,
    backtrack_selected: Option<usize>,
    /// The subagent roster's mutation counter — a live agent streaming (its
    /// tree counters, its Ctrl+O cell) invalidates the tail exactly like a
    /// streaming tool (docs/agent-tool.md).
    agents_generation: u64,
}

impl TranscriptSig {
    fn of(app: &App, width: u16) -> Self {
        let queue = app.tool_queue();
        Self {
            generation: app.history_generation(),
            theme: super::palette::active_theme(),
            width,
            history_len: app.history.len(),
            cwd_len: app.session.as_ref().map(|s| s.cwd.len()),
            streaming_len: app.streaming_text().map(str::len),
            reasoning_len: app.reasoning().map(str::len),
            tool_queue: queue
                .front()
                .map(|t| (queue.len(), t.status, t.output.len())),
            tool_revision: app.tool_revision(),
            drafts_revision: app.tool_drafts().revision(),
            queued_len: app.queued.len() + app.steered.len(),
            backtrack_selected: app.backtrack.selected,
            agents_generation: app.agents_generation(),
        }
    }
}

impl TranscriptCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop the whole cache — the rendered transcript with it. Not part of the
    /// overlay lifecycle (the cache is deliberately retained across closes so
    /// reopening stays O(live tail)); for a caller that wants the memory back.
    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// Pre-render the frozen prefix at the boundary, ahead of any overlay
    /// draw — after a `/resume` load, after each committed item — so pressing
    /// Ctrl+O finds every history item already rendered and pays only the
    /// live tail. When nothing changed this is a few integer compares.
    ///
    /// A **width-only** mismatch is deliberately skipped: resize events arrive
    /// in bursts (a drag delivers dozens), and a full O(history) re-render per
    /// event would freeze the loop — the first overlay draw at the new width
    /// pays the rebuild instead (behind the still-painted inline screen).
    pub fn warm(&mut self, app: &App, width: u16) {
        let width_only_miss = self.key.as_ref().is_some_and(|k| {
            k.generation == app.history_generation()
                && k.cwd.as_deref() == app.session.as_ref().map(|s| s.cwd.as_str())
                && k.theme == super::palette::active_theme()
                && k.width != width
        });
        if width_only_miss {
            return;
        }
        if self.ensure_frozen(app, width) {
            self.expanded = None;
            // The tail was truncated off (or the prefix reset): the next
            // refresh must rebuild it even if the volatile signature matches.
            self.sig = None;
        }
    }

    /// Bring the frozen prefix up to date with `app.history` at `width`:
    /// reset it when the [`FrozenKey`] mismatches, then render and append any
    /// items not yet cached. Returns whether anything changed; when it did,
    /// `rows` holds **only** chrome + frozen items (the live tail was
    /// truncated off) and the caller must rebuild the tail.
    fn ensure_frozen(&mut self, app: &App, width: u16) -> bool {
        let key_matches = self.key.as_ref().is_some_and(|k| {
            k.generation == app.history_generation()
                && k.width == width
                && k.cwd.as_deref() == app.session.as_ref().map(|s| s.cwd.as_str())
                && k.theme == super::palette::active_theme()
        });
        if !key_matches {
            self.key = Some(FrozenKey {
                generation: app.history_generation(),
                width,
                cwd: app.session.as_ref().map(|s| s.cwd.clone()),
                theme: super::palette::active_theme(),
            });
            // The header banner tops the transcript exactly as it tops the
            // inline conversation (docs/header.md) — the overlay mirrors the
            // real scrollback, so Ctrl+O never hides it.
            self.rows.clear();
            self.rows.extend(header_lines(app, width));
            self.rows.extend([Line::default()]);
            self.chrome_rows = self.rows.len();
            self.frozen_rows = self.chrome_rows;
            self.items.clear();
            self.entries = EntryMap::default();
            self.reversed = None;
        } else if self.items.len() == app.history.len() {
            return false;
        } else {
            self.drop_tail();
        }
        // Append the not-yet-rendered items (all of them after a reset). The
        // generation guarantees the cached prefix is a prefix of `history`.
        for item in app.history.get(self.items.len()..).unwrap_or(&[]) {
            let (block, user_rows) = transcript_item_block(item, width, app.path_display());
            self.items.push(RenderedItem {
                rows: block.lines.len(),
                user_rows,
            });
            self.frozen_rows += block.lines.len();
            self.push_block(block);
            #[cfg(test)]
            {
                self.item_renders += 1;
            }
        }
        self.frozen_entries = self.entries.mark();
        true
    }

    /// Drop the volatile live tail — its rows, and its entries with them —
    /// leaving the frozen prefix exactly as it was rendered.
    fn drop_tail(&mut self) {
        self.rows.truncate(self.frozen_rows);
        self.entries.rewind(self.frozen_entries);
    }

    /// Append a rendered block: its rows, and its entries at the rows they
    /// land on.
    fn push_block(&mut self, block: Block) {
        self.entries.extend(self.rows.len(), block.entries);
        self.rows.extend(block.lines);
    }

    /// Apply the backtrack preview's REVERSED highlight to the selected user
    /// message's rows — an in-place style diff on the frozen prefix (undo the
    /// old span, style the new), exactly mirroring the styling a from-scratch
    /// build applies, so stepping the selection never re-renders anything.
    fn restyle_selection(&mut self, app: &App) {
        let target = app.backtrack.selected.and_then(|ordinal| {
            let mut seen = 0usize;
            let mut row = self.chrome_rows;
            for item in &self.items {
                if let Some(user_rows) = item.user_rows {
                    if seen == ordinal {
                        return Some(row..row + user_rows);
                    }
                    seen += 1;
                }
                row += item.rows;
            }
            None
        });
        if self.reversed != target {
            if let Some(old) = self.reversed.take() {
                self.rows.set_reversed(old, false);
            }
            if let Some(new) = target.clone() {
                self.rows.set_reversed(new, true);
            }
            self.reversed = target.clone();
        }
        self.selection = target;
    }

    /// Rebuild the live tail above the frozen prefix: the in-progress
    /// assistant text, then every live tool call — the running one followed by
    /// any `⎿ Waiting…` siblings of a parallel batch, in order, so the overlay
    /// shows the full live picture and a waiting call is never hidden under
    /// Ctrl+O (docs/parallel-tools.md) — then the still-queued backlog
    /// ([`queued_lines`]' inset rows, docs/queue.md), and the placeholder when
    /// nothing at all follows the banner.
    fn build_tail(&mut self, app: &App, width: u16) {
        let paths = app.path_display();
        let mut tail = Block::default();
        if let Some(text) = app.streaming_text()
            && !text.is_empty()
        {
            tail.entry(
                message_lines(Role::Assistant, text, width),
                None,
                EntryKind::Message,
            );
            tail.spacer();
        }
        // An open thinking phase, whole (the pager has no row budget, unlike
        // the strip's windowed block) — docs/thinking-stream.md.
        if let Some(text) = app.reasoning() {
            tail.headed(
                reasoning_live_full_lines(text, width),
                width,
                EntryKind::Other,
            );
            tail.spacer();
        }
        // The live agent group's members expand as their own `● Agent(…)`
        // cells — activity live — before the tool queue, mirroring the strip's
        // order (docs/agent-tool.md). Committed groups render from history.
        if let Some(live) = app.agent_group() {
            for id in &live.ids {
                if let Some(run) = app.agent(id) {
                    tail.headed(
                        agent_cell_lines(&AgentCellView::of_run(run), width, paths),
                        width,
                        EntryKind::Call,
                    );
                    tail.spacer();
                }
            }
        }
        tail.append(live_calls_block(
            app.tool_queue(),
            app.tool_drafts(),
            width,
            paths,
        ));
        if !app.queued.is_empty() || !app.steered.is_empty() {
            tail.plain(queued_lines(app, width));
            tail.spacer();
        }
        self.push_block(tail);
        if self.rows.len() == self.chrome_rows {
            self.rows.extend([Line::from(Span::styled(
                TOOL_VIEW_EMPTY.to_string(),
                Style::new().fg(tool_dim_color()),
            ))]);
        }
    }

    /// Rebuild what changed since the last call — nothing when the signature
    /// matches, otherwise the frozen-prefix append + selection restyle + live
    /// tail (see the struct docs).
    fn refresh(&mut self, app: &App, width: u16) {
        let sig = TranscriptSig::of(app, width);
        if self.sig.as_ref() == Some(&sig) {
            return;
        }
        self.expanded = None;
        if !self.ensure_frozen(app, width) {
            // Only the volatile tail changed: drop it, keep the frozen prefix.
            self.drop_tail();
        }
        self.restyle_selection(app);
        self.build_tail(app, width);
        self.sig = Some(sig);
        #[cfg(test)]
        {
            self.builds += 1;
        }
    }

    /// The complete, owned transcript rows, rebuilding first only if stale.
    /// Call [`Self::render`] to paint a pager without materializing every row.
    pub fn lines(&mut self, app: &App, width: u16) -> &[Line<'static>] {
        self.refresh(app, width);
        self.expanded
            .get_or_insert_with(|| self.rows.owned_range(0..self.rows.len()))
    }

    /// Paint the pager from compact rows, expanding only its visible window.
    /// Warming and scrolling retain the full transcript without holding a
    /// `String` and a complete `Style` for each highlighted token.
    pub fn render(&mut self, area: Rect, buf: &mut Buffer, app: &App) {
        self.refresh(app, area.width);
        // A caller may previously have requested all owned rows with `lines`.
        // The pager needs only a window, so release that compatibility view.
        self.expanded = None;
        let count = self.rows.len();
        let body_rows = tool_view_body_rows(area.height);
        let scroll = app.tool_scroll.min(count.saturating_sub(body_rows));
        let end = scroll.saturating_add(body_rows).min(count);
        render_tool_view_window(
            area,
            buf,
            app,
            count,
            self.rows.range(scroll..end),
            &self.entries,
        );
    }

    /// The row each of the page's entries opens on, ascending, rebuilding
    /// first only if stale — what the draw resolves a ←/→ step against
    /// ([`App::resolve_tool_jump`](crate::app::App::resolve_tool_jump)), the
    /// same build the render then paints.
    pub fn entry_rows(&mut self, app: &App, width: u16) -> &[usize] {
        self.refresh(app, width);
        self.entries.starts()
    }

    /// The cached row count (for the scroll clamp) — no borrow held.
    pub fn line_count(&mut self, app: &App, width: u16) -> usize {
        self.refresh(app, width);
        self.rows.len()
    }

    /// The cached backtrack-preview selection range, rebuilding first if stale.
    pub fn selection(&mut self, app: &App, width: u16) -> Option<Range<usize>> {
        self.refresh(app, width);
        self.selection.clone()
    }
}

/// Every live call of a conversation, expanded for the pager, each over a
/// blank row: the queue's cells in order — a queued previewed call with the
/// whole file it streamed under its `Waiting…`/`Running…` corner — then each
/// call still being generated, every line so far (`docs/write-streaming.md`).
/// The one walk the main transcript's tail and an agent's share, so the two
/// pagers show a streaming file alike — each cell an entry pinning its
/// header, except a running `!` command's, whose header is the history's
/// last item: its rows carry that entry on.
fn live_calls_block(
    queue: &VecDeque<ToolCall>,
    drafts: &crate::app::ToolDrafts,
    width: u16,
    paths: &PathDisplay,
) -> Block {
    let mut block = Block::default();
    let mut adopted = drafts.queued();
    for tool in queue {
        let draft = crate::app::previewed_display(&tool.name)
            .then(|| adopted.next())
            .flatten();
        let lines = match draft {
            Some(draft) if matches!(tool.status, ToolStatus::Waiting | ToolStatus::Running) => {
                draft_cell_lines(draft, Some(tool), None, width, paths, true)
            }
            _ => tool_full_lines(tool, width, paths),
        };
        if tool.shell {
            block.continuation(lines);
        } else {
            block.entry(
                lines,
                Some(tool_header_pin(tool, width, paths)),
                EntryKind::Call,
            );
        }
        block.spacer();
    }
    for draft in drafts.previews() {
        block.entry(
            draft_cell_lines(draft, None, None, width, paths, true),
            Some(tool_header_pin(&generating_call(draft), width, paths)),
            EntryKind::Call,
        );
        block.spacer();
    }
    block
}

/// Where the transcript scroll must sit to show `target` in a `viewport`-row
/// window: up to its top when it is above, down just enough when it is below,
/// unmoved when already visible — and its top when it is taller than the
/// window (codex's `scroll_chunk_into_view`).
pub(super) fn scroll_into_view(current: usize, target: &Range<usize>, viewport: usize) -> usize {
    if target.start < current {
        target.start
    } else if target.end > current + viewport {
        target.end.saturating_sub(viewport).min(target.start)
    } else {
        current
    }
}

/// The `tool_scroll` that brings a backtrack preview's `selection` range into a
/// `screen_height`-row pager, given the `current` scroll — or `None` when there
/// is no selection. Pure over the range so the draw loop can pass a cached
/// selection ([`TranscriptCache::selection`]) instead of rebuilding.
#[must_use]
pub fn backtrack_scroll_for(
    selection: Option<Range<usize>>,
    current: usize,
    screen_height: u16,
) -> Option<usize> {
    let range = selection?;
    Some(scroll_into_view(
        current,
        &range,
        tool_view_body_rows(screen_height),
    ))
}

/// The overlay draw's scroll decision while a backtrack preview is active:
/// the `tool_scroll` that brings the highlighted user message into the
/// pager's body window, or `None` with no selection. Convenience over
/// [`backtrack_scroll_for`] that builds the selection itself (the draw loop
/// reuses [`TranscriptCache`]). See `docs/backtrack.md`.
#[must_use]
pub fn backtrack_scroll(app: &App, width: u16, screen_height: u16) -> Option<usize> {
    backtrack_scroll_for(
        transcript_selection(app, width),
        app.tool_scroll,
        screen_height,
    )
}

/// The pager's title row: `/ ` tiled across the width (a `/` on every even
/// column) with the spaced-caps `/ T R A N S C R I P T` overlaid from the left
/// edge, all dim — codex's transcript overlay header — going on to name the
/// agent inside an agent session view ([`pager_title`]).
fn tool_view_header(app: &App, width: u16) -> Line<'static> {
    overlay_header(&pager_title(app, TOOL_VIEW_TITLE), width)
}

/// A pager's title text: the page's spaced caps, then — inside an agent
/// session view — whose page it is, the way the roster names an agent
/// (`explore agent · Fetch the weather`). Nothing else on the page says it,
/// and the lead's page and an agent's look alike — the transcript's as much
/// as the Ctrl+D view's, which is why both title their page through this.
pub(super) fn pager_title(app: &App, title: &str) -> String {
    let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    match app.viewed_agent() {
        Some(run) => format!(
            "{title}{PAGER_AGENT_SEPARATOR}{}{PAGER_AGENT_SUFFIX}\
             {PAGER_AGENT_SEPARATOR}{}",
            flat(&run.agent_type),
            flat(&run.description),
        ),
        None => title.to_string(),
    }
}

/// A full-screen overlay's title row: the slash tiling with the spaced-caps
/// `title` overlaid from the left edge, all dim — shared by the transcript
/// pager, the `/resume` picker and both Ctrl+D pages.
pub(super) fn overlay_header(title: &str, width: u16) -> Line<'static> {
    // Cut by display columns, not characters: the Ctrl+D title can carry an
    // agent's description, whatever the model wrote — CJK included — and a
    // cut at `width` characters is up to twice the row wide.
    let mut text = super::wrap::truncate_cols(&format!("/ {title}"), width as usize);
    // The tiling opens with a blank after the title, so it never glues a `/`
    // onto the title's last character — an agent's description can end on
    // either parity, where every spaced-caps title ends on the same one.
    let start = cols(&text);
    for col in start..width as usize {
        text.push(if (col - start).is_multiple_of(2) {
            ' '
        } else {
            '/'
        });
    }
    Line::from(Span::styled(text, Style::new().fg(tool_dim_color())))
}

/// A pager's bottom rule: a dim `─` separator carrying the scroll position
/// as a right-aligned ` {pct}% ` one dash in from the right edge — 0% at the
/// top, 100% at the bottom (or whenever everything fits) — codex's transcript
/// overlay bottom bar — with a `lead` set into the rule's left end, one dash
/// in: the page's summary, the Ctrl+D view's `5 messages · ≈1.2k tokens`
/// (`docs/context.md`) and the transcript's `9 messages · 14 tool calls`
/// (`docs/transcript-pager.md`). The percentage keeps its place; a lead the
/// rule cannot hold beside it, a dash between them, is left out whole rather
/// than cut.
pub(super) fn labeled_separator(
    width: u16,
    scroll: usize,
    max: usize,
    lead: Option<&str>,
) -> Line<'static> {
    let pct = if max == 0 {
        100
    } else {
        (scroll.min(max) * 100 + max / 2) / max
    };
    rule_with_labels(width, lead, &format!(" {pct}% "))
}

/// A dim full-width `─` rule with `label` embedded right-aligned one dash in
/// from the edge — the bottom bar shared by the transcript pager (its scroll
/// percentage) and the `/resume` picker (its selection count).
pub(super) fn rule_with_label(width: u16, label: &str) -> Line<'static> {
    rule_with_labels(width, None, label)
}

/// [`rule_with_label`] with an optional `lead` label set in from the left
/// edge the way `label` is from the right ([`labeled_separator`]). Both are
/// placed a character a cell, so they are one column per character.
fn rule_with_labels(width: u16, lead: Option<&str>, label: &str) -> Line<'static> {
    let width = width as usize;
    let mut rule = vec!['─'; width];
    let start = width.saturating_sub(cols(label) + 1);
    for (i, ch) in label.chars().enumerate() {
        if let Some(cell) = rule.get_mut(start + i) {
            *cell = ch;
        }
    }
    if let Some(lead) = lead {
        let lead = format!(" {lead} ");
        // A dash before the lead, and at least one between it and `label`.
        if cols(&lead) + 2 <= start {
            for (i, ch) in lead.chars().enumerate() {
                if let Some(cell) = rule.get_mut(1 + i) {
                    *cell = ch;
                }
            }
        }
    }
    Line::from(Span::styled(
        rule.into_iter().collect::<String>(),
        Style::new().fg(tool_dim_color()),
    ))
}

/// Render the full-screen tool-output view — codex's Ctrl+T transcript pager:
/// the slash-tiled title row, then the scrolling conversation transcript
/// (messages + every tool call's full output), windowed by `App::tool_scroll`
/// (clamped so it can't run past the end) with `~` filler on the body rows
/// past its end, then the percentage separator and the dim key-hint rows —
/// with the Ctrl+D view's way-finding over it (`docs/transcript-pager.md`):
/// the cell the window opens inside pinned over its top row
/// (`EntryMap::pinned`) and the page's count set into the bottom rule.
/// Pure — `term.rs` paints this onto the overlay.
pub fn render_tool_view(area: Rect, buf: &mut Buffer, app: &App, page: &TranscriptPage) {
    let body_rows = tool_view_body_rows(area.height);
    let scroll = app
        .tool_scroll
        .min(page.lines.len().saturating_sub(body_rows));
    let visible = page
        .lines
        .iter()
        .skip(scroll)
        .take(body_rows)
        .cloned()
        .collect();
    render_tool_view_window(area, buf, app, page.lines.len(), visible, &page.entries);
}

/// The shared pager chrome and body painter. The compact cache supplies a
/// borrowed viewport; the standalone renderer supplies owned rows — and
/// either hands over the page's entry map, so both pin and count alike.
fn render_tool_view_window<'a>(
    area: Rect,
    buf: &mut Buffer,
    app: &App,
    line_count: usize,
    mut visible: Vec<Line<'a>>,
    entries: &'a EntryMap,
) {
    let [title_area, body_area, sep_area, hints_area] = Layout::vertical([
        Constraint::Length(TOOL_VIEW_TITLE_ROWS),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(TOOL_VIEW_FOOTER_ROWS - 1),
    ])
    .areas(area);

    Paragraph::new(tool_view_header(app, area.width)).render(title_area, buf);

    // The caller builds rows at the full width, which this split preserves.
    let rows = body_area.height as usize;
    let max = line_count.saturating_sub(rows);
    let scroll = app.tool_scroll.min(max);
    // Scrolled inside a cell, its header takes the top row: the command, the
    // agent, the thought the rows under it belong to.
    if let (Some(pin), Some(top)) = (entries.pinned(scroll, rows), visible.first_mut()) {
        *top = pin;
    }
    while visible.len() < rows {
        visible.push(Line::from(TOOL_VIEW_FILL));
    }
    Paragraph::new(visible).render(body_area, buf);

    Paragraph::new(labeled_separator(
        area.width,
        scroll,
        max,
        entries.summary().as_deref(),
    ))
    .render(sep_area, buf);

    let dim = Style::new().fg(tool_dim_color());
    // While a backtrack preview highlights a message, the close-hint row
    // shows the preview's keys instead (codex's highlighted-pager footer —
    // docs/backtrack.md); the scroll keys above keep working either way,
    // but ←/→ step the highlight there, so the row above stops promising
    // the entry step.
    // Outside a preview the row tells the truth about Esc: when it would
    // *begin* the preview (idle with a previous user message — the shared
    // `App::overlay_esc_backtracks`, the very predicate the key arm guards
    // on) the hint says `esc to edit prev` and drops Esc from the quit keys;
    // only when Esc genuinely closes the overlay does the classic
    // `q/esc/ctrl+o to quit` stand.
    let previewing = app.backtrack.selected.is_some();
    let keys = if previewing {
        TOOL_VIEW_HINT_KEYS_PREVIEW
    } else {
        TOOL_VIEW_HINT_KEYS
    };
    let closing = if previewing {
        TOOL_VIEW_HINT_BACKTRACK
    } else if app.overlay_esc_backtracks() {
        TOOL_VIEW_HINT_QUIT_EDIT
    } else {
        TOOL_VIEW_HINT_QUIT
    };
    Paragraph::new(vec![
        Line::from(Span::styled(keys.to_string(), dim)),
        Line::from(Span::styled(closing.to_string(), dim)),
    ])
    .render(hints_area, buf);
}
