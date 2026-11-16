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
//! URL the same id — and the [`LinkDisplay`], whether a markdown link shows
//! its label alone or writes its target out: a per-thread setting the
//! boundary makes once, from [`detect_link_display`] (`docs/links.md` *A
//! link shows its label*).

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Component, Path};
use std::sync::{Arc, Mutex, OnceLock};

use ratatui::style::{Color, Style};

use crate::images::{MULTIPLEXER_SESSION_VARS, under_multiplexer};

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
    match intern(url) {
        Some(id) => style.underline_color(Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8)),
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
/// colour). Default on.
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

// --- How a link shows its target ---

/// How a markdown link to a web address shows on screen (`docs/links.md`
/// *A link shows its label*).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkDisplay {
    /// The label alone, in the link dress: the hyperlink carries the target,
    /// so a click on the label opens it. For a terminal known to open OSC 8
    /// hyperlinks.
    Label,
    /// The label, then the target written out — `label (target)` — so the
    /// address stays readable where a click may open nothing: hyperlinks
    /// off, a multiplexer, a terminal nothing says opens them, and the
    /// plain-text export.
    Spelled,
}

/// The longest hyperlink URI, in bytes as [`osc8_open`] writes it, that
/// every terminal opening hyperlinks keeps. VTE drops a longer one (its
/// `VTE_HYPERLINK_URI_LENGTH_MAX`), and a label alone would then open
/// nothing — so a longer target is written out after its label.
pub const HYPERLINK_URI_MAX: usize = 2083;

thread_local! {
    /// The display every renderer on this thread shows links with — the
    /// theme's pattern (`ui::activate_theme`): the event loop draws on one
    /// thread, which the boundary sets once at startup, and each test thread
    /// gets its own, seeded at the default, so a test that renders under the
    /// other display ([`with_link_display`]) disturbs no other.
    static DISPLAY: Cell<LinkDisplay> = const { Cell::new(LinkDisplay::Label) };
}

/// The display this thread's renderers show links with.
#[must_use]
pub fn link_display() -> LinkDisplay {
    DISPLAY.with(Cell::get)
}

/// Make `display` the one this thread's renderers show links with — the
/// boundary's call at startup, from what [`detect_link_display`] found.
pub fn set_link_display(display: LinkDisplay) {
    DISPLAY.with(|cell| cell.set(display));
}

/// Run `f` with `display`, then restore whatever was set before — how the
/// plain-text export writes every target out while the screen keeps its
/// labels, and how a test renders under a display without leaking it.
/// Restores on a panic too, so a failing assertion inside cannot change the
/// display of the tests after it on the same thread.
pub fn with_link_display<T>(display: LinkDisplay, f: impl FnOnce() -> T) -> T {
    struct Restore(LinkDisplay);
    impl Drop for Restore {
        fn drop(&mut self) {
            set_link_display(self.0);
        }
    }
    let _restore = Restore(link_display());
    set_link_display(display);
    f()
}

/// Whether `url` is a target a label can stand in for: an `http://` or
/// `https://` address, whole ([`is_whole_url`]), whose hyperlink escape
/// every terminal opening hyperlinks keeps ([`HYPERLINK_URI_MAX`], counted
/// as [`osc8_open`] percent-encodes it). Anything else — a path, an anchor,
/// a mail address — may open nothing when clicked, so it stays written out.
#[must_use]
pub fn fits_hyperlink(url: &str) -> bool {
    // The body rule already refused every byte but a non-ASCII one that
    // [`osc8_open`] would encode, and each of those grows to three.
    let encoded = url.len() + 2 * url.bytes().filter(|b| !b.is_ascii()).count();
    is_whole_url(url) && encoded <= HYPERLINK_URI_MAX
}

/// `TERM_PROGRAM` values of terminals that open OSC 8 hyperlinks. A
/// `TERM_PROGRAM` names the terminal the shell runs in, the innermost one,
/// so any other value — `Apple_Terminal`, `WarpTerminal`, a multiplexer
/// such as `herdr` whose panes keep the outer terminal's variables — is
/// read as a terminal that may not.
const HYPERLINK_PROGRAMS: [&str; 4] = ["iTerm.app", "WezTerm", "ghostty", "vscode"];

