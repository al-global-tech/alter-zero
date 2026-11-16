//! Clickable links: bare-URL detection, the URL interner, the per-cell link
//! carrier, and the OSC 8 escape framing (see `docs/links.md`).
//!
//! A URL wider than its row hard-breaks across display rows, and the
//! terminal's own URL detection works on visible row text — so clicking a
//! wrapped URL used to open only its first fragment. The fix threads the
//! *whole* URL from the renderer (where it is still in one piece) to the
//! paint boundary (where the escape must be written) through the one per-cell
//! channel that survives the trip: [`linked`] interns the URL and stamps its
//! id into `Style::underline_color` (nothing else in the crate sets an
//! underline colour), and `term`'s cell emitter decodes the id back
//! ([`carrier_id`] → [`link_url`]), strips it, and brackets the run with the
//! [`osc8_open`]/[`OSC8_CLOSE`] hyperlink escape so clicking **any** fragment
//! opens the **full** URL.
//!
//! Everything here is pure except the interner — a process-global,
//! append-only cache (the `highlight` grammar-singleton precedent): render
//! state, not app state, so a reflow re-rendering from history hands the same
//! URL the same id.

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Component, Path};
use std::sync::{Arc, Mutex, OnceLock};

use ratatui::style::{Color, Style};

/// Byte ranges of the bare `http://`/`https://` URLs in `text` (one prose
/// line — detection never crosses lines, which is what keeps streaming
/// prefix-stable). The scheme must open at a non-alphanumeric boundary
/// (`xhttps://…` is not a link), the body takes everything printable that is
/// not whitespace or one of `<>"`` ` ``|` (a control character — an `ESC`
/// smuggled into model output — terminates it), and the tail is trimmed of
/// closing punctuation (`.,;:!?'"`) and of **unbalanced** closers:
/// `…/Foo_(bar)` keeps its `)`, a URL inside `(see …)` gives it back.
#[must_use]
pub fn find_urls(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some((start, body)) = next_scheme(text, from) {
        let end = trim_tail(text, start, url_end(text, body, None));
        // A bare scheme with nothing after it is prose, not a link.
        if end > body {
            out.push(start..end);
            from = end;
        } else {
            from = body;
        }
    }
    out
}

/// Whether `text` is, whole, one `http://`/`https://` URL: the scheme at its
/// very first byte, something after the scheme, and nothing anywhere a URL
/// cannot hold — whitespace, a control, one of the `<>"`` ` ``|` delimiters
/// ([`find_urls`]' body rule). Such a text is linked **verbatim**:
/// [`find_urls`] trims a closing `.`, `!` or unbalanced `)` because the prose
/// around a URL owns it, and a text that *is* the URL has no prose to give it
/// back to. The `/mcp` sign-in page shows exactly that text, its authorize
/// URL, where a trimmed target would open something other than what `c`
/// copies and the browser was handed (`docs/links.md`).
#[must_use]
pub fn is_whole_url(text: &str) -> bool {
    matches!(next_scheme(text, 0), Some((0, body)) if body < text.len())
        && text.chars().all(is_url_char)
}

/// Code's counterpart of [`find_urls`]. A URL at the start of a literal
/// (including a URL-only code span) or introduced by a quote keeps its exact
/// punctuation. A matching quote terminates it before surrounding code such
/// as `').json()` or an adjacent string. Other unquoted URLs embedded in
/// code/prose still use the conservative prose-tail rule.
///
/// This is lexical detection, not string-literal evaluation: escaped strings
/// and interpolations are not decoded into invented link targets.
pub(crate) fn find_code_urls(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some((start, body)) = next_scheme(text, from) {
        let quote = text[..start]
            .chars()
            .next_back()
            .filter(|c| matches!(c, '\'' | '"' | '`'));
        let end = url_end(text, body, quote);
        // Decide from the prefix only: later code appended after a space
        // must not retroactively trim a URL already committed to scrollback.
        let starts_literal = text[..start].trim().is_empty();
        let end = if quote.is_some() || starts_literal {
            end
        } else {
            trim_tail(text, start, end)
        };
        if end > body {
            out.push(start..end);
            from = end;
        } else {
            from = body;
        }
    }
    out
}

/// End of a URL's printable body, optionally bounded by its opening code quote.
fn url_end(text: &str, body: usize, quote: Option<char>) -> usize {
    let mut end = body;
    for (i, c) in text[body..].char_indices() {
        if !is_url_char(c) || Some(c) == quote {
            break;
        }
        end = body + i + c.len_utf8();
    }
    end
}

/// Whether a URL could still be **forming** at the end of `text` — a
/// still-growing streamed line whose next characters could restyle text
/// already present, so the streaming committer must withhold it whole (the
/// [`crate::markdown::has_open_inline`] situation, for autolinks —
/// `docs/links.md`). Two shapes are unsettled:
///
/// - a detected scheme whose **body run reaches the end of the line** — more
///   URL characters would grow the link (`http://e` → `http://ex`), re-join
///   trimmed tail punctuation (`http://e.` → `http://e.com`), or turn a bare
///   scheme into a link at its first body char; a URL already terminated by a
///   stopper (whitespace, `<>"`` ` ``|`, a control) is settled — appended text
///   can't reach back into it; and
/// - a trailing fragment that a few more characters could complete into a
///   scheme (`…see ht` → `…see http://x`), at a boundary [`find_urls`] would
///   honour — mid-word fragments (`blah`) stay settled, matching the
///   detector's own `xhttps://` rule.
#[must_use]
pub fn has_forming_url(text: &str) -> bool {
    // Only the LAST scheme can have its body run reach the line's end: any
    // earlier candidate is separated from the next by either a stopper (which
    // seals it) or an unbroken url-char run (in which case the last one's
    // tail is a subset of its own, and both verdicts agree). One scan finds
    // it and one pass checks its tail — O(line), not O(line × URLs), which
    // matters because the committer calls this per chunk on a URL-list line.
    let mut last_body = None;
    let mut from = 0;
    while let Some((_, body)) = next_scheme(text, from) {
        last_body = Some(body);
        from = body;
    }
    // `all` over an empty tail is true: a bare scheme ending the line is
    // exactly the "first body char flips it to a link" case.
    if let Some(body) = last_body
        && text[body..].chars().all(is_url_char)
    {
        return true;
    }
    scheme_prefix_at_end(text)
}

