/// Names are restricted so they cannot carry newlines or fake headers into a model's context.
pub fn valid_name(s: &str) -> bool {
    safe_name_bytes(s.as_bytes())
}

/// The names the system acts under (#523): `admin` is the launcher and the audit's name for the person, `human` is
/// the principal a proved admin passphrase makes (#1233), and `canary` the tripwire; `all` is the broadcast word
/// (`@all`, #674). No member, worker or session may be named one, so nothing that later keys on a member name can be
/// forged by typing it.
pub const RESERVED_NAMES: [&str; 4] = ["admin", "human", "canary", "all"];

/// Whether `name` is one the system acts under and no member may take.
pub fn is_reserved_name(name: &str) -> bool {
    RESERVED_NAMES.contains(&name)
}

/// The rule behind `valid_name` and `valid_kind`, over bytes: 1 to 40 bytes, each a letter, digit, dot, dash or
/// underscore. A byte fold, so the Kani proofs (#657) can run it on arrays; a multi-byte character has only bytes of
/// 0x80 and up, none of them in the set, so refusing by byte refuses the same text as refusing by character.
pub(crate) fn safe_name_bytes(b: &[u8]) -> bool {
    !b.is_empty()
        && b.len() <= 40
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
}

/// Whether `body` mentions `member` as `@member`: the name stands alone, so `@bob` does not mention `bob-1` or
/// `bob.smith`, a name inside another word (an address) does not count, and a full stop that ends a sentence does not
/// belong to the name (#20).
pub fn mentions(body: &str, member: &str) -> bool {
    let target = format!("@{member}");
    body.match_indices(&target).any(|(i, _)| {
        let before = body[..i].chars().next_back();
        let rest = &body[i + target.len()..];
        let after_ok = match rest.chars().next() {
            None => true,
            // A run of dots (a full stop, an ellipsis) ends the name when nothing name-like follows it (#2361).
            Some('.') => rest
                .trim_start_matches('.')
                .chars()
                .next()
                .is_none_or(|n| !(n.is_ascii_alphanumeric() || matches!(n, '-' | '_'))),
            Some(c) => !name_char(c),
        };
        before.is_none_or(|c| !name_char(c)) && after_ok
    })
}

/// Seconds from `earlier` to `later`, never negative: a clock set back, or a time written by a machine whose clock
/// is ahead, must not print as a negative age (#295). Decisions that compare times keep the raw difference.
pub fn secs_between(later: i64, earlier: i64) -> i64 {
    (later - earlier).max(0)
}

/// The longest payload a message may carry, in bytes. A payload is an opaque handoff for another member; it is not a
/// file transfer.
pub const MAX_PAYLOAD_BYTES: usize = 16 * 1024;

/// A handoff kind: 1 to 40 characters of letters, digits, dot, dash and underscore. klatch stores and delivers it and
/// never interprets it.
pub fn valid_kind(kind: &str) -> bool {
    safe_name_bytes(kind.as_bytes())
}

