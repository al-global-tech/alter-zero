//! Inline-span link marking (`docs/links.md`): bare URLs and markdown links
//! carry their full target through the wrap, so a hard-broken URL's every
//! fragment still opens whole.

use super::*;
use crate::links::{LinkDisplay, style_link, with_link_display};
use crate::markdown::parse_inline;
use crate::ui::inline::{inline_spans, wrap_inline};
use crate::ui::theme::{inline_code_color, link_url_color};

/// The `(text, target)` pairs of the segments that carry a link.
fn linked_segments(segments: &[(String, Style)]) -> Vec<(String, String)> {
    segments
        .iter()
        .filter_map(|(t, s)| style_link(s).map(|url| (t.clone(), url.to_string())))
        .collect()
}

/// The segments' text, joined — what a row would read before the wrap.
fn joined(segments: &[(String, Style)]) -> String {
    segments.iter().map(|(t, _)| t.as_str()).collect()
}

/// Whether `style` wears the link dress: the link colour, underlined.
fn wears_link_dress(style: &Style) -> bool {
    style.fg == Some(link_url_color()) && style.add_modifier.contains(Modifier::UNDERLINED)
}

/// `source`'s segments under the [`LinkDisplay::Spelled`] display — a
/// terminal that may not open hyperlinks, and the plain-text export.
fn spelled(source: &str, base: Style) -> Vec<(String, Style)> {
    with_link_display(LinkDisplay::Spelled, || {
        inline_spans(&parse_inline(source), base)
    })
}

#[test]
fn a_bare_url_is_marked_with_its_full_target() {
    let segs = inline_spans(
        &parse_inline("the credit lives at https://github.com/linuztx. That is"),
        Style::default(),
    );
    assert_eq!(
        linked_segments(&segs),
        vec![(
            "https://github.com/linuztx".to_string(),
            "https://github.com/linuztx".to_string()
        )],
        "exactly the URL text carries the link: {segs:?}"
    );
    // The URL takes the link dress (a URL is a URL); the prose around it is
    // untouched, and the visible text is byte-identical to before.
    let url_style = segs
        .iter()
        .find(|(t, _)| t == "https://github.com/linuztx")
        .map(|(_, s)| *s)
        .expect("the URL segment");
    assert_eq!(url_style.fg, Some(link_url_color()));
    assert!(url_style.add_modifier.contains(Modifier::UNDERLINED));
    let joined: String = segs.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(
        joined,
        "the credit lives at https://github.com/linuztx. That is"
    );
}

#[test]
fn a_web_link_shows_only_its_label_in_the_link_dress() {
    // The reported render: `Source: [FIDE](https://www.fide.com/…)` read
    // `Source: FIDE (https://www.fide.com/…)`, and the address wrapped onto a
    // row of its own under a label that already opened it. In a terminal
    // that opens hyperlinks the label alone is the link: it wears the link
    // dress and carries the whole target, so a click on it opens the page.
    let url = "https://www.fide.com/geneva-to-host-fide-world-championship-match-2026/";
    let segs = inline_spans(
        &parse_inline(&format!("Source: [FIDE]({url}) today")),
        Style::default(),
    );
    assert_eq!(joined(&segs), "Source: FIDE today", "no address on the row");
    assert_eq!(
        linked_segments(&segs),
        vec![("FIDE".to_string(), url.to_string())],
        "exactly the label carries the target: {segs:?}"
    );
    for (text, style) in &segs {
        if text == "FIDE" {
            assert!(wears_link_dress(style), "the label is the link: {style:?}");
        } else {
            assert_eq!(*style, Style::default(), "prose untouched: {text:?}");
        }
    }
}

#[test]
fn a_link_label_keeps_its_emphasis_under_the_link_dress() {
    let url = "https://x.com/n";
    let segs = inline_spans(
        &parse_inline(&format!("[**bold** *it* `code` plain]({url})")),
        Style::default(),
    );
    assert_eq!(joined(&segs), "bold it code plain");
    for (text, style) in &segs {
        assert!(wears_link_dress(style), "{text:?}: {style:?}");
        assert_eq!(style_link(style).as_deref(), Some(url), "{text:?}");
    }
    let style_of = |word: &str| {
        segs.iter()
            .find(|(t, _)| t == word)
            .map(|(_, s)| *s)
            .unwrap_or_else(|| panic!("{word:?} in {segs:?}"))
    };
    assert!(style_of("bold").add_modifier.contains(Modifier::BOLD));
    assert!(style_of("it").add_modifier.contains(Modifier::ITALIC));
    // A code span in a label reads as the link it is, not as code.
    assert_ne!(style_of("code").fg, Some(inline_code_color()));
}