/// `TERM` values only a terminal that opens hyperlinks sets — the ones
/// `ssh` carries to a remote shell, where `TERM_PROGRAM` does not reach.
const HYPERLINK_TERMS: [&str; 6] = [
    "xterm-kitty",
    "xterm-ghostty",
    "alacritty",
    "foot",
    "foot-extra",
    "wezterm",
];

/// Variables only a terminal that opens hyperlinks sets for its shells:
/// kitty, WezTerm, Ghostty, Windows Terminal, Alacritty.
const HYPERLINK_TERMINAL_VARS: [&str; 5] = [
    "KITTY_WINDOW_ID",
    "WEZTERM_PANE",
    "GHOSTTY_RESOURCES_DIR",
    "WT_SESSION",
    "ALACRITTY_WINDOW_ID",
];

/// The `VTE_VERSION` (VTE 0.50) from which every VTE terminal — GNOME
/// Terminal, Tilix, Terminator, … — opens hyperlinks.
const VTE_HYPERLINKS_SINCE: u32 = 5000;

/// How this session shows its links' targets (`docs/links.md` *Which
/// terminals show labels alone*). [`HYPERLINKS_ENV`] decides first: off
/// writes every target out, since no hyperlink is emitted at all; on shows
/// labels alone wherever, for a terminal the detection does not know (a
/// tmux whose `hyperlinks` feature is on). Otherwise labels stand alone
/// only in a terminal known to open hyperlinks — never through a
/// multiplexer or on a console — because a label must never hide the only
/// usable address. Pure over `env` (the boundary passes `std::env::var`)
/// and `version`, the terminal's own `XTVERSION` answer when the startup
/// read asked for one (`term::query`).
#[must_use]
pub fn detect_link_display(
    env: &dyn Fn(&str) -> Option<String>,
    version: Option<&str>,
) -> LinkDisplay {
    let gate = env(HYPERLINKS_ENV);
    if hyperlinks_disabled(gate.as_deref()) {
        return LinkDisplay::Spelled;
    }
    if hyperlinks_forced(gate.as_deref()) || opens_hyperlinks(env, version) {
        LinkDisplay::Label
    } else {
        LinkDisplay::Spelled
    }
}

/// Whether [`HYPERLINKS_ENV`]'s value asks for labels alone whatever the
/// terminal: the standard truthy spellings (`1`/`true`/`yes`/`on`,
/// case-insensitive, surrounding whitespace ignored).
fn hyperlinks_forced(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes" | "on")
    )
}

/// Whether the terminal this session paints is known to open OSC 8
/// hyperlinks (see [`detect_link_display`]).
fn opens_hyperlinks(env: &dyn Fn(&str) -> Option<String>, version: Option<&str>) -> bool {
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    let term = set("TERM").unwrap_or_default();
    let sessions = MULTIPLEXER_SESSION_VARS.map(env);
    if under_multiplexer(Some(&term), &sessions.each_ref().map(Option::as_deref))
        || term == "dumb"
        || term.starts_with("linux")
    {
        return false;
    }
    // The answering terminal's own name outranks the environment, which can
    // be inherited from a terminal no longer the one painting.
    if version.is_some_and(names_hyperlink_terminal) {
        return true;
    }
    if let Some(program) = set("TERM_PROGRAM") {
        return HYPERLINK_PROGRAMS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(&program));
    }
    HYPERLINK_TERMS.contains(&term.as_str())
        || HYPERLINK_TERMINAL_VARS
            .iter()
            .any(|name| set(name).is_some())
        || set("LC_TERMINAL").is_some_and(|t| t.eq_ignore_ascii_case("iTerm2"))
        || set("VTE_VERSION")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .is_some_and(|v| v >= VTE_HYPERLINKS_SINCE)
}