/// Collapse line breaks so one message stays on one line: every line separator (CR, LF, U+0085, U+2028, U+2029) and every
/// other control character (a terminal escape, a tab, a bell) becomes a space, so text shown in a listing cannot start a
/// line of its own or move a terminal's cursor. It returns a copy; where a caller stores the result (a release note is
/// stored after `flat`), the stored text has these characters as spaces.
pub fn flat(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// A character that is not a control character but cannot be shown as itself: it reorders text (bidi marks, embeddings,
/// overrides, isolates), is zero-width or invisible (joiners, the word joiner, the byte order mark, soft hyphen,
/// fillers, the braille blank, the combining grapheme joiner, Mongolian free variation selectors, variation selectors,
/// tags, interlinear and musical format characters, prepended-concatenation marks), a line or paragraph separator, or a
/// space other than the plain one (no-break, ogham, the en and em spaces, narrow, medium mathematical, ideographic).
/// Letters of every script are not on the list. This is the one table (#1798): the gateway refuses these in claim
/// paths and reasons except `CLAIM_ALLOWED_HIDDEN` (`claim_refused`), and `safe_line` and ask refs escape all of them on
/// the way out.
pub fn hidden_format(c: char) -> bool {
    HIDDEN_RANGES
        .iter()
        .any(|&(lo, hi)| (lo..=hi).contains(&(c as u32)))
}

/// The table behind `hidden_format`: inclusive code point ranges, sorted, a single character as `(x, x)`. The one
/// place to change what is refused (#1798).
pub const HIDDEN_RANGES: &[(u32, u32)] = &[
    (0xa0, 0xa0),
    (0xad, 0xad),
    (0x34f, 0x34f),
    (0x600, 0x605),
    (0x61c, 0x61c),
    (0x6dd, 0x6dd),
    (0x70f, 0x70f),
    (0x890, 0x891),
    (0x8e2, 0x8e2),
    (0x115f, 0x1160),
    (0x1680, 0x1680),
    (0x17b4, 0x17b5),
    (0x180b, 0x180f),
    (0x2000, 0x200f),
    (0x2028, 0x202f),
    (0x205f, 0x206f),
    (0x2800, 0x2800),
    (0x3000, 0x3000),
    (0x3164, 0x3164),
    (0xfe00, 0xfe0f),
    (0xfeff, 0xfeff),
    (0xffa0, 0xffa0),
    (0xfff0, 0xfffb),
    (0x110bd, 0x110bd),
    (0x110cd, 0x110cd),
    (0x13430, 0x1343f),
    (0x1bca0, 0x1bca3),
    (0x1d173, 0x1d17a),
    (0xe0000, 0xe0fff),
];

/// A character that looks like a path separator but is not one (#1804): division slash, fraction slash, fullwidth
/// solidus, big solidus, Kangxi radical slash, fullwidth reverse solidus, and the combining short and long solidus
/// overlays (a letter plus an overlay draws a slash). Display only: claims stay advisory and exact-matched, so a
/// look-alike is a different path and every display writes it as a `\u{..}` escape. U+1D23A is not here: by name it
/// is Greek instrumental notation symbol-47, not a slash.
pub fn confusable_slash(c: char) -> bool {
    matches!(
        c as u32,
        0x2215 | 0x2044 | 0xff0f | 0x29f8 | 0x2f03 | 0xff3c | 0x337 | 0x338
    )
}

/// The most combining marks (U+0300 to U+036F) one base character shows (#1804): one accent is normal, two cover
/// real text (Vietnamese), a stack of more is how a slash or a blank is faked or text is smeared.
const MAX_MARKS: usize = 2;

/// Whether `c` is escaped by the confusable rule, given how many combining marks of the current run were shown.
/// `marks` is updated: it counts a run of shown marks and restarts on any other character.
fn confusable_escape(c: char, marks: &mut usize) -> bool {
    if confusable_slash(c) {
        return true;
    }
    if ('\u{300}'..='\u{36f}').contains(&c) {
        *marks += 1;
        return *marks > MAX_MARKS;
    }
    *marks = 0;
    false
}

/// A character that is a control character or `hidden_format`.
pub fn unshowable(c: char) -> bool {
    c.is_control() || hidden_format(c)
}

/// The `hidden_format` characters a claim path or reason may still hold (#1798, owner decision B): ZWNJ and ZWJ (normal
/// in Persian and Indic text and in emoji sequences), variation selector 16 (an emoji such as a red heart) and the
/// no-break spaces (U+00A0, and U+202F in macOS screenshot names). None of them reorders text. VS15 (U+FE0E) stays
/// refused: keyboards do not type it into names. They are stored as they are and every display escapes them.
pub const CLAIM_ALLOWED_HIDDEN: [char; 5] =
    ['\u{a0}', '\u{200c}', '\u{200d}', '\u{202f}', '\u{fe0f}'];

/// A character a claim path or reason may not hold (#1798): a control character, or a `hidden_format` one that is not
/// in `CLAIM_ALLOWED_HIDDEN` (bidi controls, tags, zero width space, word joiner, fillers, other spaces and the rest).
/// The gateway and passive claims refuse these; displays escape every `hidden_format` character, allowed or not.
pub fn claim_refused(c: char) -> bool {
    c.is_control() || (hidden_format(c) && !claim_invisible(c) && c != '\u{3000}')
}

/// An invisible character a claim path or reason may hold: the five `CLAIM_ALLOWED_HIDDEN` and the ideographic variation
/// selectors U+E0100..U+E01EF (they pick a glyph of a Japanese name, #1872). Nothing on screen tells a path with one
/// from the path without, so `claim_key` drops them before two paths are compared.
fn claim_invisible(c: char) -> bool {
    CLAIM_ALLOWED_HIDDEN.contains(&c) || ('\u{e0100}'..='\u{e01ef}').contains(&c)
}

/// The form of a claim path that two paths are compared in (#1872): without the `claim_invisible` characters, so
/// `src/a.rs<NBSP>` and `src<ZWJ>/a.rs` are `src/a.rs`. The comparison is the only place that does this: a stored key
/// keeps its raw characters (no migration), and an older row is compared by this form like a new one. An ASCII path
/// comes back as it is, without a copy.
pub fn claim_key(s: &str) -> std::borrow::Cow<'_, str> {
    if s.is_ascii() || !s.chars().any(claim_invisible) {
        return s.into();
    }
    s.chars()
        .filter(|&c| !claim_invisible(c))
        .collect::<String>()
        .into()
}

