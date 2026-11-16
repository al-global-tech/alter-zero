//! Inline-span rendering: one markdown line's `**bold**`, `` `code` ``, links
//! and emphasis turned into styled [`Span`]s, and the word-wrap that keeps those
//! spans intact across a row boundary. See `docs/markdown.md`.

use std::borrow::Cow;

use crate::links;

use super::theme::*;
use super::wrap::cols;
use super::*;

/// Flatten a parsed inline tree ([`markdown::parse_inline`]) into styled text
/// segments under `base`. Emphasis adds a modifier, `code` a colour, a link
/// its label ([`link_segments`]), an image its alt text. Nesting composes
/// styles. URLs — a `[text](url)` target and every bare `http(s)://…` in
/// plain text — additionally carry the link **carrier** ([`links::linked`]),
/// so each wrapped fragment of a URL still opens the whole target at the
/// paint boundary (`docs/links.md`). Code URLs carry targets too, without
/// changing their literal text or code styling.
pub(super) fn inline_spans(nodes: &[markdown::Inline], base: Style) -> Vec<(String, Style)> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            markdown::Inline::Text(t) => autolink_text(t, base, &mut out),
            markdown::Inline::Bold(inner) => {
                out.extend(inline_spans(inner, base.add_modifier(Modifier::BOLD)));
            }
            markdown::Inline::Italic(inner) => {
                out.extend(inline_spans(inner, base.add_modifier(Modifier::ITALIC)));
            }
            markdown::Inline::Strike(inner) => {
                out.extend(inline_spans(
                    inner,
                    base.add_modifier(Modifier::CROSSED_OUT),
                ));
            }
            markdown::Inline::Code(c) => {
                out.extend(linkify_code_segments(vec![(
                    c.clone(),
                    base.fg(inline_code_color()),
                )]));
            }
            markdown::Inline::Link { text, url } => link_segments(text, url, base, &mut out),
            markdown::Inline::Image { alt } => out.push((alt.clone(), base)),
            markdown::Inline::Url { text, target } => {
                // An autolink shows its bare URL (the `<>` dropped) in the
                // link dress, carrying its target like a bare URL in prose.
                out.push((
                    text.clone(),
                    links::linked(base.patch(link_dress()), target),
                ));
            }
        }
    }
    out
}

/// The link dress: the link colour, underlined — what a bare URL, a written
/// out target and a label standing for its target all wear.
fn link_dress() -> Style {
    Style::new()
        .fg(link_url_color())
        .add_modifier(Modifier::UNDERLINED)
}

/// Append a markdown link's segments under `base` (`docs/links.md` *A link
/// shows its label*). Where the label can stand for its target — it already
/// reads as the target, or the target is a web address a click opens and
/// the session shows labels alone ([`links::LinkDisplay::Label`]) — the
/// label is shown alone, the link dress patched over its own style (its
/// emphasis kept). Otherwise the label keeps its own dress and the target is
/// written out after it as ` (url)`, the parens prose. Every piece naming
/// the link carries its target ([`links::linked`]). A label with nothing to
/// read shows the target in its place; a link with no target is its label.
fn link_segments(
    label: &[markdown::Inline],
    url: &str,
    base: Style,
    out: &mut Vec<(String, Style)>,
) {
    let segments = inline_spans(label, base);
    if url.is_empty() {
        out.extend(segments);
        return;
    }
    let form = {
        let shown = label_text(&segments);
        let shown = shown.trim();
        if cols(shown) == 0 {
            LinkForm::Target
        } else if label_stands_for(shown, url, links::link_display()) {
            LinkForm::Label
        } else {
            LinkForm::Spelled
        }
    };
    // The target interned once for every piece that carries it.
    let carrier = links::linked(Style::new(), url).underline_color;
    let carry = |style: Style| carrier.map_or(style, |id| style.underline_color(id));
    let target = || (url.to_string(), carry(base.patch(link_dress())));
    match form {
        LinkForm::Target => out.push(target()),
        LinkForm::Label => out.extend(
            segments
                .into_iter()
                .map(|(text, style)| (text, carry(style.patch(link_dress())))),
        ),
        LinkForm::Spelled => {
            out.extend(
                segments
                    .into_iter()
                    .map(|(text, style)| (text, carry(style))),
            );
            out.push((" (".to_string(), base));
            out.push(target());
            out.push((")".to_string(), base));
        }
    }
}