#[test]
fn a_spelled_link_writes_its_target_after_the_label() {
    // Where a hyperlink may not open — hyperlinks off, a multiplexer, a
    // terminal not known to open one — and in the plain-text export, the
    // target stays on the row: the label keeps its own dress, both carry
    // the target.
    let segs = spelled("see [docs](https://x.com/d) ok", Style::default());
    let linked = linked_segments(&segs);
    assert!(
        linked.contains(&("docs".to_string(), "https://x.com/d".to_string())),
        "the link text is clickable: {linked:?}"
    );
    assert!(
        linked.contains(&("https://x.com/d".to_string(), "https://x.com/d".to_string())),
        "the shown URL is clickable: {linked:?}"
    );
    assert_eq!(joined(&segs), "see docs (https://x.com/d) ok");
    let (_, label) = segs.iter().find(|(t, _)| t == "docs").expect("the label");
    assert!(!wears_link_dress(label), "the label keeps its own dress");
    // The decoration parens stay prose — only the URL inside them links.
    for (text, style) in &segs {
        if text == " (" || text == ")" {
            assert_eq!(style_link(style), None, "parens are not a link: {text:?}");
        }
    }
}

#[test]
fn a_link_to_anything_but_a_web_address_keeps_its_target_written_out() {
    // A relative path, an in-page anchor, a mail address: a click on the
    // label may open nothing at all, so the target stays readable.
    for (source, shown) in [
        ("[the guide](docs/guide.md)", "the guide (docs/guide.md)"),
        ("[top](#top)", "top (#top)"),
        ("[write](mailto:me@x.test)", "write (mailto:me@x.test)"),
        ("[f](file:///tmp/f.txt)", "f (file:///tmp/f.txt)"),
    ] {
        let segs = inline_spans(&parse_inline(source), Style::default());
        assert_eq!(joined(&segs), shown, "{source}");
    }
}

#[test]
fn a_label_naming_another_address_keeps_the_real_target_written_out() {
    // A label that is itself an address must not stand in for a different
    // one: the row would read one address while the click opened another.
    let segs = inline_spans(
        &parse_inline("[https://bank.example/login](https://evil.example/login)"),
        Style::default(),
    );
    assert_eq!(
        joined(&segs),
        "https://bank.example/login (https://evil.example/login)"
    );
    let segs = inline_spans(
        &parse_inline("[see `https://a.example` docs](https://b.example/d)"),
        Style::default(),
    );
    assert_eq!(
        joined(&segs),
        "see https://a.example docs (https://b.example/d)"
    );
}

#[test]
fn a_label_that_reads_as_its_target_is_shown_once() {
    // `[x](x)` wrote the same address twice. Shown once — in the link
    // dress, carrying the target — whichever display the session uses.
    for display in [LinkDisplay::Label, LinkDisplay::Spelled] {
        for (source, shown, target) in [
            (
                "[https://x.com/a](https://x.com/a)",
                "https://x.com/a",
                "https://x.com/a",
            ),
            ("[x.com/a](https://x.com/a/)", "x.com/a", "https://x.com/a/"),
            ("[AGENTS.md](AGENTS.md)", "AGENTS.md", "AGENTS.md"),
            ("[`AGENTS.md`](AGENTS.md)", "AGENTS.md", "AGENTS.md"),
            (
                "[me@x.test](mailto:me@x.test)",
                "me@x.test",
                "mailto:me@x.test",
            ),
        ] {
            let segs = with_link_display(display, || {
                inline_spans(&parse_inline(source), Style::default())
            });
            assert_eq!(joined(&segs), shown, "{source} ({display:?})");
            for (text, style) in &segs {
                assert!(wears_link_dress(style), "{source}: {text:?}");
                assert_eq!(style_link(style).as_deref(), Some(target), "{source}");
            }
        }
    }
}