/// Whether `p` is a reserved scope name (the merge claim, a work item name such as `ticket:602` or `pr:7`, `ask:<N>`)
/// once its invisible characters are dropped, and holds some. Such a name gains nothing from an invisible character
/// and would look like the real one (#1872), so the gateway refuses it.
pub fn reserved_with_invisible(p: &str) -> bool {
    let key = claim_key(p);
    key != p
        && (crate::domain::is_merge_claim(&key)
            || crate::domain::work_item_name(&key).is_some()
            || key.trim().starts_with("ask:"))
}

/// Whether `p` starts or ends with a space of any kind (a plain space, a no-break space, U+3000, a tab). `src/a.rs   `
/// looks the same as `src/a.rs` (#1872).
pub fn edge_space(p: &str) -> bool {
    p.chars().next().is_some_and(char::is_whitespace)
        || p.chars().next_back().is_some_and(char::is_whitespace)
}

/// `flat`, and every `hidden_format` character and the backslash written as a `\u{..}` escape: text from another member
/// shown on one line cannot steer a terminal, reorder a filename (`src/<U+202E>txt.exe`) or hide characters, letters
/// of every script are shown as they are, and a typed `\u{200c}` (shown `\u{5c}u{200c}`) never looks like a real
/// ZWNJ (shown `\u{200c}`), as in `shown` (#1798).
pub fn safe_line(s: &str) -> String {
    safe_pieces(s).concat()
}

/// The characters of `safe_line(s)` as pieces: a character, or the whole `\u{..}` escape of a hidden one or a
/// backslash.
pub fn safe_pieces(s: &str) -> Vec<String> {
    escaped_pieces(s, |c| hidden_format(c) || c == '\\')
}