/// What a markdown link shows ([`link_segments`]).
enum LinkForm {
    /// The target alone — the label has nothing to read.
    Target,
    /// The label alone, standing for the target.
    Label,
    /// The label, then the target written out.
    Spelled,
}

/// A label's text — borrowed when it is one piece, the common case.
fn label_text(segments: &[(String, Style)]) -> Cow<'_, str> {
    match segments {
        [(text, _)] => Cow::Borrowed(text),
        _ => Cow::Owned(segments.iter().map(|(text, _)| text.as_str()).collect()),
    }
}

/// Whether a link's `label` can be shown alone for `url`: it already reads
/// as that address, or — under [`links::LinkDisplay::Label`] — the target is
/// a web address a hyperlink carries ([`links::fits_hyperlink`]) and the
/// label names no *other* address, which would read as one place while the
/// click opened another.
fn label_stands_for(label: &str, url: &str, display: links::LinkDisplay) -> bool {
    reads_as(label, url)
        || (display == links::LinkDisplay::Label
            && links::fits_hyperlink(url)
            && links::find_urls(label)
                .into_iter()
                .all(|named| reads_as(&label[named], url)))
}

/// Whether `label` already reads as the address `url` — `url` itself, or it
/// without its `mailto:`/`https://`/`http://` scheme, a trailing `/` and
/// ASCII case aside — so writing the target out after it would say it twice.
fn reads_as(label: &str, url: &str) -> bool {
    let label = label.trim_end_matches('/');
    let url = url.trim_end_matches('/');
    let bare = ["mailto:", "https://", "http://"]
        .iter()
        .find_map(|scheme| {
            url.get(..scheme.len())
                .filter(|head| head.eq_ignore_ascii_case(scheme))
                .map(|_| &url[scheme.len()..])
        });
    label.eq_ignore_ascii_case(url) || bare.is_some_and(|bare| label.eq_ignore_ascii_case(bare))
}

/// Append a plain-text node's segments under `base`, autolinking bare URLs
/// (`docs/links.md`): each detected URL takes the markdown-target dress —
/// [`link_url_color`] + underline, a URL is a URL — plus the carrier that
/// keeps every wrapped fragment opening the whole target; the prose around it
/// is untouched.
fn autolink_text(text: &str, base: Style, out: &mut Vec<(String, Style)>) {
    let mut at = 0;
    for range in links::find_urls(text) {
        if range.start > at {
            out.push((text[at..range.start].to_string(), base));
        }
        let url = &text[range.clone()];
        out.push((
            url.to_string(),
            links::linked(base.patch(link_dress()), url),
        ));
        at = range.end;
    }
    if at < text.len() {
        out.push((text[at..].to_string(), base));
    }
}

/// Mark literal code URLs, respecting quote boundaries and preserving trailing
/// punctuation when the literal itself establishes the URL's extent.
pub(super) fn linkify_code_segments(segments: Vec<(String, Style)>) -> Vec<(String, Style)> {
    linkify_with(segments, links::find_code_urls)
}

/// Intersect source URL ranges with **unwrapped**, already-styled runs without
/// changing their bytes or dress, independent of the detector's prose/code
/// boundary rules. Detection sees the whole line, not individual
/// syntax-highlighted segments: a highlighter can split a URL at `://`,
/// punctuation, or query parameters. Every intersecting piece carries the full
/// target before a wrapper breaks it into display rows. Segments must belong to
/// one source line; separate lines are never joined.
fn linkify_with(
    segments: Vec<(String, Style)>,
    detect: fn(&str) -> Vec<std::ops::Range<usize>>,
) -> Vec<(String, Style)> {
    let text: String = segments.iter().map(|(text, _)| text.as_str()).collect();
    let ranges = detect(&text);
    if ranges.is_empty() {
        return segments;
    }
    let mut ranges = ranges.into_iter().peekable();
    let mut out = Vec::with_capacity(segments.len());
    let mut offset = 0;
    for (content, style) in segments {
        if content.is_empty() {
            out.push((content, style));
            continue;
        }
        let end = offset + content.len();
        let mut at = offset;
        while let Some(range) = ranges.peek() {
            if range.start >= end {
                break;
            }
            let start = range.start.max(at);
            if at < start {
                out.push((text[at..start].to_string(), style));
            }
            let stop = range.end.min(end);
            out.push((
                text[start..stop].to_string(),
                links::linked(style, &text[range.clone()]),
            ));
            at = stop;
            if range.end <= end {
                ranges.next();
            } else {
                break;
            }
        }
        if at < end {
            out.push((text[at..end].to_string(), style));
        }
        offset = end;
    }
    out
}

