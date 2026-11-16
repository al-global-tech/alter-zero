//! Inline-span link marking (`docs/links.md`): bare URLs and markdown links
//! carry their full target through the wrap, so a hard-broken URL's every
//! fragment still opens whole.

use super::*;
use crate::links::{LinkTargets, style_link, with_link_targets};
use crate::markdown::parse_inline;
use crate::ui::inline::{inline_spans, wrap_inline};
use crate::ui::theme::link_url_color;

/// The `(text, target)` pairs of the segments that carry a link.
fn linked_segments(segments: &[(String, Style)]) -> Vec<(String, String)> {
    segments
        .iter()
        .filter_map(|(t, s)| style_link(s).map(|url| (t.clone(), url.to_string())))
        .collect()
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

/// The visible text of `segments`, joined.
fn joined(segments: &[(String, Style)]) -> String {
    segments.iter().map(|(t, _)| t.as_str()).collect()
}

/// Whether `style` wears the link dress: the link colour, underlined.
fn dressed(style: &Style) -> bool {
    style.fg == Some(link_url_color()) && style.add_modifier.contains(Modifier::UNDERLINED)
}

#[test]
fn a_web_link_shows_only_its_label_dressed_as_the_link() {
    // The reported render: `Source: [FIDE](https://www.fide.com/…)` used to
    // read `Source: FIDE (https://www.fide.com/…)`, the URL spelled out
    // beside a label that already opened it. On a terminal that opens links
    // the label alone is the link — highlighted in the link dress, carrying
    // the whole URL — and the URL never reaches the text (`docs/links.md`
    // *Labels*).
    let url = "https://www.fide.com/geneva-to-host-fide-world-championship-match-2026/";
    let base = Style::new().fg(crate::ui::theme::ai_color());
    let segs = inline_spans(&parse_inline(&format!("Source: [FIDE]({url})")), base);
    assert_eq!(joined(&segs), "Source: FIDE");
    assert_eq!(
        linked_segments(&segs),
        vec![("FIDE".to_string(), url.to_string())],
        "exactly the label opens the URL: {segs:?}"
    );
    let (_, label) = segs.iter().find(|(t, _)| t == "FIDE").expect("the label");
    assert!(dressed(label), "the label is highlighted: {label:?}");
    let (_, prose) = segs
        .iter()
        .find(|(t, _)| t == "Source: ")
        .expect("the prose");
    assert_eq!(*prose, base, "the prose before it is untouched");
}

#[test]
fn with_targets_shown_a_web_link_reads_label_then_url() {
    // Where a click may open nothing — and in a plain-text export — the URL
    // stays in the text after its label, exactly as it always rendered:
    // the label in its own dress, the URL in the link dress, both carrying
    // the target, the parens between them plain prose.
    let segs = with_link_targets(LinkTargets::Shown, || {
        inline_spans(
            &parse_inline("see [docs](https://x.com/d) ok"),
            Style::default(),
        )
    });
    assert_eq!(joined(&segs), "see docs (https://x.com/d) ok");
    let linked = linked_segments(&segs);
    assert!(
        linked.contains(&("docs".to_string(), "https://x.com/d".to_string())),
        "the link text is clickable: {linked:?}"
    );
    assert!(
        linked.contains(&("https://x.com/d".to_string(), "https://x.com/d".to_string())),
        "the shown URL is clickable: {linked:?}"
    );
    let (_, label) = segs.iter().find(|(t, _)| t == "docs").expect("the label");
    assert!(!dressed(label), "the label keeps its own dress: {label:?}");
    for (text, style) in &segs {
        if text == " (" || text == ")" {
            assert_eq!(style_link(style), None, "parens are not a link: {text:?}");
        }
    }
}

#[test]
fn nested_emphasis_inside_a_link_text_keeps_the_target() {
    let segs = inline_spans(
        &parse_inline("[**bold** docs](https://x.com/n)"),
        Style::default(),
    );
    assert_eq!(joined(&segs), "bold docs");
    let bold = segs
        .iter()
        .find(|(t, _)| t == "bold")
        .expect("the bold text segment");
    assert!(bold.1.add_modifier.contains(Modifier::BOLD), "style kept");
    assert!(dressed(&bold.1), "and dressed as the link: {:?}", bold.1);
    assert_eq!(
        style_link(&bold.1).as_deref(),
        Some("https://x.com/n"),
        "the nested text still carries the target"
    );
    let (_, plain) = segs.iter().find(|(t, _)| t == " docs").expect("the rest");
    assert!(dressed(plain), "the rest of the label too: {plain:?}");
    assert_eq!(style_link(plain).as_deref(), Some("https://x.com/n"));
}

#[test]
fn a_code_span_in_a_web_label_takes_the_link_colour() {
    // A label is the link now, so it reads as one — a code span inside it
    // trades its code colour for the link's, keeping nothing that would
    // make one link look like two things.
    let segs = inline_spans(
        &parse_inline("[`cargo test`](https://doc.rust-lang.org/cargo/)"),
        Style::default(),
    );
    assert_eq!(joined(&segs), "cargo test");
    for (text, style) in &segs {
        assert!(dressed(style), "dressed: {text:?} {style:?}");
        assert_eq!(
            style_link(style).as_deref(),
            Some("https://doc.rust-lang.org/cargo/")
        );
    }
}

#[test]
fn a_multi_word_label_is_one_unbroken_link_on_every_row() {
    // The spaces between a label's words belong to the link — underlined
    // and carrying the target like the words — so the label reads, hovers
    // and clicks as one link rather than a run of separate ones. The space
    // a row breaks on is dropped as ever, and the spaces beside the link
    // stay prose.
    let url = "https://x.com/a";
    let segs = inline_spans(
        &parse_inline(&format!("see [the whole label]({url}) ok")),
        Style::default(),
    );
    let wide = wrap_inline(&segs, 80);
    assert_eq!(wide.len(), 1);
    let linked: Vec<_> = wide[0]
        .iter()
        .filter(|s| style_link(&s.style).is_some())
        .collect();
    assert_eq!(linked.len(), 1, "one link run: {:?}", wide[0]);
    assert_eq!(linked[0].content, "the whole label");
    assert!(dressed(&linked[0].style));
    for span in &wide[0] {
        if style_link(&span.style).is_none() {
            assert!(!dressed(&span.style), "prose beside it: {span:?}");
        }
    }
    // At 12 columns the label breaks after `the`: its second row is the
    // rest of it, still one run, with no space left dangling at either edge.
    let narrow = wrap_inline(&segs, 12);
    let texts: Vec<String> = narrow
        .iter()
        .map(|row| row.iter().map(|s| s.content.as_ref()).collect())
        .collect();
    assert_eq!(texts, ["see the", "whole label", "ok"]);
    assert_eq!(narrow[1].len(), 1, "one span: {:?}", narrow[1]);
    assert_eq!(style_link(&narrow[1][0].style).as_deref(), Some(url));
}

#[test]
fn every_wrapped_piece_of_a_label_opens_the_whole_url() {
    let url = "https://www.fide.com/geneva-to-host-fide-world-championship-match-2026/";
    let segs = inline_spans(
        &parse_inline(&format!("Source: [the FIDE announcement]({url}) today")),
        Style::default(),
    );
    for width in [4, 9, 16, 80] {
        let mut label = String::new();
        for span in wrap_inline(&segs, width).iter().flatten() {
            assert!(
                !span.content.contains("https"),
                "the URL never reaches the text at {width}: {span:?}"
            );
            if let Some(target) = style_link(&span.style) {
                assert_eq!(target.as_ref(), url, "at {width}");
                label.push_str(&span.content);
            }
        }
        assert_eq!(
            label.replace(' ', ""),
            "theFIDEannouncement",
            "the label's words, at {width}"
        );
    }
}

#[test]
fn a_blank_label_shows_its_url_as_the_link() {
    // Nothing to click would be left, so the URL is the label.
    for source in [
        "[](https://x.com/d)",
        "[ ](https://x.com/d)",
        "[\u{200d}](https://x.com/d)",
    ] {
        for targets in [LinkTargets::Hidden, LinkTargets::Shown] {
            let segs = with_link_targets(targets, || {
                inline_spans(&parse_inline(source), Style::default())
            });
            let visible: Vec<_> = segs.iter().filter(|(t, _)| !t.trim().is_empty()).collect();
            assert_eq!(visible.len(), 1, "{source:?} {targets:?}: {segs:?}");
            let (text, style) = visible[0];
            assert_eq!(text, "https://x.com/d", "{source:?} {targets:?}");
            assert!(dressed(style), "{source:?} {targets:?}");
            assert_eq!(style_link(style).as_deref(), Some("https://x.com/d"));
        }
    }
}

#[test]
fn a_label_that_is_its_target_is_shown_once() {
    // `[https://x.com/d](https://x.com/d)` used to read the URL twice; an
    // address under its own `mailto:` too.
    for targets in [LinkTargets::Hidden, LinkTargets::Shown] {
        for (source, shown, target) in [
            (
                "[https://x.com/d](https://x.com/d)",
                "https://x.com/d",
                "https://x.com/d",
            ),
            ("[me@x.com](mailto:me@x.com)", "me@x.com", "mailto:me@x.com"),
            ("[AGENTS.md](AGENTS.md)", "AGENTS.md", "AGENTS.md"),
        ] {
            let segs = with_link_targets(targets, || {
                inline_spans(&parse_inline(source), Style::default())
            });
            assert_eq!(joined(&segs), shown, "{source:?} {targets:?}");
            for (text, style) in &segs {
                assert_eq!(style_link(style).as_deref(), Some(target), "{text:?}");
            }
        }
    }
}

#[test]
fn a_target_its_label_cannot_stand_for_stays_in_the_text() {
    // A non-web target is the information itself — no terminal opens a
    // path or a `mailto:` from a label — and a label spelling one URL over
    // a link to another would pass for its target: each keeps the
    // `label (target)` shape whatever the terminal, the target dressed and
    // marked, the parens prose.
    for (source, shown, target) in [
        (
            "[mail me](mailto:me@x.com)",
            "mail me (mailto:me@x.com)",
            "mailto:me@x.com",
        ),
        (
            "[the guide](docs/guide.md)",
            "the guide (docs/guide.md)",
            "docs/guide.md",
        ),
        (
            "[https://shown.example](https://target.example/p)",
            "https://shown.example (https://target.example/p)",
            "https://target.example/p",
        ),
    ] {
        let segs = inline_spans(&parse_inline(source), Style::default());
        assert_eq!(joined(&segs), shown, "{source:?}");
        let (_, url_style) = segs
            .iter()
            .find(|(t, _)| t == target)
            .unwrap_or_else(|| panic!("the shown target of {source:?}: {segs:?}"));
        assert!(dressed(url_style), "{source:?}");
        assert_eq!(style_link(url_style).as_deref(), Some(target));
        for (text, style) in &segs {
            if text.contains(['(', ')']) && text != target {
                assert_eq!(style_link(style), None, "parens are prose: {text:?}");
            }
        }
    }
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
    // already read that way, so this is also what makes the two agree. A
    // web target shows in parens only where its URL stays in the text.
    let base = Style::new().fg(crate::ui::theme::ai_color());
    let segs = with_link_targets(LinkTargets::Shown, || {
        inline_spans(&parse_inline("see [docs](https://x.com/d) ok"), base)
    });
    let joined: String = segs.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(joined, "see docs (https://x.com/d) ok", "text unchanged");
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