#[test]
fn a_link_with_no_label_shows_its_target() {
    for display in [LinkDisplay::Label, LinkDisplay::Spelled] {
        for source in [
            "see [](https://x.com/e) ok",
            "see [ ](https://x.com/e) ok",
            "see [\u{200d}](https://x.com/e) ok",
        ] {
            let segs = with_link_display(display, || {
                wrap_inline(&inline_spans(&parse_inline(source), Style::default()), 80)
            });
            let row: String = segs[0].iter().map(|s| s.content.as_ref()).collect();
            assert_eq!(row, "see https://x.com/e ok", "{source:?} ({display:?})");
            let linked: Vec<_> = segs[0]
                .iter()
                .filter(|s| style_link(&s.style).is_some())
                .collect();
            assert_eq!(linked.len(), 1, "{linked:?}");
            assert_eq!(linked[0].content, "https://x.com/e");
            assert!(wears_link_dress(&linked[0].style));
        }
    }
}

#[test]
fn a_link_with_no_target_is_its_label() {
    let segs = inline_spans(&parse_inline("see [this]() now"), Style::default());
    assert_eq!(joined(&segs), "see this now");
    assert!(
        linked_segments(&segs).is_empty(),
        "nothing to open: {segs:?}"
    );
}

#[test]
fn a_target_too_long_for_a_hyperlink_stays_written_out() {
    // A terminal drops a hyperlink whose URI is past its limit, and then a
    // label alone would open nothing: the target stays on the row.
    let url = format!(
        "https://x.com/{}",
        "a".repeat(crate::links::HYPERLINK_URI_MAX)
    );
    let segs = inline_spans(&parse_inline(&format!("[docs]({url})")), Style::default());
    assert_eq!(joined(&segs), format!("docs ({url})"));
}