/// Whether `text` ends with a proper prefix of `http://`/`https://` opening at
/// a boundary [`next_scheme`] would accept — the not-yet-a-scheme tail of
/// [`has_forming_url`]. Byte-wise like the detector: the scheme is pure ASCII.
fn scheme_prefix_at_end(text: &str) -> bool {
    let bytes = text.as_bytes();
    for scheme in [&b"https://"[..], &b"http://"[..]] {
        for plen in 1..scheme.len() {
            if bytes.len() < plen {
                break;
            }
            let start = bytes.len() - plen;
            if bytes[start..].eq_ignore_ascii_case(&scheme[..plen])
                && (start == 0 || !bytes[start - 1].is_ascii_alphanumeric())
            {
                return true;
            }
        }
    }
    false
}

/// The next `http(s)://` at or after byte `from` that opens at a
/// non-alphanumeric boundary, as `(scheme_start, body_start)`. The whole scan
/// is byte-wise — the scheme is pure ASCII, so a match position is always a
/// char boundary and no slice can land inside a multi-byte char.
fn next_scheme(text: &str, from: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        let scheme = [&b"https://"[..], &b"http://"[..]]
            .into_iter()
            .find(|s| bytes[i..].len() >= s.len() && bytes[i..i + s.len()].eq_ignore_ascii_case(s))
            .map(<[u8]>::len);
        if let Some(len) = scheme {
            // ASCII byte check is enough for the boundary: a multi-byte char's
            // continuation bytes are never ASCII alphanumeric.
            let bounded = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if bounded {
                return Some((i, i + len));
            }
            i += len;
        } else {
            i += 1;
        }
    }
    None
}

/// Whether `c` can sit inside a URL: printable, not whitespace, and not one
/// of the delimiters prose wraps URLs in (`<url>`, `"url"`, `` `url` ``, a
/// table's `|`). Controls are excluded so an escape byte can never enter a
/// link target.
fn is_url_char(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !matches!(c, '<' | '>' | '"' | '`' | '|')
}

/// Trim the candidate's tail of closing punctuation and unbalanced closers
/// (see [`find_urls`]), returning the new end.
fn trim_tail(text: &str, start: usize, mut end: usize) -> usize {
    loop {
        let Some(last) = text[start..end].chars().next_back() else {
            return end;
        };
        let trimmed = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' => true,
            ')' => unbalanced(&text[start..end], '(', ')'),
            ']' => unbalanced(&text[start..end], '[', ']'),
            '}' => unbalanced(&text[start..end], '{', '}'),
            _ => false,
        };
        if !trimmed {
            return end;
        }
        end -= last.len_utf8();
    }
}

/// Whether `s` holds more `close` than `open` — a trailing closer that
/// belongs to the surrounding prose, not the URL.
fn unbalanced(s: &str, open: char, close: char) -> bool {
    let opens = s.chars().filter(|&c| c == open).count();
    let closes = s.chars().filter(|&c| c == close).count();
    closes > opens
}

// --- The interner + the per-cell carrier ---

/// Ids are 24-bit (they ride an RGB triple) and 1-based: id `0` — plain black
/// — is reserved as "not a link", so a real `Rgb(0, 0, 0)` underline could
/// never be mistaken for one.
///
/// The **top bit is not ours**: the same channel carries the inline-image
/// blocks' per-cell marker ([`crate::images::geometry::IMAGE_CARRIER_FLAG`]),
/// so the space is split rather than shared and a picture can never decode as
/// a URL. Ids run to `0x7F_FFFF` — eight million distinct URLs in one session,
/// which no conversation reaches.
const LINK_ID_MAX: u32 = 0x7F_FFFF;

/// The process-global URL interner (append-only; render cache, not app
/// state). `ids` and `urls` grow in lockstep: `urls[id - 1]` is the URL
/// behind `id`.
struct Interner {
    ids: HashMap<Arc<str>, u32>,
    urls: Vec<Arc<str>>,
}

fn interner() -> &'static Mutex<Interner> {
    static INTERNER: OnceLock<Mutex<Interner>> = OnceLock::new();
    INTERNER.get_or_init(|| {
        Mutex::new(Interner {
            ids: HashMap::new(),
            urls: Vec::new(),
        })
    })
}

/// Intern `url`, returning its stable id — the same URL always gets the same
/// id for the life of the process. `None` only past [`LINK_ID_MAX`] distinct
/// URLs (then the text simply isn't marked — the wrap is unchanged, the
/// terminal's own detection still applies).
fn intern(url: &str) -> Option<u32> {
    let mut guard = interner().lock().ok()?;
    if let Some(&id) = guard.ids.get(url) {
        return Some(id);
    }
    let next = u32::try_from(guard.urls.len()).ok()?.checked_add(1)?;
    if next > LINK_ID_MAX {
        return None;
    }
    let url: Arc<str> = Arc::from(url);
    guard.urls.push(Arc::clone(&url));
    guard.ids.insert(url, next);
    Some(next)
}

/// The URL behind an interned id ([`carrier_id`]'s other half). `None` for an
/// id this process never interned — the paint boundary then strips the
/// carrier without emitting a link.
#[must_use]
pub fn link_url(id: u32) -> Option<Arc<str>> {
    if id == 0 {
        return None;
    }
    let guard = interner().lock().ok()?;
    guard.urls.get(id as usize - 1).cloned()
}

/// `style` carrying `url` as its link target: the URL is interned and its id
/// stamped into the style's underline colour — the one per-cell channel that
/// survives `Span` → `Cell` → every paint path. The paint boundary strips it
/// before the terminal sees it, so it never renders as a colour. Unchanged
/// when the interner is full.
#[must_use]
pub fn linked(style: Style, url: &str) -> Style {
    carry(style, carrier(url))
}

/// The carrier `url` rides as: its interned id as the underline colour
/// [`linked`] stamps. `None` once the interner is full. A link whose label
/// renders in several styled pieces — `**bold** docs`, a code span inside it
/// — interns its target once here and stamps every piece with [`carry`]:
/// one interner lookup per link, not one per piece.
#[must_use]
pub fn carrier(url: &str) -> Option<Color> {
    intern(url).map(|id| Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8))
}

/// `style` carrying `carrier` ([`carrier`]'s answer) — [`linked`] for a
/// target already interned. Unchanged for `None`.
#[must_use]
pub fn carry(style: Style, carrier: Option<Color>) -> Style {
    match carrier {
        Some(color) => style.underline_color(color),
        None => style,
    }
}