/// Word-wrap styled inline `segments` to `width` columns, preserving each run's
/// style across wraps — the span-aware counterpart of [`wrap_text`]. Words (runs
/// of non-whitespace, which may span several styled pieces, e.g. `un**bold**`)
/// stay intact where they fit; a word wider than `width` hard-breaks on grapheme
/// boundaries; whitespace collapses to single plain spaces between words — a
/// link's own spaces keeping the link's style, so a label of several words
/// stays one run ([`separator_style`]). An empty line yields one empty row
/// (matching [`wrap_text`]).
pub(super) fn wrap_inline(segments: &[(String, Style)], width: u16) -> Vec<Vec<Span<'static>>> {
    wrap_inline_hanging(segments, width, width)
}

/// [`wrap_inline`] with a **hanging indent**: the first row is wrapped to
/// `first` columns — the room left beside a lead the caller prints on that row
/// (a tool header's `● {name}`) — and every continuation row to `rest`, the
/// room left beside the indent they are printed at. Equal widths are exactly
/// [`wrap_inline`]. See [`tool_header_lines`](super::tool::tool_header_lines).
pub(super) fn wrap_inline_hanging(
    segments: &[(String, Style)],
    first: u16,
    rest: u16,
) -> Vec<Vec<Span<'static>>> {
    // A link's own spaces stay in it (`separator_style`). Only a marked piece
    // with whitespace in it — a label of several words — can have any, so
    // every other line, link-free text and a bare URL alike, skips noting
    // the gaps altogether.
    let mut gaps = Vec::new();
    let spaced_link = segments
        .iter()
        .any(|(text, style)| style.underline_color.is_some() && text.contains(char::is_whitespace));
    let words = tokenize(segments, spaced_link.then_some(&mut gaps));
    let space = |i: usize, row: &[(String, Style)], word: &[(String, Style)]| match gaps.get(i) {
        Some(gap) if gap.underline_color.is_some() => separator_style(*gap, row, word),
        _ => Style::default(),
    };
    let to_spans = |rows: Vec<Vec<(String, Style)>>| -> Vec<Vec<Span<'static>>> {
        rows.into_iter()
            .map(|r| r.into_iter().map(|(t, s)| Span::styled(t, s)).collect())
            .collect()
    };
    if first == 0 || rest == 0 {
        // No wrapping: one row, words rejoined by single spaces.
        let mut row: Vec<(String, Style)> = Vec::new();
        for (i, word) in words.iter().enumerate() {
            if i > 0 {
                let space = space(i, &row, word);
                push_piece(&mut row, " ", space);
            }
            for (t, s) in word {
                push_piece(&mut row, t, *s);
            }
        }
        return to_spans(vec![row]);
    }
    let (first, rest) = (first as usize, rest as usize);
    let mut rows: Vec<Vec<(String, Style)>> = Vec::new();
    let mut row: Vec<(String, Style)> = Vec::new();
    let mut row_w = 0usize;
    for (i, word) in words.iter().enumerate() {
        // The row being filled is the first one until one has been pushed.
        let width = if rows.is_empty() { first } else { rest };
        let ww: usize = word.iter().map(|(t, _)| cols(t)).sum();
        if ww > width {
            // A word too wide for any line: hard-break it grapheme by grapheme.
            if row_w > 0 {
                rows.push(std::mem::take(&mut row));
                row_w = 0;
            }
            for (t, s) in word {
                for g in t.graphemes(true) {
                    let gw = cols(g);
                    // Re-read the budget per grapheme: the break may have just
                    // left the (possibly narrower) first row.
                    let width = if rows.is_empty() { first } else { rest };
                    if row_w > 0 && row_w + gw > width {
                        rows.push(std::mem::take(&mut row));
                        row_w = 0;
                    }
                    push_piece(&mut row, g, *s);
                    row_w += gw;
                }
            }
            continue;
        }
        let needed = if row_w == 0 { ww } else { row_w + 1 + ww };
        if needed > width {
            rows.push(std::mem::take(&mut row));
            row_w = 0;
        } else if row_w > 0 {
            let space = space(i, &row, word);
            push_piece(&mut row, " ", space);
            row_w += 1;
        }
        for (t, s) in word {
            push_piece(&mut row, t, *s);
        }
        row_w += ww;
    }
    if !row.is_empty() || rows.is_empty() {
        rows.push(row);
    }
    to_spans(rows)
}