#[test]
fn a_multi_word_label_wraps_as_one_link() {
    // The spaces between a label's words are the link's too: one
    // underline, one hyperlink run, not a link per word.
    let url = "https://www.reuters.com/sports/chess/";
    let segs = inline_spans(
        &parse_inline(&format!("see [Reuters chess coverage]({url}) today")),
        Style::default(),
    );
    let rows = wrap_inline(&segs, 80);
    assert_eq!(rows.len(), 1);
    let row: String = rows[0].iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(row, "see Reuters chess coverage today");
    let linked: Vec<_> = rows[0]
        .iter()
        .filter(|s| style_link(&s.style).is_some())
        .collect();
    assert_eq!(linked.len(), 1, "one run: {:?}", rows[0]);
    assert_eq!(linked[0].content, "Reuters chess coverage");
    assert!(wears_link_dress(&linked[0].style));
    // The spaces around the link stay prose.
    for span in &rows[0] {
        if style_link(&span.style).is_none() {
            assert_eq!(span.style, Style::default(), "{span:?}");
        }
    }
    // Wrapped, each row's part of the label is one run carrying the whole
    // target, and the wrap itself is what it was: the row break eats the
    // space, nothing else moves.
    let rows = wrap_inline(&segs, 20);
    let texts: Vec<String> = rows
        .iter()
        .map(|row| row.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert_eq!(texts, ["see Reuters chess", "coverage today"]);
    for row in &rows {
        let runs: Vec<_> = row
            .iter()
            .filter(|s| style_link(&s.style).is_some())
            .collect();
        assert_eq!(runs.len(), 1, "{row:?}");
        assert_eq!(style_link(&runs[0].style).as_deref(), Some(url));
    }
}

#[test]
fn nested_emphasis_inside_a_link_text_keeps_the_target() {
    let segs = inline_spans(
        &parse_inline("[**bold** docs](https://x.com/n)"),
        Style::default(),
    );
    let bold = segs
        .iter()
        .find(|(t, _)| t == "bold")
        .expect("the bold text segment");
    assert!(bold.1.add_modifier.contains(Modifier::BOLD), "style kept");
    assert_eq!(
        style_link(&bold.1).as_deref(),
        Some("https://x.com/n"),
        "the nested text still carries the target"
    );
}

#[test]
fn code_spans_link_urls_without_changing_their_text_or_style() {
    let base = Style::new().add_modifier(Modifier::BOLD);
    let code =
        "curl  \"https://one.example.test/?token=0123456789abcdef\" https://two.example.test/path";
    let segs = inline_spans(&parse_inline(&format!("`{code}`")), base);
    assert_eq!(
        linked_segments(&segs),
        vec![
            (
                "https://one.example.test/?token=0123456789abcdef".into(),
                "https://one.example.test/?token=0123456789abcdef".into(),
            ),
            (
                "https://two.example.test/path".into(),
                "https://two.example.test/path".into(),
            ),
        ],
        "code URLs need explicit targets too: {segs:?}"
    );
    let joined: String = segs.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(joined, code, "link marking must preserve code verbatim");
    for (text, mut style) in segs {
        style.underline_color = None; // Strip only the invisible carrier.
        assert_eq!(
            style,
            base.fg(crate::ui::theme::inline_code_color()),
            "code keeps its dress, including around a URL: {text:?}"
        );
    }
}

#[test]
fn an_inline_code_url_preserves_its_literal_trailing_punctuation() {
    for suffix in ["!", "?", ".", ",", ";", ":", "'", ")", "]", "}"] {
        let url = format!("https://example.test/?token=abc{suffix}");
        let segs = inline_spans(&parse_inline(&format!("`{url}`")), Style::default());
        assert_eq!(linked_segments(&segs), vec![(url.clone(), url)]);
    }
    let prose = inline_spans(
        &parse_inline("see https://example.test/?token=abc!"),
        Style::default(),
    );
    assert_eq!(
        linked_segments(&prose),
        vec![(
            "https://example.test/?token=abc".into(),
            "https://example.test/?token=abc".into()
        )],
        "prose punctuation trimming remains unchanged"
    );
}

#[test]
fn a_bare_url_inside_emphasis_is_still_marked() {
    let segs = inline_spans(
        &parse_inline("**see https://x.com/e now**"),
        Style::default(),
    );
    let linked = linked_segments(&segs);
    assert_eq!(
        linked,
        vec![("https://x.com/e".to_string(), "https://x.com/e".to_string())],
        "autolinking recurses through emphasis: {segs:?}"
    );
}

#[test]
fn wrap_keeps_the_target_on_every_fragment_of_a_hard_broken_url() {
    // The reported bug: a URL wider than the row hard-breaks, and the
    // terminal's own per-row detection then opened only the first fragment.
    // Every wrapped fragment must carry the FULL target.
    let url = "https://github.com/linuztx";
    let segs = inline_spans(
        &parse_inline("created by linuztx at https://github.com/linuztx today"),
        Style::default(),
    );
    let rows = wrap_inline(&segs, 12); // far narrower than the URL
    let fragments: Vec<(String, String)> = rows
        .iter()
        .flat_map(|row| row.iter())
        .filter_map(|span| {
            style_link(&span.style).map(|u| (span.content.to_string(), u.to_string()))
        })
        .collect();
    assert!(
        fragments.len() >= 2,
        "the URL hard-breaks across rows at width 12: {rows:?}"
    );
    for (_, target) in &fragments {
        assert_eq!(target, url, "every fragment opens the whole URL");
    }
    let rejoined: String = fragments.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(rejoined, url, "the fragments are exactly the URL's text");
}

#[test]
fn a_markdown_targets_decoration_parens_stay_prose() {
    // The reported bug (`docs/links.md` *The decoration parens*): the ` (`
    // and `)` framing the shown target wore the link's own colour and
    // underline, so the eye read the brackets as part of the link — while a
    // click, which only the *marked* run carries, opened the URL without
    // them. They are decoration the renderer adds, not link text: prose
    // dress, no carrier. A bare URL in prose parens — `(https://x.com/y)` —
    // already read that way, so this is also what makes the two agree.
    let base = Style::new().fg(crate::ui::theme::ai_color());
    let segs = spelled("see [docs](https://x.com/d) ok", base);
    assert_eq!(
        joined(&segs),
        "see docs (https://x.com/d) ok",
        "text unchanged"
    );
    for (text, style) in &segs {
        if text.contains(['(', ')']) {
            assert_eq!(*style, base, "the parens keep the prose dress: {text:?}");
            assert_eq!(style_link(style), None, "and carry no target: {text:?}");
        }
    }
    // The target between them still wears the link dress and the carrier.
    let (_, url_style) = segs
        .iter()
        .find(|(t, _)| t == "https://x.com/d")
        .expect("the shown URL segment");
    assert_eq!(url_style.fg, Some(link_url_color()));
    assert!(url_style.add_modifier.contains(Modifier::UNDERLINED));
    assert_eq!(style_link(url_style).as_deref(), Some("https://x.com/d"));
    // And the wrap can't smuggle the dress back in at any width: a row's
    // spans are re-coalesced per style, so a paren that kept the link
    // colour would come back as its own underlined span.
    for width in [5, 12, 80] {
        for span in wrap_inline(&segs, width).iter().flatten() {
            if span.content.contains(['(', ')']) {
                assert_eq!(span.style, base, "wrapped at {width}: {span:?}");
                assert_eq!(style_link(&span.style), None, "wrapped at {width}");
            }
        }
    }
}

#[test]
fn literal_url_marking_handles_every_style_boundary_and_multiple_urls() {
    let first = Style::new().add_modifier(Modifier::BOLD);
    let second = Style::new().add_modifier(Modifier::ITALIC);
    let text =
        "λ ['https://one.example.test/a_(b)!','https://two.example.test/日本?q=one&two=2?'] end";
    let urls = [
        "https://one.example.test/a_(b)!",
        "https://two.example.test/日本?q=one&two=2?",
    ];
    // Include splits at both ends, at the scheme/body boundary, and within
    // each target. Empty highlighter spans must not create phantom links.
    for split in (0..=text.len()).filter(|&i| text.is_char_boundary(i)) {
        let segments = vec![
            (text[..split].to_string(), first),
            (String::new(), second),
            (text[split..].to_string(), second),
        ];
        let actual = crate::ui::inline::linkify_code_segments(segments);
        assert_eq!(
            actual.iter().map(|(s, _)| s.as_str()).collect::<String>(),
            text,
            "literal bytes survive at {split}"
        );
        let marked = linked_segments(&actual);
        assert!(
            marked
                .iter()
                .all(|(s, u)| !s.is_empty() && urls.contains(&u.as_str()))
        );
        for url in urls {
            let linked: String = marked
                .iter()
                .filter(|(_, target)| target == url)
                .map(|(s, _)| s.as_str())
                .collect();
            assert_eq!(linked, url, "full target survives at {split}");
        }
    }
}

#[test]
fn literal_url_marking_leaves_non_url_segments_unchanged() {
    let segments = vec![
        ("let x = ".into(), Style::new().add_modifier(Modifier::BOLD)),
        ("42;  // plain code".into(), Style::default()),
        (String::new(), Style::default()),
    ];
    assert_eq!(
        crate::ui::inline::linkify_code_segments(segments.clone()),
        segments
    );
}

#[test]
fn literal_url_marking_crosses_syntax_styles_and_preserves_unicode_and_spacing() {
    let first = Style::new().add_modifier(Modifier::BOLD);
    let second = Style::new().add_modifier(Modifier::ITALIC);
    let segments = vec![
        ("λ  \"htt".to_string(), first),
        ("ps://example.test/日本?q=one".to_string(), second),
        ("&two=2\"  end".to_string(), first),
    ];
    let actual = crate::ui::inline::linkify_code_segments(segments.clone());
    assert_eq!(
        linked_segments(&actual)
            .iter()
            .map(|(s, _)| s.as_str())
            .collect::<String>(),
        "https://example.test/日本?q=one&two=2"
    );
    for (_, target) in linked_segments(&actual) {
        assert_eq!(target, "https://example.test/日本?q=one&two=2");
    }
    let characters = |segments: Vec<(String, Style)>| {
        segments
            .into_iter()
            .flat_map(|(text, mut style)| {
                style.underline_color = None;
                text.chars().map(|c| (c, style)).collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(characters(actual), characters(segments));
}