/// Decode a cell's underline colour back to the link id it carries — the
/// pure inverse of [`linked`]'s stamp. Only a non-zero RGB triple **below the
/// image flag** decodes; every other colour kind (and `Rgb(0, 0, 0)`, the
/// reserved id) is an ordinary colour, not ours — as is anything with
/// [`IMAGE_CARRIER_FLAG`] set, which is an image block's marker
/// (`docs/images.md`).
///
/// [`IMAGE_CARRIER_FLAG`]: crate::images::geometry::IMAGE_CARRIER_FLAG
#[must_use]
pub fn carrier_id(underline_color: Color) -> Option<u32> {
    let Color::Rgb(r, g, b) = underline_color else {
        return None;
    };
    let id = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
    (id != 0 && id <= LINK_ID_MAX).then_some(id)
}

/// The link target a marked `style` carries (test/inspection convenience:
/// [`carrier_id`] + [`link_url`] over `style.underline_color`).
#[must_use]
pub fn style_link(style: &Style) -> Option<Arc<str>> {
    style
        .underline_color
        .and_then(carrier_id)
        .and_then(link_url)
}

// --- The OSC 8 escape framing ---

/// Close the open hyperlink: `ESC ] 8 ; ; ST`.
pub const OSC8_CLOSE: &str = "\x1b]8;;\x1b\\";

/// Open a hyperlink to `url`: `ESC ] 8 ; id=az{id} ; {url} ST`. The `id=`
/// parameter groups a wrapped link's fragments so supporting terminals
/// hover-highlight them as one; the interner makes it stable per URL. Every
/// byte a terminal could mis-parse — controls, space, DEL, non-ASCII — is
/// percent-encoded (the kitty spec's rule), so a crafted "URL" can never
/// smuggle an escape into the stream; `%` passes through, an already-encoded
/// URL is not double-encoded.
#[must_use]
pub fn osc8_open(id: u32, url: &str) -> String {
    let mut out = String::with_capacity(url.len() + 24);
    out.push_str("\x1b]8;id=az");
    out.push_str(&id.to_string());
    out.push(';');
    for &b in url.as_bytes() {
        match b {
            0x21..=0x7e => out.push(b as char),
            _ => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
    out.push_str("\x1b\\");
    out
}

// --- `file://` targets ---

/// The `file://` URI of `path` — the target a `● Read/Write/Edit({path})`
/// header's path carries (`docs/links.md` *The file tool header*), so a
/// click opens the file however the row showed it. A relative `path`
/// resolves against `cwd` first (the session's — `app::PathDisplay`); `None`
/// when it cannot be placed: a relative path with no absolute `cwd`, or an
/// empty one. The path is normalized lexically the way `header_path` reads
/// it (`.` dropped, `..` collapsed and saturating at the root, symlinks never
/// consulted) and percent-encoded by `Path.as_uri()`'s rule: `/` and the
/// unreserved `A-Za-z0-9-._~` pass, every other byte — a space, `#`, `?`,
/// `%`, each UTF-8 byte of a non-ASCII name — is `%XX`, so the terminal
/// decodes the exact name back and nothing in it can read as a fragment or
/// a query. [`osc8_open`] passes `%` through, so the two encodings compose.
#[must_use]
pub fn file_url(path: &str, cwd: Option<&Path>) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let given = Path::new(path);
    let resolved = if given.is_absolute() {
        given.to_path_buf()
    } else {
        cwd.filter(|cwd| cwd.is_absolute())?.join(given)
    };
    let mut prefix = String::new();
    let mut parts: Vec<String> = Vec::new();
    for component in resolved.components() {
        match component {
            Component::Prefix(p) => prefix = p.as_os_str().to_string_lossy().into_owned(),
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(seg) => parts.push(seg.to_string_lossy().into_owned()),
        }
    }
    let mut url = String::from("file://");
    if !prefix.is_empty() {
        // A Windows drive rides as `file:///C:/…`, its own spelling kept.
        url.push('/');
        url.push_str(&prefix);
    }
    if parts.is_empty() {
        url.push('/');
    }
    for part in &parts {
        url.push('/');
        push_percent_encoded(&mut url, part);
    }
    Some(url)
}

/// Append `segment` to `out` percent-encoded for a `file://` path: the
/// unreserved bytes (`A-Za-z0-9-._~`) as they are, every other byte as
/// uppercase `%XX` — per byte of the UTF-8, the form every decoder reads.
fn push_percent_encoded(out: &mut String, segment: &str) {
    for &b in segment.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
}

// --- The env gate ---

/// Environment gate: a falsy value turns OSC 8 emission off for a terminal
/// that misbehaves (the carrier is still stripped — it must never paint as a
/// colour), and keeps every link's URL in the text; a truthy one vouches for
/// the terminal, so a web link shows its label alone wherever
/// [`LinkTargets::detect`] would have kept the URL. Default on, detected.
pub const HYPERLINKS_ENV: &str = "ALTER_ZERO_HYPERLINKS";

/// Whether hyperlink emission should be **off**, given [`HYPERLINKS_ENV`]'s
/// value: the standard falsy spellings (`0`/`false`/`no`/`off`,
/// case-insensitive, surrounding whitespace ignored) disable it; anything
/// else — including unset — leaves it on. Pure, so it's unit-tested while
/// the env read stays at the boundary (`term`'s init).
#[must_use]
pub fn hyperlinks_disabled(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "false" | "no" | "off")
    )
}

/// Whether [`HYPERLINKS_ENV`]'s value **vouches** for the terminal: the
/// standard truthy spellings (`1`/`true`/`yes`/`on`, case-insensitive,
/// surrounding whitespace ignored). A markdown link then shows its label
/// alone wherever [`LinkTargets::detect`] would have kept its URL in the text
/// — a pane, a terminal it does not know. Unset, or anything else, leaves the
/// detection standing. Pure, like [`hyperlinks_disabled`].
#[must_use]
pub fn hyperlinks_forced(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

// --- How a markdown link shows its target ---

/// How a markdown link to a web page is shown (`docs/links.md` *Labels*):
/// `[FIDE](https://www.fide.com/…)` as its label alone, `FIDE`, the URL
/// riding the label's OSC 8 escape — or as `FIDE (https://www.fide.com/…)`,
/// the URL in the text as well. The session's choice ([`LinkTargets::detect`])
/// is a render policy every builder reads through [`link_targets`], the way
/// the colour theme is: one per thread, set once at bootstrap, so a line is
/// never measured, wrapped and painted with two ideas of what it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkTargets {
    /// The label alone, in the link dress, every wrapped piece of it opening
    /// the whole URL — where the terminal is known to open the link.
    Hidden,
    /// `label (url)` — where a click may open nothing, so the URL must stay
    /// readable, and in plain text (an export), which holds no hyperlink.
    Shown,
}

