//! Just enough of JavaScript's strings and regular expressions, on UTF-16 code units, for the matcher
//! to read text exactly as the TypeScript one did.
//!
//! A pattern is a list of [`Step`]s. Each step lists every position it can end at, in the order a
//! backtracking engine tries them (greedy runs longest first, lazy runs shortest first, alternatives
//! left to right), so the first path through all steps is the match JavaScript finds. Lookarounds are
//! zero-width assertions. `\s`, `\d`, `trim` and the non-Unicode `i` flag follow ECMAScript, which is
//! why the text stays in UTF-16: a character class counts code units, as JavaScript does.

/// One step of a pattern: the positions it can end at from `at`, the one tried first leading.
pub(crate) type Step<'a> = Box<dyn Fn(&[u16], usize) -> Vec<usize> + 'a>;

pub(crate) fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub(crate) fn string(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

/// ECMAScript `\s`: white space and line terminators.
pub(crate) fn is_space(c: u16) -> bool {
    matches!(
        c,
        0x09..=0x0d | 0x20 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000 | 0xfeff
    )
}

/// ECMAScript `\d` without the `u` flag: ASCII digits only.
pub(crate) fn is_digit(c: u16) -> bool {
    (u16::from(b'0')..=u16::from(b'9')).contains(&c)
}

/// `[A-Za-z]`.
pub(crate) fn is_alpha(c: u16) -> bool {
    c < 128 && (c as u8).is_ascii_alphabetic()
}

/// `[a-z]`.
pub(crate) fn is_lower(c: u16) -> bool {
    c < 128 && (c as u8).is_ascii_lowercase()
}

pub(crate) fn has_digit(text: &[u16]) -> bool {
    text.iter().any(|&c| is_digit(c))
}

/// `String.prototype.trim`.
pub(crate) fn trim(text: &[u16]) -> &[u16] {
    let start = text.iter().position(|&c| !is_space(c)).unwrap_or(text.len());
    let end = text.iter().rposition(|&c| !is_space(c)).map_or(start, |i| i + 1);
    &text[start..end]
}

/// `String.prototype.toLowerCase`.
pub(crate) fn lower(text: &[u16]) -> Vec<u16> {
    units(&string(text).to_lowercase())
}

/// `str.includes(needle)`.
pub(crate) fn contains(hay: &[u16], needle: &[u16]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

/// ECMAScript's Canonicalize for a non-Unicode `i` pattern: the simple upper case, unless that takes
/// a non-ASCII unit to ASCII or to more than one unit.
pub(crate) fn canon(c: u16) -> u16 {
    if c < 128 {
        return u16::from((c as u8).to_ascii_uppercase());
    }
    let Some(ch) = char::from_u32(u32::from(c)) else {
        return c;
    };
    let mut upper = ch.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(one), None) if (128..=0xffff).contains(&u32::from(one)) => one as u16,
        _ => c,
    }
}

/// A class under the `i` flag: an ASCII letter also matches in its other case.
pub(crate) fn folded(pred: impl Fn(u16) -> bool + Copy) -> impl Fn(u16) -> bool + Copy {
    move |c| {
        pred(c)
            || (is_alpha(c) && {
                let b = c as u8;
                let other = if b.is_ascii_uppercase() {
                    b.to_ascii_lowercase()
                } else {
                    b.to_ascii_uppercase()
                };
                pred(u16::from(other))
            })
    }
}

/// `pred` matches the unit before `at`.
pub(crate) fn before(text: &[u16], at: usize, pred: impl Fn(u16) -> bool) -> bool {
    at > 0 && pred(text[at - 1])
}

/// `pred` matches the unit at `at`.
pub(crate) fn after(text: &[u16], at: usize, pred: impl Fn(u16) -> bool) -> bool {
    text.get(at).is_some_and(|&c| pred(c))
}

/// `(?<=[/\\]\s*)`: a slash, then only white space up to `at`.
pub(crate) fn slash_before(text: &[u16], at: usize) -> bool {
    let mut i = at;
    while i > 0 && is_space(text[i - 1]) {
        i -= 1;
    }
    before(text, i, is_slash)
}

/// `(?=\s*[/\\]\s*\d)`.
pub(crate) fn slash_digit_after(text: &[u16], at: usize) -> bool {
    let i = skip_spaces(text, at);
    after(text, i, is_slash) && after(text, skip_spaces(text, i + 1), is_digit)
}

pub(crate) fn skip_spaces(text: &[u16], mut at: usize) -> usize {
    while after(text, at, is_space) {
        at += 1;
    }
    at
}