/// The characters of `flat(s)` as pieces: a character, or its `\u{..}` escape when `escapes` says so or the confusable
/// rule does (`escapes` is asked first, and the rule's run of marks is only advanced for a character it did not take).
fn escaped_pieces(s: &str, escapes: impl Fn(char) -> bool) -> Vec<String> {
    let mut marks = 0;
    flat(s)
        .chars()
        .map(|c| {
            if escapes(c) || confusable_escape(c, &mut marks) {
                format!("\\u{{{:x}}}", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// Whether a body may keep `c` as it is on a terminal (#1803): the five `CLAIM_ALLOWED_HIDDEN` characters (ZWNJ, ZWJ
/// and VS16 that emoji and Persian or Indic text need, the no-break spaces) and the spaces other than the plain one
/// (ogham, en and em, medium mathematical, ideographic: Japanese input types U+3000). None of them reorders text.
fn body_keeps(c: char) -> bool {
    CLAIM_ALLOWED_HIDDEN.contains(&c)
        || matches!(c as u32, 0x1680 | 0x2000..=0x200a | 0x205f | 0x3000)
}

/// `flat`, and the characters that reorder or hide text written as `\u{..}` escapes: message-derived text (a body, an
/// ask, an offer, a payload) shown on a terminal or to a model (#1803). Bidi controls, embeddings, overrides and
/// isolates, the zero width space, word joiner, byte order mark, soft hyphen, fillers, tags, variation selectors but
/// VS16, and the rest of `hidden_format` are escaped; letters of every script, emoji sequences (ZWJ, VS16), Persian
/// ZWNJ and the spaces are shown as they are. Unlike `safe_line` it leaves a backslash alone, so code and Windows paths
/// stay readable (a typed `\u{202e}` is therefore not told apart from an escape; claim paths, where that matters, use
/// `safe_line`). Display only: the stored message and the wire keep every character.
pub fn body_flat(s: &str) -> String {
    body_pieces(s).concat()
}

/// The characters of `body_flat(s)` as pieces: a character, or the whole `\u{..}` escape of one, so a view that cuts
/// the text can keep an escape whole (`whole_pieces`, #2352).
pub fn body_pieces(s: &str) -> Vec<String> {
    escaped_pieces(s, |c| hidden_format(c) && !body_keeps(c))
}

/// As many leading `pieces` as fit in `max` characters, and whether any was left out. A piece is never split.
pub(crate) fn whole_pieces(pieces: Vec<String>, max: usize) -> (String, bool) {
    let (mut out, mut len) = (String::new(), 0);
    for piece in pieces {
        len += piece.chars().count();
        if len > max {
            return (out, true);
        }
        out.push_str(&piece);
    }
    (out, false)
}

/// The marker that ends a cut `safe_clip` text (#1876). It starts with a bare backslash, which an escaped body never
/// holds (every literal backslash is written `\u{5c}`), so a cut text is never the same string as an uncut one that
/// ends in dots.
pub const CLIP_MARK: &str = "\\...";

/// `safe_line(s)` cut to at most `n` characters, a cut marked `CLIP_MARK`; an escape is kept whole or dropped, never
/// split.
pub fn safe_clip(s: &str, n: usize) -> String {
    let (mut out, mut len) = (String::new(), 0);
    for piece in safe_pieces(s) {
        let w = piece.chars().count();
        if len + w > n {
            out.push_str(CLIP_MARK);
            return out;
        }
        out.push_str(&piece);
        len += w;
    }
    out
}

/// Strip trailing slashes; the empty path becomes "/".
pub fn norm(p: &str) -> String {
    let t = p.trim_end_matches('/');
    if t.is_empty() {
        "/".into()
    } else {
        t.to_string()
    }
}

/// `norm` without allocating: the path without trailing slashes, `/` for the root. A byte loop, not
/// `trim_end_matches`, so the Kani proofs can cover it (#404).
fn trim_slashes(p: &str) -> &str {
    let bytes = p.as_bytes();
    let mut n = bytes.len();
    while n > 0 && bytes[n - 1] == b'/' {
        n -= 1;
    }
    if n == 0 { "/" } else { &p[..n] }
}

/// a overlaps b if either is a path-component prefix of the other. Byte-level and exact: the Kani proofs of #404 cover
/// this function. Claim paths are compared with `claim_overlaps`.
pub fn overlaps(a: &str, b: &str) -> bool {
    let (a, b) = (trim_slashes(a), trim_slashes(b));
    // `y` is under `x` when it continues with a `/` right after `x`; the root's prefix is the empty string
    let pre = |x: &str, y: &str| {
        let x = if x == "/" { "" } else { x };
        x == y || (y.starts_with(x) && y.as_bytes().get(x.len()) == Some(&b'/'))
    };
    pre(a, b) || pre(b, a)
}

/// `overlaps` on two claim paths (#1872): the invisible characters a claim may hold are not compared (`claim_key`), so
/// `src/a.rs<NBSP>` overlaps `src/a.rs`. An ASCII path is not copied. Every claim conflict check, wait chain, guard and
/// route goes through this; `overlaps` itself stays the plain function the Kani proofs cover, and `claim_key` is the
/// identity on ASCII, so the two agree there (a unit test pins it).
pub fn claim_overlaps(a: &str, b: &str) -> bool {
    overlaps(&claim_key(a), &claim_key(b))
}

/// The marker that ends a refusal audit target cut to `MAX_AUDIT_TARGET` (#1755).
/// It is pure ASCII and starts with a bare backslash. `audit_target` writes every backslash of a key as the escape
/// `\u{5c}`, and every other escape is `\u{..}` too, so an escaped body never contains a backslash that is not
/// followed by `u{`: no key can end with the marker by itself and a cut target is never byte-identical to an uncut one.
pub const TRUNCATED: &str = "\\...[truncated]";

/// The most bytes a shown value holds, marker included.
pub const MAX_AUDIT_TARGET: usize = 128;

/// Whether a character is shown as an escape in an audit target: everything but printable ASCII (letters, digits,
/// punctuation, the plain space), and the backslash itself (so a typed `\u{202e}` cannot pass for an escape). Real
/// policy keys are ASCII, so any other character is junk that must not render like a real key: invisible format
/// characters, fillers, tags, variation selectors, combining marks, other spaces, private-use, unassigned and
/// noncharacter code points are all escaped, not picked from a list.
fn needs_escape(c: char) -> bool {
    !(c.is_ascii_graphic() || c == ' ') || c == '\\'
}

/// A caller-supplied value as it may appear in text a person or a model reads: error text, a refusal, an audit target
/// (#1755, #1763, #1768). Every character that is not printable ASCII, and the backslash, is written as a `\u{..}`
/// escape, and what is longer than `MAX_AUDIT_TARGET` bytes is cut at a whole character or escape and ends with
/// `TRUNCATED`. The result is pure ASCII with no control character, so no name can steer a terminal, hide text with a
/// bidi or tag character, or flood a reader. A plain name of printable ASCII without a backslash (letters, digits,
/// punctuation, space) up to the cap comes back unchanged. This is the one helper for it: `store::area::audit_target`
/// is the same function.
///
/// The double quote is not escaped: an escaped quote would make the plain messages that carry quotes (serde and JSON
/// errors) hard to read. A message that puts a shown value between quotes therefore cannot tell where the value ends
/// if the value itself holds a quote. The value is still bounded plain ASCII, so what this costs is how a line reads,
/// not a terminal or a model being steered.
pub fn shown(value: impl AsRef<str>) -> String {
    let nk = value.as_ref();
    let room = MAX_AUDIT_TARGET - TRUNCATED.len();
    let mut out = String::new();
    // the length of `out` at the last piece boundary that still leaves room for the marker
    let mut cut = 0;
    for c in nk.chars() {
        if needs_escape(c) {
            out.push_str(&format!("\\u{{{:x}}}", c as u32));
        } else {
            out.push(c);
        }
        if out.len() <= room {
            cut = out.len();
        }
        if out.len() > MAX_AUDIT_TARGET {
            // the rest is not looked at, so a 100 KB key costs no more than a short one
            out.truncate(cut);
            out.push_str(TRUNCATED);
            return out;
        }
    }
    out
}

/// A value of a listing a person reads, such as a `klatch sessions` row (#2690): every control character (tab and
/// newline included, so a tab-separated row cannot be forged), every `hidden_format` character (bidi overrides,
/// zero-width and other format characters) and the backslash is written as a `\u{..}` escape; printable text of every
/// script is kept as it is and nothing is cut. Unlike [`shown`] it is not bounded and not pure ASCII, so it is for a
/// listing of values the person asked to see whole, never for an error or a message. The classification is
/// [`unshowable`], the one table of control and hidden characters.
pub fn shown_full(value: impl AsRef<str>) -> String {
    let mut out = String::new();
    for c in value.as_ref().chars() {
        if unshowable(c) || c == '\\' {
            out.push_str(&format!("\\u{{{:x}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// A path as it may appear in text a person reads (#1805): lossy UTF-8, then [`shown`]. `Path::display` writes control,
/// bidi and invisible characters as they are, so a path from a flag, an environment variable, a config or a file name
/// could set a terminal title or reorder the text that follows it. Every print of such a path goes through here. A plain
/// path comes back unchanged.
pub fn shown_path(path: &std::path::Path) -> String {
    shown(path.to_string_lossy())
}

/// Every string of 0 to 3 pieces drawn from `pieces` (multi-byte characters included).
#[cfg(test)]
pub(crate) fn short_strings(pieces: &[&str]) -> Vec<String> {
    let mut all = vec![String::new()];
    let mut layer = vec![String::new()];
    for _ in 0..3 {
        layer = layer
            .iter()
            .flat_map(|s| pieces.iter().map(move |p| format!("{s}{p}")))
            .collect();
        all.extend(layer.iter().cloned());
    }
    all
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "text_body_tests.rs"]
mod body_tests;

#[cfg(test)]
#[path = "text_confusable_tests.rs"]
mod confusable_tests;