impl LinkTargets {
    /// The session's policy, read from the environment through `env` (the
    /// boundary passes `std::env::var`, a test a fixed map) — once, at
    /// bootstrap, before anything renders.
    ///
    /// [`HYPERLINKS_ENV`] outranks everything: falsy writes no escape at all,
    /// so the URL is the only way to the page ([`Shown`](Self::Shown)), and
    /// truthy is the user vouching for the terminal ([`Hidden`](Self::Hidden)).
    /// Otherwise a label stands alone only where a click is known to open it:
    ///
    /// - never under a multiplexer ([`crate::images::under_multiplexer`]),
    ///   which relays or drops the escape whatever terminal holds it, nor on
    ///   a `dumb` or `linux` console;
    /// - a `TERM_PROGRAM` naming a program decides alone — Ghostty, iTerm2,
    ///   WezTerm, VS Code open links — since a program that names itself (a
    ///   herdr pane) keeps the markers of the terminal it was started in,
    ///   which say nothing about it; `tmux` names no terminal and is passed
    ///   over;
    /// - without one, a terminal's own marker — `KITTY_WINDOW_ID`,
    ///   `GHOSTTY_RESOURCES_DIR`, `WEZTERM_PANE`/`WEZTERM_EXECUTABLE`,
    ///   `ITERM_SESSION_ID`, `ALACRITTY_WINDOW_ID`/`ALACRITTY_SOCKET`,
    ///   `WT_SESSION`, a `VTE_VERSION` of 0.50 or later — or a `TERM` of
    ///   kitty, Ghostty, WezTerm, Alacritty or foot.
    ///
    /// Everything unrecognised keeps its URLs in the text: a URL shown is
    /// never wrong, a label hiding the only usable URL is.
    #[must_use]
    pub fn detect(env: impl Fn(&str) -> Option<String>) -> Self {
        let gate = env(HYPERLINKS_ENV);
        if hyperlinks_disabled(gate.as_deref()) {
            return Self::Shown;
        }
        if hyperlinks_forced(gate.as_deref()) {
            return Self::Hidden;
        }
        let term = env("TERM").map(|t| t.trim().to_ascii_lowercase());
        let term = term.as_deref();
        let sessions = crate::images::MULTIPLEXER_SESSION_VARS.map(&env);
        if crate::images::under_multiplexer(term, &sessions.each_ref().map(Option::as_deref))
            || term.is_some_and(|t| t == "dumb" || t.starts_with("linux"))
        {
            return Self::Shown;
        }
        let program = env("TERM_PROGRAM")
            .map(|p| p.trim().to_ascii_lowercase())
            .filter(|p| !p.is_empty() && p != "tmux");
        let opens = match program.as_deref() {
            Some(program) => matches!(program, "ghostty" | "iterm.app" | "wezterm" | "vscode"),
            None => {
                let set = |name: &str| env(name).is_some_and(|v| !v.trim().is_empty());
                LINK_TERMINAL_MARKERS.into_iter().any(set)
                    || env("VTE_VERSION")
                        .and_then(|v| v.trim().parse::<u32>().ok())
                        .is_some_and(|v| v >= VTE_HYPERLINKS_VERSION)
                    || term.is_some_and(|t| {
                        t.contains("kitty")
                            || t.contains("ghostty")
                            || t == "wezterm"
                            || t.starts_with("alacritty")
                            || t.starts_with("foot")
                    })
            }
        };
        if opens { Self::Hidden } else { Self::Shown }
    }
}

/// The variables a terminal that opens OSC 8 links sets for what runs in it —
/// kitty, Ghostty, WezTerm, iTerm2, Alacritty, Windows Terminal — read by
/// [`LinkTargets::detect`] when no `TERM_PROGRAM` names the program.
const LINK_TERMINAL_MARKERS: [&str; 8] = [
    "KITTY_WINDOW_ID",
    "GHOSTTY_RESOURCES_DIR",
    "WEZTERM_PANE",
    "WEZTERM_EXECUTABLE",
    "ITERM_SESSION_ID",
    "ALACRITTY_WINDOW_ID",
    "ALACRITTY_SOCKET",
    "WT_SESSION",
];

/// The first `VTE_VERSION` that opens OSC 8 links: VTE 0.50, behind GNOME
/// Terminal, Tilix and the other VTE terminals.
const VTE_HYPERLINKS_VERSION: u32 = 5000;

thread_local! {
    /// The policy every renderer on this thread follows ([`link_targets`]).
    /// The event loop draws on one thread and the boundary sets it once, at
    /// bootstrap; each test thread starts at the default, so a test that
    /// renders under the other ([`with_link_targets`]) disturbs no other.
    static LINK_TARGETS: Cell<LinkTargets> = const { Cell::new(LinkTargets::Hidden) };
}

/// The policy the renderers follow — [`LinkTargets::Hidden`] until the
/// boundary says otherwise.
#[must_use]
pub fn link_targets() -> LinkTargets {
    LINK_TARGETS.with(Cell::get)
}

/// Make `targets` the policy every renderer on this thread follows, from now
/// on — the boundary's call, once, at bootstrap, before the first frame, from
/// [`LinkTargets::detect`].
pub fn set_link_targets(targets: LinkTargets) {
    LINK_TARGETS.with(|cell| cell.set(targets));
}

/// Run `f` under `targets`, then restore whatever was in force — how the
/// plain-text export renders every URL into the text, and how a test renders
/// under the other policy. Restores on a panic too, so a failing assertion
/// inside cannot leak the policy into the next test on the same thread.
pub fn with_link_targets<T>(targets: LinkTargets, f: impl FnOnce() -> T) -> T {
    struct Restore(LinkTargets);
    impl Drop for Restore {
        fn drop(&mut self) {
            set_link_targets(self.0);
        }
    }
    let _restore = Restore(link_targets());
    set_link_targets(targets);
    f()
}

/// The longest target a link may hide behind its label: VTE ignores a
/// hyperlink whose URI is longer than this, so past it a click would open
/// nothing and the URL has to stay in the text.
pub const HIDDEN_TARGET_MAX_BYTES: usize = 2083;