pub(crate) fn is_slash(c: u16) -> bool {
    c == u16::from(b'/') || c == u16::from(b'\\')
}

/// `c` is one of `set`'s characters.
pub(crate) fn one_of(set: &'static str) -> impl Fn(u16) -> bool + Copy {
    move |c| set.encode_utf16().any(|s| s == c)
}

// ---------------------------------------------------------------------------
// Steps.
// ---------------------------------------------------------------------------

/// `[class]{min,max}`, greedy.
pub(crate) fn run<'a>(pred: impl Fn(u16) -> bool + 'a, min: usize, max: usize) -> Step<'a> {
    Box::new(move |text, at| {
        let mut n = 0;
        while n < max && after(text, at + n, &pred) {
            n += 1;
        }
        if n < min {
            Vec::new()
        } else {
            (min..=n).rev().map(|k| at + k).collect()
        }
    })
}

/// `[class]{min,max}?`, lazy.
pub(crate) fn lazy<'a>(pred: impl Fn(u16) -> bool + 'a, min: usize, max: usize) -> Step<'a> {
    Box::new(move |text, at| {
        let mut n = 0;
        while n < max && after(text, at + n, &pred) {
            n += 1;
        }
        if n < min {
            Vec::new()
        } else {
            (min..=n).map(|k| at + k).collect()
        }
    })
}

/// `\s*`.
pub(crate) fn spaces<'a>() -> Step<'a> {
    run(is_space, 0, usize::MAX)
}

/// A literal, compared code unit by code unit, case-folded under the `i` flag.
pub(crate) fn lit<'a>(word: Vec<u16>, fold: bool) -> Step<'a> {
    Box::new(move |text, at| {
        let Some(found) = text.get(at..at + word.len()) else {
            return Vec::new();
        };
        let same = if fold {
            found.iter().zip(&word).all(|(&a, &b)| canon(a) == canon(b))
        } else {
            found == word.as_slice()
        };
        if same { vec![at + word.len()] } else { Vec::new() }
    })
}

pub(crate) fn lit_str<'a>(word: &str, fold: bool) -> Step<'a> {
    lit(units(word), fold)
}

/// A zero-width assertion: a lookahead, a lookbehind or an anchor.
pub(crate) fn assert<'a>(pred: impl Fn(&[u16], usize) -> bool + 'a) -> Step<'a> {
    Box::new(move |text, at| if pred(text, at) { vec![at] } else { Vec::new() })
}