/// Whether an `XTVERSION` answer names a terminal that opens hyperlinks:
/// kitty, Ghostty (not the `libghostty` a multiplexer embeds), WezTerm,
/// foot, iTerm2.
fn names_hyperlink_terminal(version: &str) -> bool {
    let name = version.trim().to_ascii_lowercase();
    ["kitty", "ghostty", "wezterm", "foot", "iterm2"]
        .iter()
        .any(|known| name.starts_with(known))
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

    // --- How a link shows its target ---

    /// [`detect_link_display`] over an environment holding exactly `vars`.
    fn display_in(vars: &[(&str, &str)], version: Option<&str>) -> LinkDisplay {
        let env = |name: &str| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        };
        detect_link_display(&env, version)
    }

    #[test]
    fn a_terminal_known_to_open_hyperlinks_shows_link_labels_alone() {
        for vars in [
            &[("TERM", "xterm-kitty")][..],
            &[("TERM", "xterm-256color"), ("KITTY_WINDOW_ID", "1")],
            &[("TERM", "xterm-ghostty"), ("TERM_PROGRAM", "ghostty")],
            &[("TERM_PROGRAM", "iTerm.app")],
            &[("TERM", "xterm-256color"), ("LC_TERMINAL", "iTerm2")],
            &[("TERM_PROGRAM", "WezTerm")],
            &[("TERM", "xterm-256color"), ("WEZTERM_PANE", "0")],
            &[("TERM_PROGRAM", "vscode")],
            &[("TERM", "alacritty")],
            &[("TERM", "foot")],
            &[("TERM", "xterm-256color"), ("WT_SESSION", "0c8f")],
            &[("TERM", "xterm-256color"), ("VTE_VERSION", "7600")],
        ] {
            assert_eq!(display_in(vars, None), LinkDisplay::Label, "{vars:?}");
        }
    }

    #[test]
    fn a_terminal_that_may_not_open_one_keeps_link_targets_written_out() {
        // A label must never hide the only usable address: under a
        // multiplexer (tmux drops OSC 8 unless told otherwise), on a console,
        // in a terminal known not to open hyperlinks, and in one nothing
        // names, the target stays on the row.
        for vars in [
            &[("TERM", "xterm-kitty"), ("TMUX", "/tmp/tmux-1/default,1,0")][..],
            &[("TERM", "tmux-256color")],
            &[("TERM", "screen-256color")],
            &[("TERM_PROGRAM", "iTerm.app"), ("STY", "1.pts-0.host")],
            &[("TERM", "xterm-ghostty"), ("ZELLIJ", "0")],
            &[("TERM", "dumb")],
            &[("TERM", "linux")],
            &[
                ("TERM_PROGRAM", "Apple_Terminal"),
                ("TERM", "xterm-256color"),
            ],
            &[("TERM_PROGRAM", "WarpTerminal")],
            // herdr's panes keep the variables of the terminal outside them.
            &[("TERM_PROGRAM", "herdr"), ("KITTY_WINDOW_ID", "1")],
            &[("TERM", "xterm-256color"), ("KONSOLE_VERSION", "230804")],
            &[("TERM", "xterm-256color"), ("VTE_VERSION", "4803")],
            &[("TERM", "xterm-256color")],
            &[],
        ] {
            assert_eq!(display_in(vars, None), LinkDisplay::Spelled, "{vars:?}");
        }
    }

    #[test]
    fn the_answering_terminal_names_itself_past_what_the_environment_says() {
        // Over ssh little but `TERM` reaches the shell; the terminal's own
        // `XTVERSION` answer, when the startup read asked, still names it.
        let plain = [("TERM", "xterm-256color")];
        for version in [
            "kitty(0.35.2)",
            "WezTerm 20240203-110809-5046fc22",
            "ghostty 1.1.3",
            "foot(1.16.2)",
            "iTerm2 3.5.4",
        ] {
            assert_eq!(
                display_in(&plain, Some(version)),
                LinkDisplay::Label,
                "{version}"
            );
        }
        // herdr's emulator, a multiplexer answering for its pane, xterm.
        for version in ["libghostty", "tmux 3.4", "XTerm(390)"] {
            assert_eq!(
                display_in(&plain, Some(version)),
                LinkDisplay::Spelled,
                "{version}"
            );
        }
        // A multiplexer the environment names still wins: it may drop the
        // hyperlink on its way to the terminal that answered.
        assert_eq!(
            display_in(&[("TMUX", "/tmp/t,1,0")], Some("kitty(0.35.2)")),
            LinkDisplay::Spelled
        );
    }

    #[test]
    fn the_hyperlinks_variable_decides_before_any_detection() {
        // Off: no hyperlinks at all, so every target stays written out.
        for off in ["0", "false", "no", "off"] {
            assert_eq!(
                display_in(&[("TERM", "xterm-kitty"), (HYPERLINKS_ENV, off)], None),
                LinkDisplay::Spelled,
                "{off}"
            );
        }
        // On: labels alone even where detection keeps the target — a tmux
        // with its `hyperlinks` feature on, a terminal not on the list.
        for on in ["1", "true", "yes", "on", " ON "] {
            assert_eq!(
                display_in(&[("TMUX", "/tmp/t,1,0"), (HYPERLINKS_ENV, on)], None),
                LinkDisplay::Label,
                "{on}"
            );
        }
        // Anything else says nothing, and detection decides.
        assert_eq!(
            display_in(
                &[("TERM", "xterm-256color"), (HYPERLINKS_ENV, "auto")],
                None
            ),
            LinkDisplay::Spelled
        );
        assert_eq!(
            display_in(&[("TERM", "xterm-kitty"), (HYPERLINKS_ENV, "")], None),
            LinkDisplay::Label
        );
    }

    #[test]
    fn only_a_web_address_that_fits_a_hyperlink_can_stand_behind_a_label() {
        for url in [
            "https://www.fide.com/geneva-to-host-fide-world-championship-match-2026/",
            "http://127.0.0.1:8080/x?y=1",
            "HTTPS://X.COM/A",
        ] {
            assert!(fits_hyperlink(url), "{url}");
        }
        for url in [
            "",
            "https://",
            "AGENTS.md",
            "docs/links.md",
            "#install",
            "mailto:me@example.com",
            "file:///tmp/x",
            "ftp://x.com/a",
            "https://x.com/a b",
            "javascript:alert(1)",
        ] {
            assert!(!fits_hyperlink(url), "{url:?}");
        }
        // The longest URI every terminal that opens hyperlinks keeps (VTE
        // drops a longer one), counted as the escape carries it — a
        // non-ASCII byte is three once percent-encoded.
        let base = "https://x.com/";
        let at_max = format!("{base}{}", "a".repeat(HYPERLINK_URI_MAX - base.len()));
        assert!(fits_hyperlink(&at_max));
        assert!(!fits_hyperlink(&format!("{at_max}a")));
        // `é` is two bytes, six encoded: one past the limit.
        let encoded_over = format!("{base}{}é", "a".repeat(HYPERLINK_URI_MAX - base.len() - 5));
        assert!(!fits_hyperlink(&encoded_over));
    }

    #[test]
    fn a_scoped_link_display_is_restored_after_it_even_on_a_panic() {
        assert_eq!(link_display(), LinkDisplay::Label, "a thread's default");
        assert_eq!(
            with_link_display(LinkDisplay::Spelled, link_display),
            LinkDisplay::Spelled
        );
        assert_eq!(link_display(), LinkDisplay::Label, "restored after");
        let caught = std::panic::catch_unwind(|| {
            with_link_display(LinkDisplay::Spelled, || panic!("inside the scope"));
        });
        assert!(caught.is_err());
        assert_eq!(link_display(), LinkDisplay::Label, "restored on unwind");
        set_link_display(LinkDisplay::Spelled);
        assert_eq!(link_display(), LinkDisplay::Spelled, "the boundary's set");
    }
}