/// Whether a markdown link to `url` may show its `label` alone, the label
/// standing for the URL under [`LinkTargets::Hidden`] (`docs/links.md`
/// *Labels*). Only a web page qualifies: one whole `http`/`https` URL with a
/// host ([`is_whole_url`]), no longer than [`HIDDEN_TARGET_MAX_BYTES`],
/// behind a label that spells no *other* URL. Anything else keeps its target
/// in the text: a `mailto:` address, a path or an anchor that no terminal
/// opens is the information itself, and a label naming one URL over a link
/// to another would pass for its target. Pure.
#[must_use]
pub fn can_hide_target(url: &str, label: &str) -> bool {
    let has_host =
        next_scheme(url, 0).is_some_and(|(_, body)| !url[body..].starts_with(['/', '?', '#']));
    url.len() <= HIDDEN_TARGET_MAX_BYTES
        && is_whole_url(url)
        && has_host
        && find_urls(label)
            .into_iter()
            .all(|range| &label[range] == url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(text: &str) -> Vec<&str> {
        find_urls(text).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn a_text_that_is_one_url_is_whole_whatever_it_ends_on() {
        // Prose detection gives a closing `.`/`!`/`)` back to the sentence
        // around a URL; a text that IS the URL has no sentence, so what it
        // ends on stays part of it (`docs/links.md`).
        for text in [
            "https://as.test/authorize?client_id=c1&state=xyz",
            "https://as.test/authorize?resource=https%3A%2F%2Fmcp.test.",
            "https://as.test/authorize?state=s!",
            "https://as.test/o(auth)/authorize?client_id=c1)",
            "HTTPS://AS.TEST/A",
            "http://127.0.0.1:8080/authorize?x=1",
        ] {
            assert!(is_whole_url(text), "{text:?}");
        }
    }

    #[test]
    fn a_text_with_anything_but_one_url_in_it_is_not_whole() {
        for text in [
            "",
            "https://",
            "see https://as.test/a",
            " https://as.test/a",
            "https://as.test/a and more",
            "https://as.test/a\nnext",
            "https://as.test/a\u{1b}]8;;x",
            "https://as.test/<a>",
            "xhttps://as.test/a",
            "ftp://as.test/a",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(!is_whole_url(text), "{text:?}");
        }
    }

    #[test]
    fn code_url_boundaries_are_literal_without_changing_prose_detection() {
        let cases = [
            ("'https://e.test/x!').json()", vec!["https://e.test/x!"]),
            (
                "['https://one.test/a','https://two.test/b']",
                vec!["https://one.test/a", "https://two.test/b"],
            ),
            ("\"https://e.test/x?\"", vec!["https://e.test/x?"]),
            ("`https://e.test/x;`", vec!["https://e.test/x;"]),
            ("  https://e.test/x!  ", vec!["https://e.test/x!"]),
            ("https://e.test/x'", vec!["https://e.test/x'"]),
            ("// see https://e.test/x. next", vec!["https://e.test/x"]),
            ("'https://e.test/x\x1b]8;;bad'", vec!["https://e.test/x"]),
            ("'https://e.test/x\nnext'", vec!["https://e.test/x"]),
            ("'https://'", vec![]),
            ("'nothhttps://e.test/x'", vec![]),
        ];
        for (text, expected) in cases {
            let found: Vec<_> = find_code_urls(text).into_iter().map(|r| &text[r]).collect();
            assert_eq!(found, expected, "{text:?}");
        }
        assert_eq!(urls("https://e.test/x!"), vec!["https://e.test/x"]);
    }

    #[test]
    fn a_forming_url_at_the_end_of_a_line_is_unsettled() {
        // Every prefix of a line ending in a growing URL is unsettled — the
        // next chars could restyle the word — from the first scheme byte on.
        for tail in [
            "h",
            "ht",
            "htt",
            "http",
            "http:",
            "http:/",
            "http://",
            "HTTPS:/",
            "http://e",
            "http://e.",
            "see http://example.com/path",
            "(http://e",
            "x http",
        ] {
            assert!(has_forming_url(tail), "{tail:?} could still grow a URL");
        }
    }

    #[test]
    fn a_terminated_or_impossible_url_is_settled() {
        // A stopper after the URL seals it; a mid-word fragment can never
        // become a scheme (the detector's own boundary rule).
        for tail in [
            "",
            "plain words",
            "blah", // ends in 'h' but mid-word — `xhttp://` is no link
            "see http://example.com/x done", // terminated by the space
            "http://e |", // a delimiter stopper sealed it
            "words myhttp", // 'p' tail mid-word
        ] {
            assert!(!has_forming_url(tail), "{tail:?} is settled");
        }
    }

    #[test]
    fn finds_a_bare_url_mid_sentence() {
        assert_eq!(
            urls("the credit lives at https://github.com/linuztx for real"),
            vec!["https://github.com/linuztx"]
        );
        assert_eq!(
            urls("see http://example.com now"),
            vec!["http://example.com"]
        );
    }

    #[test]
    fn scheme_is_case_insensitive_and_needs_a_boundary() {
        assert_eq!(urls("go HTTPS://X.COM/y"), vec!["HTTPS://X.COM/y"]);
        // Glued to a word it is not a link; after punctuation it is.
        assert_eq!(urls("nothttps://x.com"), Vec::<&str>::new());
        assert_eq!(urls("(https://x.com/y)"), vec!["https://x.com/y"]);
        assert_eq!(urls("→https://x.com/y"), vec!["https://x.com/y"]);
    }

    #[test]
    fn a_bare_scheme_is_not_a_link() {
        assert_eq!(urls("the https:// prefix alone"), Vec::<&str>::new());
        assert_eq!(urls("https://"), Vec::<&str>::new());
    }

    #[test]
    fn trailing_punctuation_stays_prose() {
        assert_eq!(
            urls("at https://github.com/linuztx. That is"),
            vec!["https://github.com/linuztx"]
        );
        assert_eq!(urls("see https://x.com/y, then"), vec!["https://x.com/y"]);
        assert_eq!(urls("really https://x.com/y?!"), vec!["https://x.com/y"]);
        assert_eq!(urls("'https://x.com/y'"), vec!["https://x.com/y"]);
        assert_eq!(
            urls("ends with colon https://x.com/y:"),
            vec!["https://x.com/y"]
        );
    }

    #[test]
    fn parens_balance_inside_the_url() {
        // A Wikipedia-style path keeps its closing paren…
        assert_eq!(
            urls("read https://en.wikipedia.org/wiki/Foo_(bar) today"),
            vec!["https://en.wikipedia.org/wiki/Foo_(bar)"]
        );
        // …while a URL wrapped in prose parens gives the closer back.
        assert_eq!(urls("(see https://x.com/y)"), vec!["https://x.com/y"]);
        assert_eq!(urls("[https://x.com/y]"), vec!["https://x.com/y"]);
    }

    #[test]
    fn delimiters_and_controls_terminate_the_url() {
        assert_eq!(urls("<https://x.com/y> ok"), vec!["https://x.com/y"]);
        assert_eq!(urls("\"https://x.com/y\" ok"), vec!["https://x.com/y"]);
        assert_eq!(urls("a|https://x.com/y|b"), vec!["https://x.com/y"]);
        // An ESC smuggled into model output can never enter a link target.
        assert_eq!(
            urls("https://x.com/y\u{1b}]8;;evil"),
            vec!["https://x.com/y"]
        );
    }

    #[test]
    fn finds_every_url_and_keeps_byte_ranges_exact() {
        let text = "a https://one.example/x then http://two.example/y.";
        let ranges = find_urls(text);
        assert_eq!(
            ranges.iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(),
            vec!["https://one.example/x", "http://two.example/y"]
        );
        // Ranges index the original text (multi-byte safe).
        let unicode = "→ https://x.com/日本語 ←";
        let got = urls(unicode);
        assert_eq!(got, vec!["https://x.com/日本語"]);
    }

    #[test]
    fn scanning_multibyte_text_never_slices_mid_char() {
        // The scheme window must be checked byte-wise: `text[i..i+8]` lands
        // inside '世' (3 bytes) and panics — the bug a CJK table cell hit.
        assert_eq!(urls("世界世界"), Vec::<&str>::new());
        assert_eq!(urls("h世界世界世界"), Vec::<&str>::new());
        assert_eq!(
            urls("日本語 https://x.com/y 日本語"),
            vec!["https://x.com/y"]
        );
    }

    #[test]
    fn interner_hands_the_same_url_the_same_id() {
        let a = linked(Style::new(), "https://stable.example/a");
        let b = linked(Style::new(), "https://stable.example/a");
        let c = linked(Style::new(), "https://stable.example/other");
        assert_eq!(a.underline_color, b.underline_color, "same URL, same id");
        assert_ne!(
            a.underline_color, c.underline_color,
            "different URL, different id"
        );
        assert!(a.underline_color.is_some(), "the carrier is stamped");
    }

    #[test]
    fn carrier_roundtrips_through_the_style() {
        let url = "https://roundtrip.example/path?q=1";
        let style = linked(
            Style::new().add_modifier(ratatui::style::Modifier::BOLD),
            url,
        );
        assert_eq!(style_link(&style).as_deref(), Some(url));
        // The rest of the style is untouched.
        assert!(style.add_modifier.contains(ratatui::style::Modifier::BOLD));
    }

    #[test]
    fn only_a_nonzero_rgb_underline_decodes() {
        assert_eq!(carrier_id(Color::Rgb(0, 0, 0)), None, "id 0 is reserved");
        assert_eq!(carrier_id(Color::Reset), None);
        assert_eq!(carrier_id(Color::Indexed(7)), None);
        assert_eq!(carrier_id(Color::Cyan), None);
        assert_eq!(carrier_id(Color::Rgb(0, 0, 3)), Some(3));
        assert_eq!(carrier_id(Color::Rgb(1, 2, 3)), Some(0x01_02_03));
        // The top bit belongs to the inline-image blocks (`docs/images.md`),
        // so a picture's marker must never decode as a URL here.
        assert_eq!(carrier_id(Color::Rgb(0x80, 0x01, 0x00)), None);
        assert_eq!(carrier_id(Color::Rgb(0xFF, 0xFF, 0xFF)), None);
        assert_eq!(
            carrier_id(Color::Rgb(0x7F, 0xFF, 0xFF)),
            Some(LINK_ID_MAX),
            "and the last id below the flag still does"
        );
    }

    #[test]
    fn an_uninterned_id_looks_up_to_nothing() {
        assert_eq!(link_url(0), None);
        assert_eq!(link_url(LINK_ID_MAX), None, "never interned this run");
        let plain = Style::new().underline_color(Color::Rgb(0xAB, 0xCD, 0xEF));
        assert_eq!(style_link(&plain), None, "a raw colour is not a link");
    }

    #[test]
    fn osc8_frames_open_and_close() {
        let open = osc8_open(7, "https://x.com/y");
        assert_eq!(open, "\x1b]8;id=az7;https://x.com/y\x1b\\");
        assert_eq!(OSC8_CLOSE, "\x1b]8;;\x1b\\");
    }

    #[test]
    fn osc8_percent_encodes_what_a_terminal_could_misparse() {
        // Controls, space, DEL and non-ASCII are encoded; plain ASCII — `%`
        // included, so an already-encoded URL is not double-encoded — passes.
        let open = osc8_open(1, "https://x.com/a b\u{1b}c\u{7f}日%20");
        // The URI field — between the params' `;` and the closing ST — must
        // never hold a raw escape byte, whatever the "URL" text tried.
        let uri = open
            .strip_prefix("\x1b]8;id=az1;")
            .and_then(|s| s.strip_suffix("\x1b\\"))
            .expect("the frame around the URI");
        assert!(!uri.contains('\u{1b}'), "no embedded escape: {uri:?}");
        assert!(open.contains("a%20b%1Bc%7F"), "encoded bytes: {open:?}");
        assert!(open.contains("%E6%97%A5"), "UTF-8 bytes encoded: {open:?}");
        assert!(
            open.ends_with("%20\x1b\\"),
            "the %% passes through: {open:?}"
        );
    }

    #[test]
    fn hyperlinks_are_on_by_default() {
        assert!(!hyperlinks_disabled(None));
        assert!(!hyperlinks_disabled(Some("")));
        assert!(!hyperlinks_disabled(Some("1")));
        assert!(!hyperlinks_disabled(Some("yes")));
    }

    #[test]
    fn falsy_env_values_disable_hyperlinks() {
        assert!(hyperlinks_disabled(Some("0")));
        assert!(hyperlinks_disabled(Some("false")));
        assert!(hyperlinks_disabled(Some("No")));
        assert!(hyperlinks_disabled(Some(" OFF ")));
    }

    #[test]
    fn truthy_env_values_force_hyperlinks_and_nothing_else_does() {
        for on in ["1", "true", "Yes", " ON "] {
            assert!(hyperlinks_forced(Some(on)), "{on:?}");
        }
        for other in [
            None,
            Some(""),
            Some("0"),
            Some("off"),
            Some("auto"),
            Some("2"),
        ] {
            assert!(!hyperlinks_forced(other), "{other:?}");
        }
    }

    // --- How a markdown link shows its target (docs/links.md *Labels*) ---

    #[test]
    fn interning_once_stamps_every_piece_exactly_as_linked_does() {
        // A label rendered in several styled pieces interns its target once
        // and stamps each piece with the same carrier — one lookup per link
        // rather than one per piece, and not a bit different from `linked`.
        let url = "https://once.example/a";
        let carrier = carrier(url);
        assert!(carrier.is_some(), "the URL interns");
        for style in [
            Style::new(),
            Style::new().add_modifier(ratatui::style::Modifier::BOLD),
            Style::new().fg(Color::Cyan),
        ] {
            assert_eq!(carry(style, carrier), linked(style, url), "{style:?}");
        }
        assert_eq!(
            carry(Style::new(), None),
            Style::new(),
            "no carrier, no mark"
        );
    }

    #[test]
    fn targets_are_hidden_by_default_and_shown_only_inside_the_scope() {
        assert_eq!(link_targets(), LinkTargets::Hidden, "the default");
        let inside = with_link_targets(LinkTargets::Shown, link_targets);
        assert_eq!(inside, LinkTargets::Shown);
        assert_eq!(link_targets(), LinkTargets::Hidden, "restored after");
        // A failing assertion inside the scope must not leak the policy into
        // the next test this thread runs.
        let unwound = std::panic::catch_unwind(|| {
            with_link_targets(LinkTargets::Shown, || panic!("inside the scope"));
        });
        assert!(unwound.is_err());
        assert_eq!(link_targets(), LinkTargets::Hidden, "restored on a panic");
    }

    #[test]
    fn a_set_policy_holds_until_it_is_set_again() {
        with_link_targets(LinkTargets::Hidden, || {
            set_link_targets(LinkTargets::Shown);
            assert_eq!(link_targets(), LinkTargets::Shown);
            set_link_targets(LinkTargets::Hidden);
            assert_eq!(link_targets(), LinkTargets::Hidden);
        });
    }

    /// [`LinkTargets::detect`] over exactly `vars`, nothing else set.
    fn detect(vars: &[(&str, &str)]) -> LinkTargets {
        LinkTargets::detect(|name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        })
    }

    #[test]
    fn a_terminal_known_to_open_links_hides_their_targets() {
        let cases: [&[(&str, &str)]; 15] = [
            &[("TERM_PROGRAM", "ghostty")],
            &[("TERM_PROGRAM", "iTerm.app")],
            &[("TERM_PROGRAM", "WezTerm")],
            &[("TERM_PROGRAM", "vscode")],
            &[("TERM", "xterm-kitty")],
            &[("KITTY_WINDOW_ID", "1"), ("TERM", "xterm-256color")],
            &[("GHOSTTY_RESOURCES_DIR", "/usr/share/ghostty")],
            &[("TERM", "xterm-ghostty")],
            &[("WEZTERM_PANE", "0")],
            &[("ITERM_SESSION_ID", "w0t0p0:6A1C")],
            &[("TERM", "alacritty")],
            &[("ALACRITTY_WINDOW_ID", "94371")],
            // GNOME Terminal, Tilix, xfce4-terminal: VTE 0.50 and later.
            &[("VTE_VERSION", "7600")],
            &[("WT_SESSION", "f3a1c2d4")],
            &[("TERM", "foot")],
        ];
        for vars in cases {
            assert_eq!(detect(vars), LinkTargets::Hidden, "{vars:?}");
        }
    }

    #[test]
    fn a_terminal_that_may_not_open_links_shows_their_targets() {
        let cases: [&[(&str, &str)]; 15] = [
            &[],
            &[("TERM", "xterm-256color")],
            &[("TERM_PROGRAM", "Apple_Terminal")],
            &[("TERM_PROGRAM", "WarpTerminal")],
            // Konsole follows one only once a profile allows it.
            &[("KONSOLE_VERSION", "230804")],
            &[("TERM", "dumb"), ("KITTY_WINDOW_ID", "1")],
            &[("TERM", "linux")],
            // VTE learned OSC 8 in 0.50; an older or unreadable version
            // may not open the link.
            &[("VTE_VERSION", "4600")],
            &[("VTE_VERSION", "new")],
            // A multiplexer relays — or drops — the escape whatever
            // terminal it runs inside, so the outer one's markers say
            // nothing about what a click does.
            &[
                ("TMUX", "/tmp/tmux-1000/default,1,0"),
                ("TERM_PROGRAM", "ghostty"),
            ],
            &[("STY", "1234.pts-0.host"), ("KITTY_WINDOW_ID", "1")],
            &[("ZELLIJ", "0"), ("TERM", "xterm-kitty")],
            &[("TERM", "tmux-256color"), ("TERM_PROGRAM", "iTerm.app")],
            &[("TERM", "screen.xterm-256color")],
            // A program that names itself decides; markers inherited from
            // the terminal it was started in do not (herdr keeps them in
            // its panes).
            &[
                ("TERM_PROGRAM", "herdr"),
                ("KITTY_WINDOW_ID", "1"),
                ("WEZTERM_EXECUTABLE", "/usr/bin/wezterm-gui"),
            ],
        ];
        for vars in cases {
            assert_eq!(detect(vars), LinkTargets::Shown, "{vars:?}");
        }
    }

    #[test]
    fn a_stale_tmux_term_program_leaves_the_decision_to_the_markers() {
        // `TERM_PROGRAM=tmux` with no tmux session around it is an
        // environment carried out of a pane; it names no terminal.
        assert_eq!(
            detect(&[("TERM_PROGRAM", "tmux"), ("KITTY_WINDOW_ID", "1")]),
            LinkTargets::Hidden
        );
        assert_eq!(detect(&[("TERM_PROGRAM", "tmux")]), LinkTargets::Shown);
    }

    #[test]
    fn the_env_gate_outranks_detection() {
        // Off: no escape is written at all, so the target is the only way
        // to the page and must stay in the text.
        assert_eq!(
            detect(&[(HYPERLINKS_ENV, "0"), ("TERM_PROGRAM", "ghostty")]),
            LinkTargets::Shown
        );
        // On: the user vouches for this terminal — a pane, an unknown one.
        for on in ["1", "true", "YES", " on "] {
            assert_eq!(
                detect(&[(HYPERLINKS_ENV, on), ("TMUX", "/tmp/t,1,0")]),
                LinkTargets::Hidden,
                "{on:?}"
            );
            assert_eq!(detect(&[(HYPERLINKS_ENV, on)]), LinkTargets::Hidden);
        }
        // Anything else leaves it to detection, as an unset gate does.
        assert_eq!(
            detect(&[(HYPERLINKS_ENV, ""), ("TERM", "xterm-256color")]),
            LinkTargets::Shown
        );
        assert_eq!(
            detect(&[(HYPERLINKS_ENV, "auto"), ("TERM_PROGRAM", "ghostty")]),
            LinkTargets::Hidden
        );
    }

    #[test]
    fn a_web_target_can_ride_its_label_alone() {
        let fits = format!(
            "https://x.com/{}",
            "a".repeat(HIDDEN_TARGET_MAX_BYTES - "https://x.com/".len())
        );
        for (url, label) in [
            (
                "https://www.fide.com/geneva-to-host-fide-world-championship-match-2026/",
                "FIDE",
            ),
            ("http://example.com", "example"),
            ("HTTPS://EXAMPLE.COM/A", "shout"),
            // The label is the target itself, or names no other URL.
            ("https://x.com/d", "https://x.com/d"),
            ("https://x.com/d", "x.com/d"),
            (fits.as_str(), "just fits"),
        ] {
            assert!(can_hide_target(url, label), "{url:?} behind {label:?}");
        }
    }

    #[test]
    fn a_target_its_label_cannot_stand_for_stays_visible() {
        let long = format!("https://x.com/{}", "a".repeat(HIDDEN_TARGET_MAX_BYTES));
        for (url, label) in [
            // Not a web page: the address is the information.
            ("mailto:me@example.com", "mail me"),
            ("ftp://x.com/a", "the archive"),
            // No terminal opens a path, so it is all the reader has.
            ("AGENTS.md", "the guide"),
            ("/abs/path/main.rs:12", "main.rs"),
            ("file:///etc/hosts", "hosts"),
            ("#usage", "usage"),
            // Not one usable web URL.
            ("https:///no-host", "no host"),
            ("https://", "a bare scheme"),
            ("https://x.com/a b", "a space"),
            // Past the longest URI a terminal is known to open (VTE's cap).
            (long.as_str(), "too long"),
            // A label naming a different URL would pass for its target.
            ("https://target.example/path", "https://shown.example"),
            (
                "https://target.example/path",
                "see https://shown.example/x first",
            ),
        ] {
            assert!(!can_hide_target(url, label), "{url:?} behind {label:?}");
        }
    }

    // --- `file://` targets for the file tool headers (docs/links.md) ---

    #[test]
    fn an_absolute_path_becomes_a_file_url() {
        assert_eq!(
            file_url("/tmp/notes.txt", None).as_deref(),
            Some("file:///tmp/notes.txt")
        );
        // The cwd is irrelevant to an absolute path.
        assert_eq!(
            file_url("/tmp/notes.txt", Some(Path::new("/home/u/proj"))).as_deref(),
            Some("file:///tmp/notes.txt")
        );
    }

    #[test]
    fn a_relative_path_resolves_against_the_cwd_and_needs_one() {
        let cwd = Path::new("/home/linuztx/Codes/tests");
        assert_eq!(
            file_url("hello.py", Some(cwd)).as_deref(),
            Some("file:///home/linuztx/Codes/tests/hello.py")
        );
        assert_eq!(
            file_url("./src/../hello.py", Some(cwd)).as_deref(),
            Some("file:///home/linuztx/Codes/tests/hello.py")
        );
        assert_eq!(
            file_url("../sib/f.txt", Some(cwd)).as_deref(),
            Some("file:///home/linuztx/Codes/sib/f.txt")
        );
        assert_eq!(
            file_url("hello.py", None),
            None,
            "nothing to resolve against"
        );
        assert_eq!(
            file_url("hello.py", Some(Path::new("relative"))),
            None,
            "a relative cwd is no anchor either"
        );
        assert_eq!(file_url("", Some(cwd)), None, "no path, no link");
    }

    #[test]
    fn a_file_url_is_normalized_lexically() {
        assert_eq!(
            file_url("/tmp/./a/../x.py", None).as_deref(),
            Some("file:///tmp/x.py")
        );
        assert_eq!(
            file_url("/tmp/dir/", None).as_deref(),
            Some("file:///tmp/dir")
        );
        assert_eq!(file_url("/", None).as_deref(), Some("file:///"));
        assert_eq!(
            file_url("/../..", None).as_deref(),
            Some("file:///"),
            "a climb saturates at the root"
        );
    }

    #[test]
    fn a_file_url_percent_encodes_all_but_the_unreserved_bytes() {
        // `Path.as_uri()`'s rule: `/` and `A-Za-z0-9-._~` pass, every other
        // byte — space, `#`, `?`, `%`, each UTF-8 byte of a non-ASCII char —
        // is `%XX`, so the terminal decodes back to the exact file name and a
        // `#` or `?` in it can never read as a fragment or a query.
        assert_eq!(
            file_url("/tmp/my file#1?.txt", None).as_deref(),
            Some("file:///tmp/my%20file%231%3F.txt")
        );
        assert_eq!(
            file_url("/tmp/100%.txt", None).as_deref(),
            Some("file:///tmp/100%25.txt")
        );
        assert_eq!(
            file_url("/tmp/café.txt", None).as_deref(),
            Some("file:///tmp/caf%C3%A9.txt")
        );
        assert_eq!(
            file_url("/home/u/a-b_c.d~e", None).as_deref(),
            Some("file:///home/u/a-b_c.d~e")
        );
    }

    #[test]
    fn a_file_url_rides_the_osc8_frame_without_double_encoding() {
        let url = file_url("/tmp/my file.txt", None).expect("an absolute path links");
        assert_eq!(
            osc8_open(3, &url),
            "\x1b]8;id=az3;file:///tmp/my%20file.txt\x1b\\"
        );
    }
}