/// `(?:x)?`, greedy.
pub(crate) fn opt(step: Step<'_>) -> Step<'_> {
    Box::new(move |text, at| {
        let mut ends = step(text, at);
        ends.push(at);
        ends
    })
}

/// `x|y|…`.
pub(crate) fn alt(steps: Vec<Step<'_>>) -> Step<'_> {
    Box::new(move |text, at| steps.iter().flat_map(|step| step(text, at)).collect())
}

/// `(?:x y …)`: every way through, in order.
pub(crate) fn seq(steps: Vec<Step<'_>>) -> Step<'_> {
    Box::new(move |text, at| {
        let mut ends = Vec::new();
        seq_ends(&steps, text, at, &mut ends);
        ends
    })
}

fn seq_ends(steps: &[Step<'_>], text: &[u16], at: usize, out: &mut Vec<usize>) {
    match steps.split_first() {
        None => out.push(at),
        Some((first, rest)) => {
            for end in first(text, at) {
                seq_ends(rest, text, end, out);
            }
        }
    }
}

/// `(?:x)+`, greedy.
pub(crate) fn plus(step: Step<'_>) -> Step<'_> {
    Box::new(move |text, at| {
        let mut ends = Vec::new();
        for end in step(text, at) {
            if end > at {
                star_ends(&step, text, end, &mut ends);
            }
        }
        ends
    })
}

fn star_ends(step: &Step<'_>, text: &[u16], at: usize, out: &mut Vec<usize>) {
    for end in step(text, at) {
        if end > at {
            star_ends(step, text, end, out);
        }
    }
    out.push(at);
}

/// `d{1,3}(?:sep d{3})+`: a number with thousands separators.
pub(crate) fn grouped<'a>(digit: impl Fn(u16) -> bool + Copy + 'a, sep: impl Fn(u16) -> bool + 'a) -> Step<'a> {
    seq(vec![
        run(digit, 1, 3),
        plus(seq(vec![run(sep, 1, 1), run(digit, 3, 3)])),
    ])
}

// ---------------------------------------------------------------------------
// Matching.
// ---------------------------------------------------------------------------

/// Where each step of a match began and ended: step `i` matched `bounds[i]..bounds[i + 1]`.
pub(crate) struct Match {
    bounds: Vec<usize>,
}

impl Match {
    pub(crate) fn start(&self) -> usize {
        self.bounds[0]
    }

    pub(crate) fn end(&self) -> usize {
        self.bounds[self.bounds.len() - 1]
    }

    /// What step `i` matched, or None when it matched nothing (an optional group left out).
    pub(crate) fn group<'t>(&self, text: &'t [u16], step: usize) -> Option<&'t [u16]> {
        let (from, to) = (self.bounds[step], self.bounds[step + 1]);
        (to > from).then(|| &text[from..to])
    }
}

/// The first path through `steps` from `at`, as a backtracking engine finds it.
pub(crate) fn match_at(text: &[u16], at: usize, steps: &[Step<'_>]) -> Option<Match> {
    fn path(steps: &[Step<'_>], text: &[u16], at: usize, bounds: &mut Vec<usize>) -> bool {
        bounds.push(at);
        let Some((first, rest)) = steps.split_first() else {
            return true;
        };
        let depth = bounds.len();
        for end in first(text, at) {
            if path(rest, text, end, bounds) {
                return true;
            }
            bounds.truncate(depth);
        }
        bounds.pop();
        false
    }
    let mut bounds = Vec::with_capacity(steps.len() + 1);
    path(steps, text, at, &mut bounds).then_some(Match { bounds })
}

/// `RegExp.prototype.exec`: the leftmost match.
pub(crate) fn exec(text: &[u16], steps: &[Step<'_>]) -> Option<Match> {
    (0..=text.len()).find_map(|at| match_at(text, at, steps))
}

/// `RegExp.prototype.test`.
pub(crate) fn test(text: &[u16], steps: &[Step<'_>]) -> bool {
    exec(text, steps).is_some()
}

/// `String.prototype.matchAll` with the `g` flag.
pub(crate) fn exec_all(text: &[u16], steps: &[Step<'_>]) -> Vec<Match> {
    let mut found = Vec::new();
    let mut at = 0;
    while at <= text.len() {
        match (at..=text.len()).find_map(|start| match_at(text, start, steps)) {
            Some(m) => {
                at = if m.end() > m.start() { m.end() } else { m.end() + 1 };
                found.push(m);
            }
            None => break,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digits<'a>() -> Step<'a> {
        run(is_digit, 1, usize::MAX)
    }

    #[test]
    fn greedy_runs_back_off_for_what_follows() {
        let text = units("12345x");
        let steps = [run(is_digit, 1, 6), lit_str("5x", false)];
        let m = exec(&text, &steps).unwrap();
        assert_eq!(string(m.group(&text, 0).unwrap()), "1234");
    }

    #[test]
    fn lazy_runs_take_the_least() {
        let text = units("ab12");
        let steps = [lazy(|c| !is_digit(c), 0, 12), digits()];
        let m = exec(&text, &steps).unwrap();
        assert_eq!((m.start(), m.bounds[1]), (0, 2));
    }

    #[test]
    fn grouped_numbers_try_more_groups_first() {
        let text = units("1,200,300");
        let m = exec(&text, &[grouped(is_digit, one_of(","))]).unwrap();
        assert_eq!(m.end(), 9);
        let short = exec(
            &text,
            &[grouped(is_digit, one_of(",")), assert(|t, at| at == t.len() - 4)],
        )
        .unwrap();
        assert_eq!(short.end(), 5);
    }

    #[test]
    fn match_all_moves_past_each_match() {
        let text = units("1/2 3/4");
        let steps = [digits(), lit_str("/", false), digits()];
        let found: Vec<_> = exec_all(&text, &steps).iter().map(|m| (m.start(), m.end())).collect();
        assert_eq!(found, [(0, 3), (4, 7)]);
    }

    #[test]
    fn js_whitespace_and_case() {
        assert!(is_space(0xfeff) && !is_space(0x85));
        assert_eq!(string(trim(&units("\u{feff} a b\u{a0}"))), "a b");
        assert_eq!(canon(u16::from(b'a')), u16::from(b'A'));
        // The Kelvin sign and the long s never fold onto ASCII.
        assert_ne!(canon(0x212a), canon(u16::from(b'k')));
        assert_ne!(canon(0x017f), canon(u16::from(b's')));
        assert_eq!(canon(0xe9), 0xc9);
        assert!(folded(one_of("x"))(u16::from(b'X')));
        assert!(slash_before(&units("a /  "), 5));
        assert!(slash_digit_after(&units(" / 3"), 0));
    }
}