/// Split styled `segments` into words — each a run of non-whitespace pieces
/// (`Vec<(text, style)>`) that may cross piece/style boundaries — dropping the
/// whitespace between them ([`wrap_inline`] re-inserts single spaces).
pub(super) fn tokenize_words(segments: &[(String, Style)]) -> Vec<Vec<(String, Style)>> {
    tokenize(segments, None)
}

/// [`tokenize_words`], and — when `gaps` is given — each word's gap pushed
/// onto it in step: the style of the whitespace before the word (its last
/// character's; the default before the first word), which
/// [`separator_style`] reads to keep a link's own spaces in it.
fn tokenize(
    segments: &[(String, Style)],
    mut gaps: Option<&mut Vec<Style>>,
) -> Vec<Vec<(String, Style)>> {
    let mut words: Vec<Vec<(String, Style)>> = Vec::new();
    let mut word: Vec<(String, Style)> = Vec::new();
    let mut piece = String::new();
    let mut piece_style = Style::default();
    let mut gap = Style::default();
    for (text, style) in segments {
        for ch in text.chars() {
            if ch.is_whitespace() {
                if !piece.is_empty() {
                    word.push((std::mem::take(&mut piece), piece_style));
                }
                if !word.is_empty() {
                    if let Some(gaps) = gaps.as_deref_mut() {
                        gaps.push(gap);
                    }
                    words.push(std::mem::take(&mut word));
                }
                gap = *style;
            } else {
                if !piece.is_empty() && *style != piece_style {
                    word.push((std::mem::take(&mut piece), piece_style));
                }
                piece_style = *style;
                piece.push(ch);
            }
        }
    }
    if !piece.is_empty() {
        word.push((piece, piece_style));
    }
    if !word.is_empty() {
        if let Some(gaps) = gaps {
            gaps.push(gap);
        }
        words.push(word);
    }
    words
}

/// The style of the single space [`wrap_inline`] puts between the last word
/// on `row` and `word`: the plain default — unless the whitespace there was
/// a link's own and both words carry that same link, a label's words, whose
/// space then keeps the link's dress and target so the label underlines,
/// hovers and opens as one run (`docs/links.md`).
fn separator_style(gap: Style, row: &[(String, Style)], word: &[(String, Style)]) -> Style {
    let Some(id) = gap.underline_color.and_then(links::carrier_id) else {
        return Style::default();
    };
    let carries = |piece: Option<&(String, Style)>| {
        piece
            .and_then(|(_, style)| style.underline_color)
            .and_then(links::carrier_id)
            == Some(id)
    };
    if carries(row.last()) && carries(word.first()) {
        gap
    } else {
        Style::default()
    }
}

/// Append `text` to a row of styled pieces, coalescing with the last piece when
/// the style matches so a run of same-styled graphemes stays one span.
fn push_piece(row: &mut Vec<(String, Style)>, text: &str, style: Style) {
    if let Some((last_text, last_style)) = row.last_mut()
        && *last_style == style
    {
        last_text.push_str(text);
        return;
    }
    row.push((text.to_string(), style));
}
