//! Turns OCR text from a screenshot into suggested readings. A port of `shared/src/connectors/ocr-match.ts`.
//!
//! Nothing is trusted on its own: a "value / cap" fraction only counts when the cap is one of the
//! player's own resources, a number only counts beside a label, and every suggestion carries a
//! confidence so the sheet can ask before anything is saved.
//!
//! A blank line separates two snipped regions. A HUD often sets a label apart from its number ("Daily
//! Training" over "500/500"): a label line with no digits borrows the value on the line beside it,
//! never from another region.
//!
//! Text is read as UTF-16 with JavaScript's own rules (see [`pattern`]), so every line reads exactly as
//! it did in TypeScript, down to which of two overlapping numbers a pattern takes.

mod pattern;

use std::collections::HashMap;
use std::hash::Hash;

use serde::{Deserialize, Serialize};

use crate::model::{Cadence, EventProgress, EventType, Game, GameEvent, Resource, Task, TaskMode};
use crate::presets::{PRESETS, preset, preset_for_game};
use pattern::{
    Step, after, alt, assert, before, contains, exec, exec_all, folded, grouped, has_digit, is_alpha, is_digit,
    is_lower, is_slash, is_space, lazy, lit, lit_str, lower, match_at, one_of, opt, run, seq, skip_spaces,
    slash_before, slash_digit_after, spaces, string, test, trim, units,
};

// ---------------------------------------------------------------------------
// Public shapes.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OcrConfidence {
    Low,
    Medium,
    High,
}

impl OcrConfidence {
    /// One step less sure: a value read from the line above its label.
    fn lowered(self) -> Self {
        if self == Self::High { Self::Medium } else { self }
    }
}

/// One word an OCR pass placed: left, top, right and bottom edges. Windows passes give the region's own
/// pixels; the Android `mlkit` pass gives fractions of the image, from 0 to 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OcrWordBox {
    pub text: String,
    pub l: f64,
    pub t: f64,
    pub r: f64,
    pub b: f64,
}

/// One way a region was read: as captured, upscaled twice, as bright text on white, or a window's top
/// band (Windows OCR), or by ML Kit's on-device text recognition (Android).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OcrPassName {
    #[serde(rename = "raw1x")]
    Raw1x,
    #[serde(rename = "raw2x")]
    Raw2x,
    #[serde(rename = "bright2x")]
    Bright2x,
    #[serde(rename = "topBand2x")]
    TopBand2x,
    #[serde(rename = "mlkit")]
    Mlkit,
}

impl OcrPassName {
    pub fn name(self) -> &'static str {
        match self {
            Self::Raw1x => "raw1x",
            Self::Raw2x => "raw2x",
            Self::Bright2x => "bright2x",
            Self::TopBand2x => "topBand2x",
            Self::Mlkit => "mlkit",
        }
    }
}

/// One reading of one region. A pass covers a single region (`region`, 0 when missing or negative), so
/// its `lines` never hold the empty separator between regions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OcrPass {
    pub name: OcrPassName,
    pub lines: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<OcrWordBox>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<i64>,
}

/// What a region was taken from: a snipped area, a whole game window, an image file, a camera or a share.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OcrCapture {
    Snip,
    Window,
    File,
    Camera,
    Share,
}

/// Read by a rule that guesses past an OCR slip, so it is only ever as sure as the rule allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OcrReadingRule {
    /// A HUD glyph glued onto the cap ("80/2000" for 80/200 and a "+" read as 0).
    GluedGlyph,
    /// A bare number beside the bar on its row, read as the bar's reserve (WuWa's Waveplate Crystals).
    ReserveBesideBar,
}

/// `Value` reads the main bar; `Reserve` reads its overflow store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OcrField {
    Value,
    Reserve,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrReadingCandidate {
    pub resource_id: String,
    pub resource_name: String,
    pub field: OcrField,
    pub value: u64,
    /// The cap the reading was matched against.
    pub cap: f64,
    pub confidence: OcrConfidence,
    /// The OCR line it came from, for showing the player.
    pub line: String,
    /// Set when a guessing rule read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<OcrReadingRule>,
}

/// `Done` ticks the task off; `Count` sets its progress to `count_done`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OcrTaskAction {
    Done,
    Count,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrTaskCandidate {
    pub task_id: String,
    pub task_name: String,
    pub cadence: Cadence,
    pub mode: TaskMode,
    pub action: OcrTaskAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_done: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_target: Option<u64>,
    pub confidence: OcrConfidence,
    pub line: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OcrSavingsField {
    Currency,
    Tickets,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrSavingsCandidate {
    pub field: OcrSavingsField,
    pub label: String,
    pub value: u64,
    pub confidence: OcrConfidence,
    pub line: String,
}

/// Progress on a timeline endgame cycle (Spiral Abyss, Memory of Chaos, Shiyu Defense…) read from a screenshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrEventCandidate {
    pub event_id: String,
    pub event_name: String,
    /// `Done` for a full clear, else `Partial`; never `None`.
    pub progress: EventProgress,
    /// The stars or stage the screen showed (33 of 36 stars, Act 9 of 10), when it showed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts_done: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts_total: Option<u64>,
    /// What was read, for the sheet: "36/36 ★", "Act 10", "Rank S".
    pub detail: String,
    pub line: String,
    pub confidence: OcrConfidence,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OcrScreenshotMatches {
    pub readings: Vec<OcrReadingCandidate>,
    pub tasks: Vec<OcrTaskCandidate>,
    pub savings: Vec<OcrSavingsCandidate>,
    pub events: Vec<OcrEventCandidate>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct OcrScreenshotContext<'a> {
    pub game: Option<&'a Game>,
    pub resources: &'a [Resource],
    pub tasks: &'a [Task],
    /// Timeline events; the game's live cycle events take endgame progress.
    pub events: &'a [GameEvent],
    /// When the screenshot was taken (epoch ms), to pick the cycle it shows. Defaults to now.
    pub observed_at: Option<i64>,
    /// What the text was read from. A whole game window holds stray text anywhere, so rules that read
    /// a bare number or a bare HUD label wait for its top band or a clean bar there.
    pub capture: Option<OcrCapture>,
    /// Which pass of the capture this text is.
    pub pass: Option<OcrPassName>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct OcrScreenshotInput<'a> {
    /// The primary reading, one empty line between regions.
    pub lines: &'a [String],
    /// Other readings of the same regions; a region with passes is read from them alone.
    pub passes: &'a [OcrPass],
    /// How each region was captured, by region index.
    pub captures: &'a [Option<OcrCapture>],
}

/// Everything a screenshot may show, for guessing which game it is.
#[derive(Clone, Copy, Debug, Default)]
pub struct OcrInferContext<'a> {
    pub games: &'a [Game],
    pub resources: &'a [Resource],
    pub tasks: &'a [Task],
    pub events: &'a [GameEvent],
    pub observed_at: Option<i64>,
}

// ---------------------------------------------------------------------------
// Text helpers.
// ---------------------------------------------------------------------------

type Text = Vec<u16>;

fn join(a: &[u16], b: &[u16]) -> Text {
    let mut out = Vec::with_capacity(a.len() + b.len() + 1);
    out.extend_from_slice(a);
    out.push(u16::from(b' '));
    out.extend_from_slice(b);
    out
}

/// `(?<![a-z])word(?![a-z])` on lower-cased text.
fn includes_word(lower_text: &[u16], word: &str) -> bool {
    let word = lower(&units(word));
    (0..=lower_text.len().saturating_sub(word.len())).any(|at| {
        lower_text.get(at..at + word.len()) == Some(word.as_slice())
            && !before(lower_text, at, is_lower)
            && !after(lower_text, at + word.len(), is_lower)
    })
}

/// Letters and digits only, so "Spiral  Abyss:" and "SpiralAbyss" read alike.
fn compact(text: &[u16]) -> Text {
    lower(text)
        .into_iter()
        .filter(|&c| is_lower(c) || is_digit(c))
        .collect()
}

fn compact_str(text: &str) -> Text {
    compact(&units(text))
}

/// `[\dOolI|]`: a digit, or a letter OCR reads for one.
fn ocr_digit(c: u16) -> bool {
    is_digit(c) || one_of("OolI|")(c)
}

/// `[\dOolI]`.
fn ocr_digit_plain(c: u16) -> bool {
    is_digit(c) || one_of("OolI")(c)
}

/// `[,.   ]`: a thousands separator.
fn thousands(c: u16) -> bool {
    one_of(",.\u{a0}\u{202f} ")(c)
}

/// A stray HUD icon read as one letter before a number. Never v (v2/3 is a version), and never the
/// letters OCR uses for digits.
fn glyph(c: u16) -> bool {
    is_alpha(c) && !matches!(c as u8, b'I' | b'O' | b'V' | b'l' | b'o' | b'v')
}

/// `[\dOolI]{1,3}(?:[,.   ][\dOolI]{3})+|[\dOolI]{1,9}`: a whole number and its O/l slips.
fn number_token<'a>(fold: bool) -> Step<'a> {
    if fold {
        alt(vec![
            grouped(folded(ocr_digit_plain), thousands),
            run(folded(ocr_digit_plain), 1, 9),
        ])
    } else {
        alt(vec![grouped(ocr_digit_plain, thousands), run(ocr_digit_plain, 1, 9)])
    }
}

/// OCR misreads of digits, fixed only inside a number so words are never rewritten.
fn fraction_digits(token: &[u16]) -> Option<u64> {
    if !has_digit(token) {
        return None;
    }
    let mut value = 0u64;
    let mut count = 0;
    for &c in token.iter().filter(|&&c| !thousands(c)) {
        let digit = match c {
            c if is_digit(c) => u64::from(c - u16::from(b'0')),
            c if one_of("Oo")(c) => 0,
            c if one_of("Il|")(c) => 1,
            _ => return None,
        };
        value = value * 10 + digit;
        count += 1;
        if count > 6 {
            return None;
        }
    }
    (count > 0).then_some(value)
}

/// A number beside a label: its separators dropped and O/l slips fixed.
fn savings_number(token: &[u16]) -> Option<u64> {
    if !has_digit(token) {
        return None;
    }
    let mut value = 0u64;
    for &c in token.iter().filter(|&&c| !thousands(c)) {
        let digit = match c {
            c if is_digit(c) => u64::from(c - u16::from(b'0')),
            c if one_of("Oo")(c) => 0,
            c if one_of("Il")(c) => 1,
            _ => return None,
        };
        value = value.saturating_mul(10).saturating_add(digit);
    }
    Some(value)
}

fn as_cap(n: u64) -> f64 {
    n as f64
}

// ---------------------------------------------------------------------------
// Numbers: fractions, numbers beside a label, bare numbers.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Fraction {
    value: u64,
    total: u64,
    /// Read past a stray glyph before the number: trusted only against a known cap or target.
    glyph: bool,
}

/// A total read past one glyph glued on its end: "80/2000" as 80/200, or "80/200Q".
#[derive(Clone, Copy, Debug)]
struct Glued {
    value: u64,
    /// The total as OCR read it, glyph and all; None when the glyph is a letter.
    total: Option<u64>,
    /// The total without the glyph.
    cap: u64,
}

/// One slash in a line: where it starts, its readings grouped thousands first, and its glued readings.
struct FractionMatch {
    index: usize,
    fractions: Vec<Fraction>,
    glued: Vec<Glued>,
}

/// Never inside a word (level2/3), a chain (2026/11/24) or a date with a time (11/24 04:00). A "Q"
/// glued on the total is captured apart: it is a HUD glyph, read only by the glued-glyph rule.
fn fraction_pattern<'a>() -> Vec<Step<'a>> {
    let number = || alt(vec![grouped(ocr_digit, thousands), run(ocr_digit, 1, 6)]);
    vec![
        assert(|t, at| !before(t, at, |c| is_alpha(c) || is_digit(c) || one_of("|,.")(c))),
        assert(|t, at| !slash_before(t, at)),
        opt(run(glyph, 1, 1)),
        number(),
        spaces(),
        run(is_slash, 1, 1),
        spaces(),
        number(),
        opt(lit_str("Q", false)),
        assert(|t, at| {
            !(after(t, at, |c| is_alpha(c) || is_digit(c) || c == u16::from(b'|'))
                || (after(t, at, one_of(",.")) && after(t, at + 1, is_digit))
                || slash_digit_after(t, at)
                || time_after(t, at))
        }),
    ]
}

/// `(?=\s+\d{1,2}:\d{2})`.
fn time_after(t: &[u16], at: usize) -> bool {
    let i = skip_spaces(t, at);
    i > at
        && [2, 1].into_iter().any(|n| {
            (i..i + n).all(|k| after(t, k, is_digit))
                && t.get(i + n) == Some(&u16::from(b':'))
                && after(t, i + n + 1, is_digit)
                && after(t, i + n + 2, is_digit)
        })
}

/// A token and, when a plain space split it, the part touching the slash ("Lv 80 145/200").
fn space_variants(token: &[u16], keep_last: bool) -> Vec<&[u16]> {
    let parts: Vec<&[u16]> = token.split(|&c| c == u16::from(b' ')).collect();
    if parts.len() == 1 {
        return vec![token];
    }
    vec![token, if keep_last { parts[parts.len() - 1] } else { parts[0] }]
}

/// A total's digits without one glued glyph on its end (0, O, o or a captured Q).
fn glued_stem(right: &[u16], suffix: bool) -> Option<&[u16]> {
    // Only a plain run of digits: "2,400" is grouped thousands, not a glyph.
    if right.is_empty() || !right.iter().all(|&c| ocr_digit(c)) {
        return None;
    }
    let stem = if suffix {
        right
    } else if one_of("0Oo")(right[right.len() - 1]) {
        &right[..right.len() - 1]
    } else {
        return None;
    };
    (stem.len() >= 3).then_some(stem)
}

fn fraction_matches(line: &[u16]) -> Vec<FractionMatch> {
    let pattern = fraction_pattern();
    let mut out = Vec::new();
    for found in exec_all(line, &pattern) {
        let glyph = found.group(line, 2).is_some();
        // A letter glued on the total is never a plain reading.
        let suffix = found.group(line, 8).is_some();
        let (Some(left), Some(right)) = (found.group(line, 3), found.group(line, 7)) else {
            continue;
        };
        let mut lefts = space_variants(left, true);
        // A leading "|" is read as a 1 first, then as the HUD divider it often is ("Resin |145/200").
        let touching = lefts[lefts.len() - 1];
        if touching.first() == Some(&u16::from(b'|')) && after(touching, 1, ocr_digit_plain) {
            lefts.push(&touching[1..]);
        }
        let cap = glued_stem(right, suffix).and_then(fraction_digits);
        let mut fractions = Vec::new();
        let mut glued = Vec::new();
        for left in lefts {
            let Some(value) = fraction_digits(left) else { continue };
            if !suffix {
                for part in space_variants(right, false) {
                    if let Some(total) = fraction_digits(part).filter(|&total| total > 0) {
                        fractions.push(Fraction { value, total, glyph });
                    }
                }
            }
            if let Some(cap) = cap.filter(|&cap| cap > 0) {
                let total = if suffix { None } else { fraction_digits(right) };
                glued.push(Glued { value, total, cap });
            }
        }
        if !fractions.is_empty() || !glued.is_empty() {
            out.push(FractionMatch {
                index: found.start(),
                fractions,
                glued,
            });
        }
    }
    out
}

/// Every "value / total" in a line: one group per slash, its readings grouped thousands first.
fn line_fractions(line: &[u16]) -> Vec<Vec<Fraction>> {
    fraction_matches(line)
        .into_iter()
        .map(|found| found.fractions)
        .filter(|group| !group.is_empty())
        .collect()
}

/// A fraction that can be one of these bars: its main cap (overflow up to double), or its reserve.
fn bar_fraction(live: &[&Resource], fraction: &Fraction) -> bool {
    let total = as_cap(fraction.total);
    live.iter().any(|res| {
        (res.cap == total && fraction.value <= fraction.total * 2)
            || (res.reserve_cap > 0.0 && res.reserve_cap == total && fraction.value <= fraction.total)
    })
}

/// `[^A-Za-z\d/\\%:]`: an icon beside a bare number.
fn icon(c: u16) -> bool {
    !(is_alpha(c) || is_digit(c) || one_of("/\\%:")(c))
}

/// A line that is one whole number, with at most an icon beside it: "14,250", "×35", "◆ 1200".
fn bare_number(line: &[u16]) -> Option<u64> {
    let text = trim(line);
    let pattern = vec![
        run(icon, 0, 2),
        spaces(),
        opt(run(one_of("x×X"), 1, 1)),
        spaces(),
        number_token(false),
        spaces(),
        run(icon, 0, 2),
        assert(|t, at| at == t.len()),
    ];
    let found = match_at(text, 0, &pattern)?;
    savings_number(found.group(text, 4)?)
}

/// `\d{1,3}(?:[,.  ]\d{3})+|\d{1,6}`.
fn label_number<'a>() -> Step<'a> {
    alt(vec![grouped(is_digit, one_of(",.\u{a0}\u{202f}")), run(is_digit, 1, 6)])
}

/// A number written right next to the label, on either side; never half of a fraction.
fn number_beside_label(line: &[u16], label: &str) -> Option<u64> {
    let name = units(label);
    let after_label = vec![
        lit(name.clone(), true),
        lazy(|c| !is_digit(c) && c != u16::from(b'\n'), 0, 12),
        label_number(),
        assert(|t, at| !(after(t, at, is_digit) || (after(t, at, one_of(",.")) && after(t, at + 1, is_digit)))),
        assert(|t, at| !slash_digit_after(t, at)),
    ];
    if let Some(found) = exec(line, &after_label) {
        return savings_number(found.group(line, 2)?);
    }
    let before_label = vec![
        assert(|t, at| !slash_before(t, at)),
        assert(|t, at| !before(t, at, |c| is_digit(c) || one_of(",.")(c))),
        label_number(),
        spaces(),
        opt(run(folded(one_of(":x×")), 1, 1)),
        spaces(),
        lit(name, true),
    ];
    let found = exec(line, &before_label)?;
    savings_number(found.group(line, 2)?)
}

/// A savings label with every space as `\s+`, case-folded.
fn label_steps<'a>(label: &str) -> Step<'a> {
    let mut steps = Vec::new();
    for (i, word) in label.split(' ').enumerate() {
        if i > 0 {
            steps.push(run(is_space, 1, usize::MAX));
        }
        if !word.is_empty() {
            steps.push(lit_str(word, true));
        }
    }
    seq(steps)
}

/// A whole number beside the label, never one half of a fraction or a percentage.
fn number_beside_savings_label(line: &[u16], label: &str) -> Option<u64> {
    let after_label = vec![
        assert(|t, at| !before(t, at, is_alpha)),
        label_steps(label),
        assert(|t, at| !after(t, at, is_alpha)),
        spaces(),
        opt(run(folded(one_of(":×x*")), 1, 1)),
        spaces(),
        number_token(true),
        assert(|t, at| {
            !(after(t, at, folded(ocr_digit_plain))
                || after(t, skip_spaces(t, at), one_of("/\\%"))
                || after(t, at, is_alpha))
        }),
    ];
    let from_after = exec(line, &after_label).and_then(|found| savings_number(found.group(line, 6)?));
    if from_after.is_some() {
        return from_after;
    }
    let before_label = vec![
        assert(|t, at| !slash_before(t, at)),
        assert(|t, at| !before(t, at, folded(|c| ocr_digit_plain(c) || one_of(".,")(c) || is_alpha(c)))),
        number_token(true),
        spaces(),
        opt(run(folded(one_of("×x*:")), 1, 1)),
        spaces(),
        label_steps(label),
        assert(|t, at| !after(t, at, is_alpha)),
    ];
    let found = exec(line, &before_label)?;
    savings_number(found.group(line, 2)?)
}

// ---------------------------------------------------------------------------
// Labels, regions and split label/value pairs.
// ---------------------------------------------------------------------------

const GENERIC_RESERVE_LABELS: [&str; 6] = [
    "reserved",
    "backup",
    "waveplate crystal",
    "crystal",
    "photo paper",
    "essence",
];

/// Whether a line names this resource's overflow store, by its own label or a generic one.
fn mentions_reserve(line: &[u16], reserve_label: Option<&str>) -> bool {
    let lower_line = lower(line);
    if let Some(own) = reserve_label
        .map(|label| lower(trim(&units(label))))
        .filter(|own| !own.is_empty())
        && contains(&lower_line, &own)
    {
        return true;
    }
    GENERIC_RESERVE_LABELS
        .iter()
        .any(|label| contains(&lower_line, &units(label)))
}

/// Labels for a reserve number: its own, its bar's name with a reserve word, then the generic ones.
fn reserve_labels(res: &Resource) -> Vec<(String, OcrConfidence)> {
    let mut own: Vec<String> = Vec::new();
    let candidates = [
        res.reserve_label.clone(),
        Some(format!("Reserved {}", res.name)),
        Some(format!("Reserve {}", res.name)),
        Some(format!("Backup {}", res.name)),
    ];
    for label in candidates.into_iter().flatten() {
        let label = string(trim(&units(&label)));
        if !label.is_empty() && !own.contains(&label) {
            own.push(label);
        }
    }
    own.into_iter()
        .map(|label| (label, OcrConfidence::Medium))
        .chain(
            GENERIC_RESERVE_LABELS
                .iter()
                .map(|label| (label.to_string(), OcrConfidence::Low)),
        )
        .collect()
}

/// Words too common in resource names to tell two bars apart.
const NAME_STOPWORDS: [&str; 14] = [
    "original",
    "power",
    "charge",
    "supply",
    "the",
    "of",
    "and",
    "attempts",
    "hours",
    "stored",
    "defense",
    "character",
    "realm",
    "currency",
];

/// Whether the line names this resource or its reserve, by full name or a significant word of it.
fn resource_named(line: &[u16], res: &Resource) -> bool {
    let lower_line = lower(line);
    [Some(res.name.as_str()), res.reserve_label.as_deref()]
        .into_iter()
        .flatten()
        .filter(|name| !trim(&units(name)).is_empty())
        .any(|name| {
            if includes_word(&lower_line, &string(trim(&units(name)))) {
                return true;
            }
            let lowered = lower(&units(name));
            lowered.split(|&c| !(is_lower(c) || is_digit(c))).any(|word| {
                (word.len() >= 3 || (word.len() == 2 && word.iter().all(|&c| is_lower(c))))
                    && !NAME_STOPWORDS.contains(&string(word).as_str())
                    && includes_word(&lower_line, &string(word))
            })
        })
}

/// One snipped box of the screenshot. A label is never paired with a value from another box.
struct Region {
    lines: Vec<Text>,
    /// The line names something read here: a bar, a reserve, a task, a savings count or an endgame mode.
    labelled: Vec<bool>,
    /// The line holds a fraction whose total is a tracked cap, so it is that bar's reading.
    bar: Vec<bool>,
}

struct LabelIndex<'a> {
    resources: &'a [&'a Resource],
    tasks: &'a [&'a Task],
    savings: Vec<&'static str>,
    /// Endgame mode names, compacted.
    modes: Vec<Text>,
}

fn line_labelled(line: &[u16], index: &LabelIndex<'_>) -> bool {
    let lower_line = lower(line);
    let flat = compact(line);
    mentions_reserve(line, None)
        || index
            .resources
            .iter()
            .any(|res| resource_named(line, res) || mentions_reserve(line, res.reserve_label.as_deref()))
        || index.tasks.iter().any(|task| task_anchored(&lower_line, task))
        || index.savings.iter().any(|label| includes_word(&lower_line, label))
        || index.modes.iter().any(|name| contains(&flat, name))
}

fn ocr_regions(lines: &[Text], index: &LabelIndex<'_>) -> Vec<Region> {
    let mut groups: Vec<Vec<Text>> = vec![Vec::new()];
    for raw in lines {
        let line = trim(raw);
        let last = groups.len() - 1;
        if !line.is_empty() {
            groups[last].push(line.to_vec());
        } else if !groups[last].is_empty() {
            groups.push(Vec::new());
        }
    }
    groups
        .into_iter()
        .filter(|group| !group.is_empty())
        .map(|group| Region {
            labelled: group.iter().map(|line| line_labelled(line, index)).collect(),
            bar: group
                .iter()
                .map(|line| {
                    line_fractions(line)
                        .iter()
                        .any(|fractions| fractions.iter().any(|f| bar_fraction(index.resources, f)))
                })
                .collect(),
            lines: group,
        })
        .collect()
}

struct Paired {
    text: Text,
    /// The value sat on the line above the label, which is trusted one step less.
    above: bool,
}

/// A label line with no digits, joined with the value its HUD set on the next line ("Daily Training"
/// over "500/500"), or failing that the line before ("14,250" over "Stellar Jade"). The partner line
/// must hold no label of its own and no bar reading, and a value already under another label stays.
fn paired_text(region: &Region, i: usize, holds_value: impl Fn(&[u16]) -> bool) -> Option<Paired> {
    let line = &region.lines[i];
    if has_digit(line) {
        return None;
    }
    if let Some(below) = region.lines.get(i + 1)
        && !region.labelled[i + 1]
        && !region.bar[i + 1]
        && holds_value(below)
    {
        return Some(Paired {
            text: join(line, below),
            above: false,
        });
    }
    let above = i.checked_sub(1)?;
    if region.labelled[above] || region.bar[above] || !holds_value(&region.lines[above]) {
        return None;
    }
    if let Some(owner) = above.checked_sub(1)
        && region.labelled[owner]
        && !has_digit(&region.lines[owner])
    {
        return None;
    }
    Some(Paired {
        text: join(&region.lines[above], line),
        above: true,
    })
}

/// Keeps the most confident candidate per key, the first seen on a tie, in first-seen order.
struct Best<K, T> {
    index: HashMap<K, usize>,
    items: Vec<T>,
}

impl<K: Eq + Hash, T> Best<K, T> {
    fn new() -> Self {
        Self {
            index: HashMap::new(),
            items: Vec::new(),
        }
    }

    fn offer(&mut self, key: K, candidate: T, confidence: impl Fn(&T) -> OcrConfidence) {
        match self.index.get(&key) {
            Some(&at) => {
                if confidence(&candidate) > confidence(&self.items[at]) {
                    self.items[at] = candidate;
                }
            }
            None => {
                self.index.insert(key, self.items.len());
                self.items.push(candidate);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Bars and reserves.
// ---------------------------------------------------------------------------

/// Bar and reserve readings in OCR lines, against these resources.
pub fn match_ocr_readings<S: AsRef<str>>(lines: &[S], resources: &[Resource]) -> Vec<OcrReadingCandidate> {
    let lines: Vec<Text> = lines.iter().map(|line| units(line.as_ref())).collect();
    let live: Vec<&Resource> = resources.iter().filter(|res| !res.deleted).collect();
    let index = LabelIndex {
        resources: &live,
        tasks: &[],
        savings: all_savings_labels(None),
        modes: known_modes()
            .iter()
            .flat_map(|mode| mode.names.iter().map(|name| compact_str(name)))
            .collect(),
    };
    let rules = ReadingRules {
        disambiguate: false,
        glued: None,
        beside: false,
    };
    collect_readings(&ocr_regions(&lines, &index), &live, &rules)
}

/// How far bar matching may guess past what OCR read.
struct ReadingRules {
    /// Bars of one game sharing a cap: a line naming one of them rules the others out.
    disambiguate: bool,
    /// The glued-glyph rule, on for one game: these totals are real caps there (its own bars and its
    /// preset's), so a total among them is never a cap with a glyph glued on.
    glued: Option<Vec<f64>>,
    /// The reserve-beside-bar rule: WuWa's HUD sets Waveplate Crystals as a bare number left of the bar.
    beside: bool,
}

/// Glued totals are only read against caps this large: a small cap ("5" in "3/50") is too easy to fake.
const GLUED_MIN_CAP: u64 = 100;

fn collect_readings(regions: &[Region], live: &[&Resource], rules: &ReadingRules) -> Vec<OcrReadingCandidate> {
    let mut found: Vec<OcrReadingCandidate> = Vec::new();
    let names_bar = |text: &[u16]| {
        live.iter()
            .any(|res| resource_named(text, res) || mentions_reserve(text, res.reserve_label.as_deref()))
    };

    for region in regions {
        for (i, line) in region.lines.iter().enumerate() {
            // A bar named on the line above its unlabelled number ("Reserved Trailblaze Power" over "1,200/2,400").
            let context = match i.checked_sub(1).map(|j| &region.lines[j]) {
                Some(prev) if !has_digit(prev) && names_bar(prev) && !names_bar(line) => join(prev, line),
                _ => line.clone(),
            };
            let context_line = string(&context);

            for fraction_match in fraction_matches(line) {
                let plain = fraction_match.fractions.iter().find(|f| bar_fraction(live, f));
                let glued = if plain.is_some() {
                    None
                } else {
                    glued_bar(live, &fraction_match, rules.glued.as_deref())
                };
                let (value, cap) = match (plain, glued) {
                    (Some(plain), _) => (plain.value, plain.total),
                    (None, Some(glued)) => (glued.value, glued.cap),
                    (None, None) => continue,
                };
                let rule = glued.map(|_| OcrReadingRule::GluedGlyph);
                let cap_f = as_cap(cap);
                // Bars of one game sharing a cap: when the line names one of them, the others are not it.
                let named: Vec<&Resource> = if rules.disambiguate {
                    live.iter()
                        .copied()
                        .filter(|res| (res.cap == cap_f || res.reserve_cap == cap_f) && resource_named(&context, res))
                        .collect()
                } else {
                    Vec::new()
                };
                let allowed = |res: &Resource| {
                    named.is_empty()
                        || named.iter().any(|other| std::ptr::eq(*other, res))
                        || !named.iter().any(|other| other.game_id == res.game_id)
                };
                let mut bars: Vec<&Resource> = Vec::new();
                for res in live.iter().copied() {
                    if res.cap != cap_f || !allowed(res) {
                        continue;
                    }
                    // Over the cap is real for overflow stores, but not by more than double. A glued
                    // glyph is a guess, never surer than low.
                    let confidence = if glued.is_some() {
                        OcrConfidence::Low
                    } else if value <= cap {
                        OcrConfidence::High
                    } else if value <= cap * 2 {
                        OcrConfidence::Medium
                    } else {
                        continue;
                    };
                    bars.push(res);
                    found.push(OcrReadingCandidate {
                        resource_id: res.id.clone(),
                        resource_name: res.name.clone(),
                        field: OcrField::Value,
                        value,
                        cap: cap_f,
                        confidence,
                        line: context_line.clone(),
                        rule,
                    });
                }
                if rules.beside {
                    let confidence = if glued.is_some() {
                        OcrConfidence::Low
                    } else {
                        OcrConfidence::Medium
                    };
                    found.extend(reserves_beside(
                        &line[..fraction_match.index],
                        &bars,
                        &context_line,
                        confidence,
                    ));
                }
                // A guessed total is a main bar's cap, never a reserve's.
                if glued.is_some() {
                    continue;
                }
                // The same fraction can be an overflow store read against its own cap. Trusted when the
                // line names the store, or when no main bar shares that cap.
                for res in live.iter().copied() {
                    if res.reserve_cap <= 0.0
                        || cap_f != res.reserve_cap
                        || as_cap(value) > res.reserve_cap
                        || !allowed(res)
                    {
                        continue;
                    }
                    let store_named = mentions_reserve(&context, res.reserve_label.as_deref());
                    if !store_named && live.iter().any(|other| other.cap == cap_f) {
                        continue;
                    }
                    found.push(OcrReadingCandidate {
                        resource_id: res.id.clone(),
                        resource_name: res.name.clone(),
                        field: OcrField::Reserve,
                        value,
                        cap: cap_f,
                        confidence: if store_named {
                            OcrConfidence::High
                        } else {
                            OcrConfidence::Medium
                        },
                        line: context_line.clone(),
                        rule: None,
                    });
                }
            }

            let mut texts = vec![Paired {
                text: context.clone(),
                above: false,
            }];
            if let Some(pair) = paired_text(region, i, |text| bare_number(text).is_some()) {
                texts.push(pair);
            }
            for res in live.iter().copied() {
                if res.reserve_cap <= 0.0 {
                    continue;
                }
                let labels = reserve_labels(res);
                for Paired { text, above } in &texts {
                    for (label, confidence) in &labels {
                        let Some(value) = number_beside_label(text, label) else {
                            continue;
                        };
                        if as_cap(value) > res.reserve_cap {
                            continue;
                        }
                        found.push(OcrReadingCandidate {
                            resource_id: res.id.clone(),
                            resource_name: res.name.clone(),
                            field: OcrField::Reserve,
                            value,
                            cap: res.reserve_cap,
                            confidence: if *above { confidence.lowered() } else { *confidence },
                            line: string(text),
                            rule: None,
                        });
                        break;
                    }
                }
            }
        }
    }

    // One suggestion per resource and field: the most confident, then the first seen.
    let mut best = Best::new();
    for candidate in found {
        best.offer((candidate.resource_id.clone(), candidate.field), candidate, |c| {
            c.confidence
        });
    }
    let mut readings = best.items;
    readings.sort_by_key(|reading| std::cmp::Reverse(reading.confidence));
    readings
}

/// The bar a glued glyph hides ("80/2000" as 80 of the 200 Resin cap): only when the total as read is
/// no real cap here, the cap without the glyph is a bar's own and at least `GLUED_MIN_CAP`, and the
/// value fits it.
fn glued_bar(live: &[&Resource], found: &FractionMatch, blocked: Option<&[f64]>) -> Option<Glued> {
    let blocked = blocked?;
    if found.fractions.iter().any(|f| blocked.contains(&as_cap(f.total))) {
        return None;
    }
    found.glued.iter().copied().find(|g| {
        g.total.is_none_or(|total| !blocked.contains(&as_cap(total)))
            && g.cap >= GLUED_MIN_CAP
            && g.value <= g.cap
            && live.iter().any(|res| res.cap == as_cap(g.cap))
    })
}

/// The reserve a bare number left of its bar shows ("388   61/240"), for bars that have one.
fn reserves_beside(
    before_bar: &[u16],
    bars: &[&Resource],
    line: &str,
    confidence: OcrConfidence,
) -> Vec<OcrReadingCandidate> {
    // "388   61/240": a bare number in its own column right before the bar, at the start of the row.
    let three_spaces = || run(|c| c == u16::from(b' '), 3, 3);
    let pattern = vec![
        alt(vec![assert(|_, at| at == 0), three_spaces()]),
        run(is_digit, 1, 3),
        three_spaces(),
        assert(|t, at| at == t.len()),
    ];
    let Some(value) = exec(before_bar, &pattern).and_then(|found| savings_number(found.group(before_bar, 1)?)) else {
        return Vec::new();
    };
    bars.iter()
        .filter(|res| res.reserve_cap > 0.0 && as_cap(value) <= res.reserve_cap)
        .map(|res| OcrReadingCandidate {
            resource_id: res.id.clone(),
            resource_name: res.name.clone(),
            field: OcrField::Reserve,
            value,
            cap: res.reserve_cap,
            confidence,
            line: line.to_string(),
            rule: Some(OcrReadingRule::ReserveBesideBar),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Tasks.
// ---------------------------------------------------------------------------

/// Extra anchors for preset rows whose in-game wording differs from the task name.
const TASK_ALIASES: [(&str, &[&str]); 28] = [
    ("genshin-commissions", &["daily commission"]),
    ("genshin-weekly-bosses", &["weekly boss", "half-cost"]),
    ("hsr-daily-training", &["daily training"]),
    (
        "hsr-universe",
        &[
            "weekly points",
            "divergent universe",
            "simulated universe",
            "currency wars",
        ],
    ),
    ("hsr-echo-of-war", &["echo of war"]),
    ("zzz-engagement", &["daily engagement", "errand"]),
    ("zzz-ridu", &["ridu weekly"]),
    ("zzz-notorious-hunt", &["notorious hunt"]),
    ("wuwa-daily-activity", &["daily activity", "activity points"]),
    ("wuwa-weekly-boss", &["weekly challenge"]),
    ("wuwa-toa", &["tower of adversity", "hazard zone"]),
    ("wuwa-whimpering-wastes", &["whimpering wastes"]),
    ("nte-daily-quests", &["participation", "daily quests"]),
    ("nte-anomaly-pilgrimage", &["anomaly pilgrimage"]),
    ("lads-daily-agenda", &["daily agenda"]),
    ("lads-weekly-agenda", &["weekly agenda"]),
    ("lads-supply-claims", &["supply claim"]),
    ("uma-daily-missions", &["daily mission"]),
    ("uma-daily-race", &["daily race"]),
    ("uma-guest-legacies", &["guest legac"]),
    ("nikke-daily-missions", &["daily mission"]),
    ("nikke-weekly-missions", &["weekly mission"]),
    ("nikke-rookie-arena", &["rookie arena", "rookies arena"]),
    ("nikke-interception", &["interception"]),
    ("endfield-daily-activity", &["daily activity", "activity points"]),
    ("endfield-swordmancy", &["swordmancy"]),
    ("endfield-weekly-routine", &["weekly routine"]),
    ("crumble-daily-missions", &["daily mission"]),
];

/// `[A-Za-z0-9_]`, for `\b`.
fn is_word(c: u16) -> bool {
    is_alpha(c) || is_digit(c) || c == u16::from(b'_')
}

/// The task's own name without its ×N suffix or note: "Daily Commissions ×4" → "daily commissions".
fn clean_task_name(name: &str) -> Text {
    let text = units(name);
    // `\([^)]*\)` → " ".
    let mut unnoted = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] == u16::from(b'(')
            && let Some(close) = text[i + 1..].iter().position(|&c| c == u16::from(b')'))
        {
            unnoted.push(u16::from(b' '));
            i += close + 2;
            continue;
        }
        unnoted.push(text[i]);
        i += 1;
    }
    // `[×x]\s*\d+\b` (case-insensitive) → " ".
    let mut uncounted = Vec::with_capacity(unnoted.len());
    let mut i = 0;
    while i < unnoted.len() {
        if folded(one_of("×x"))(unnoted[i]) {
            let digits = skip_spaces(&unnoted, i + 1);
            let mut end = digits;
            while after(&unnoted, end, is_digit) {
                end += 1;
            }
            if end > digits && !after(&unnoted, end, is_word) {
                uncounted.push(u16::from(b' '));
                i = end;
                continue;
            }
        }
        uncounted.push(unnoted[i]);
        i += 1;
    }
    let head = uncounted.split(|&c| one_of(":/")(c)).next().unwrap_or_default();
    lower(trim(&collapse_spaces(head)))
}

/// `text.replace(/\s+/g, ' ')`.
fn collapse_spaces(text: &[u16]) -> Text {
    let mut out = Vec::with_capacity(text.len());
    let mut in_space = false;
    for &c in text {
        if is_space(c) {
            if !in_space {
                out.push(u16::from(b' '));
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// `text.replace(/e?s$/, '')`.
fn strip_plural(text: &[u16]) -> &[u16] {
    let es = units("es");
    text.strip_suffix(es.as_slice())
        .or_else(|| text.strip_suffix(&es[1..]))
        .unwrap_or(text)
}

/// Whether the line names the task, by its own name (plural either way) or a preset alias.
fn task_anchored(lower_line: &[u16], task: &Task) -> bool {
    let clean = clean_task_name(&task.name);
    if clean.len() >= 4 {
        let stem = strip_plural(&clean).to_vec();
        let pattern = vec![
            assert(|t, at| !before(t, at, is_lower)),
            lit(stem, false),
            opt(seq(vec![opt(lit_str("e", false)), lit_str("s", false)])),
            assert(|t, at| !after(t, at, is_lower)),
        ];
        if test(lower_line, &pattern) {
            return true;
        }
    }
    let Some(key) = task.preset_task_key.as_deref() else {
        return false;
    };
    TASK_ALIASES
        .iter()
        .filter(|(alias_key, _)| *alias_key == key)
        .flat_map(|(_, aliases)| aliases.iter())
        .any(|alias| contains(lower_line, &units(alias)))
}

/// A whole word from `words` (case-insensitive), not inside a longer word.
fn has_word(text: &[u16], words: &[&str]) -> bool {
    words.iter().any(|word| {
        let step = [
            assert(|t, at| !before(t, at, is_alpha)),
            lit_str(word, true),
            assert(|t, at| !after(t, at, is_alpha)),
        ];
        test(text, &step)
    })
}

/// `/(?<![a-z])(completed|complete|claimed|received|done)(?![a-z])|100\s*%/i`.
fn done_words(text: &[u16]) -> bool {
    has_word(text, &["completed", "complete", "claimed", "received", "done"])
        || test(text, &[lit_str("100", false), spaces(), lit_str("%", false)])
}

/// `/(?<![a-z])(remaining|left)(?![a-z])/i`.
fn remaining_word(text: &[u16]) -> bool {
    has_word(text, &["remaining", "left"])
}

/// `/(?<![a-z])(cleared|completed|complete|done)(?![a-z])/i`.
fn clear_words(text: &[u16]) -> bool {
    has_word(text, &["cleared", "completed", "complete", "done"])
}

/// Case-insensitive `includes`.
fn contains_folded(hay: &[u16], needle: &str) -> bool {
    test(hay, &[lit_str(needle, true)])
}

/// A ×N in the name, or a legacy row that says "three runs" in words.
fn count_target_from_name(name: &str) -> Option<u64> {
    let text = units(name);
    let pattern = vec![run(folded(one_of("×x")), 1, 1), spaces(), run(is_digit, 1, usize::MAX)];
    if let Some(found) = exec(&text, &pattern) {
        return savings_number(found.group(&text, 2)?);
    }
    ["weekly boss", "echo of war", "anomaly pilgrimage"]
        .iter()
        .any(|words| contains_folded(&text, words))
        .then_some(3)
}

/// The task's mode, inferred for legacy rows without one.
pub fn effective_task_mode(task: &Task) -> TaskMode {
    if let Some(mode) = task.mode {
        return mode;
    }
    let lower_name = task.name.to_lowercase();
    if lower_name.contains("expedition") || lower_name.contains("assignment") {
        return TaskMode::Timer;
    }
    if count_target_from_name(&task.name).is_some() {
        TaskMode::Count
    } else {
        TaskMode::Check
    }
}

/// The task's count target, inferred for legacy rows without one.
pub fn effective_count_target(task: &Task) -> u64 {
    task.count_target
        .or_else(|| count_target_from_name(&task.name))
        .unwrap_or(1)
}

/// A value a task reads: a fraction or a done word.
fn holds_task_value(line: &[u16]) -> bool {
    !line_fractions(line).is_empty() || done_words(line)
}

/// `Math.round`: halves go up.
fn js_round(x: f64) -> f64 {
    let floor = x.floor();
    if x - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// A task reading from one line. Never without the task named in that text.
fn match_task(line: &[u16], task: &Task) -> Option<OcrTaskCandidate> {
    if !task_anchored(&lower(line), task) {
        return None;
    }
    let mode = effective_task_mode(task);
    if mode == TaskMode::Timer {
        return None;
    }
    let target = effective_count_target(task);
    // Never past its own total (a date like 2026/11 reads as one); a stray glyph only against the target.
    let fraction = line_fractions(line)
        .into_iter()
        .flatten()
        .find(|f| f.value <= f.total && (!f.glyph || mode == TaskMode::Check || f.total == target));
    let remaining = remaining_word(line);
    let done_word = done_words(line);
    let candidate = |action, count_done, count_target, confidence| OcrTaskCandidate {
        task_id: task.id.clone(),
        task_name: task.name.clone(),
        cadence: task.cadence,
        mode,
        action,
        count_done,
        count_target,
        confidence,
        line: string(line),
    };

    if mode == TaskMode::Count {
        if let Some(Fraction { value: n, total: m, .. }) = fraction {
            // "Remaining 1/3" is one left of three, so two done.
            let shown = if remaining { m - n } else { n };
            let count_done = if m == target {
                shown as f64
            } else {
                js_round(shown as f64 / m as f64 * target as f64)
            };
            let count_done = count_done.clamp(0.0, target as f64) as u64;
            let confidence = if m == target {
                OcrConfidence::High
            } else {
                OcrConfidence::Medium
            };
            return Some(candidate(
                OcrTaskAction::Count,
                Some(count_done),
                Some(target),
                confidence,
            ));
        }
        return done_word.then(|| candidate(OcrTaskAction::Count, Some(target), Some(target), OcrConfidence::Medium));
    }

    if let Some(Fraction { value: n, total: m, .. }) = fraction {
        let done = if remaining { n == 0 } else { n >= m };
        return done.then(|| candidate(OcrTaskAction::Done, None, None, OcrConfidence::High));
    }
    done_word.then(|| candidate(OcrTaskAction::Done, None, None, OcrConfidence::Medium))
}

fn match_tasks(regions: &[Region], tasks: &[&Task]) -> Vec<OcrTaskCandidate> {
    let mut best = Best::new();
    for region in regions {
        for (i, line) in region.lines.iter().enumerate() {
            let pair = paired_text(region, i, holds_task_value);
            for task in tasks {
                let mut candidate = match_task(line, task);
                if candidate.is_none()
                    && let Some(pair) = &pair
                    && let Some(paired) = match_task(&pair.text, task)
                {
                    candidate = Some(if pair.above {
                        OcrTaskCandidate {
                            confidence: paired.confidence.lowered(),
                            ..paired
                        }
                    } else {
                        paired
                    });
                }
                if let Some(candidate) = candidate {
                    best.offer(task.id.clone(), candidate, |c| c.confidence);
                }
            }
        }
    }
    best.items
}

// ---------------------------------------------------------------------------
// Savings.
// ---------------------------------------------------------------------------

struct SavingsLabels {
    currency: &'static [&'static str],
    tickets: &'static [&'static str],
}

impl SavingsLabels {
    fn field(&self, field: OcrSavingsField) -> &'static [&'static str] {
        match field {
            OcrSavingsField::Currency => self.currency,
            OcrSavingsField::Tickets => self.tickets,
        }
    }

    fn all(&self) -> impl Iterator<Item = &'static str> {
        self.currency.iter().chain(self.tickets).copied()
    }
}

static SAVINGS_LABELS: [(&str, SavingsLabels); 10] = [
    (
        "genshin",
        SavingsLabels {
            currency: &["Primogems", "Primogem", "Genesis Crystals", "Genesis Crystal"],
            tickets: &["Intertwined Fates", "Intertwined Fate"],
        },
    ),
    (
        "hsr",
        SavingsLabels {
            currency: &["Stellar Jade", "Oneiric Shards", "Oneiric Shard"],
            tickets: &["Star Rail Special Pass", "Special Pass"],
        },
    ),
    (
        "zzz",
        SavingsLabels {
            currency: &["Polychromes", "Polychrome", "Monochromes", "Monochrome"],
            tickets: &["Encrypted Master Tapes", "Encrypted Master Tape"],
        },
    ),
    (
        "wuwa",
        SavingsLabels {
            currency: &["Astrites", "Astrite", "Lunites", "Lunite"],
            tickets: &["Radiant Tides", "Radiant Tide", "Forging Tides", "Forging Tide"],
        },
    ),
    (
        "endfield",
        SavingsLabels {
            currency: &["Oroberyls", "Oroberyl", "Origeometry"],
            tickets: &["Chartered Headhunting Permit", "Headhunting Permit", "HH Permit"],
        },
    ),
    (
        "lads",
        SavingsLabels {
            currency: &["Diamonds", "Diamond"],
            tickets: &["Deepspace Wishes", "Deepspace Wish", "Empyrean Wish"],
        },
    ),
    (
        "uma",
        SavingsLabels {
            currency: &["Carats", "Carat"],
            tickets: &["Trainee Scout Ticket", "Scout Ticket", "Support Card Ticket"],
        },
    ),
    (
        "nikke",
        SavingsLabels {
            currency: &["Gems", "Gem"],
            tickets: &["Advanced Recruit Voucher", "Recruit Voucher"],
        },
    ),
    (
        "crumble",
        SavingsLabels {
            currency: &["Crystals", "Crystal"],
            tickets: &["Special Cookie Cutter", "Cookie Cutter"],
        },
    ),
    // NTE's premium names are not settled in any source yet; only the one unambiguous ticket.
    (
        "nte",
        SavingsLabels {
            currency: &[],
            tickets: &["Fabricated Dice"],
        },
    ),
];

static GENERIC_SAVINGS: SavingsLabels = SavingsLabels {
    currency: &["Premium Currency", "Gems", "Crystals"],
    tickets: &["Pull Tickets", "Pull Ticket", "Summon Tickets", "Summon Ticket"],
};

fn savings_max(field: OcrSavingsField) -> u64 {
    match field {
        OcrSavingsField::Currency => 100_000_000,
        OcrSavingsField::Tickets => 10_000,
    }
}

fn own_savings(preset_key: &str) -> Option<&'static SavingsLabels> {
    SAVINGS_LABELS
        .iter()
        .find(|(key, _)| *key == preset_key)
        .map(|(_, labels)| labels)
}

fn savings_labels_for(game: Option<&Game>) -> Vec<(&'static SavingsLabels, OcrConfidence)> {
    let own = game
        .and_then(preset_for_game)
        .and_then(|preset| own_savings(preset.key));
    if let Some(own) = own {
        return vec![(own, OcrConfidence::High)];
    }
    if game.is_some() {
        return vec![(&GENERIC_SAVINGS, OcrConfidence::Medium)];
    }
    // No game picked yet: every preset's labels, none of them fully trusted.
    SAVINGS_LABELS
        .iter()
        .map(|(_, labels)| (labels, OcrConfidence::Medium))
        .chain([(&GENERIC_SAVINGS, OcrConfidence::Low)])
        .collect()
}

fn all_savings_labels(game: Option<&Game>) -> Vec<&'static str> {
    savings_labels_for(game)
        .into_iter()
        .flat_map(|(labels, _)| labels.all())
        .collect()
}

fn match_savings(regions: &[Region], game: Option<&Game>) -> Vec<OcrSavingsCandidate> {
    let sets = savings_labels_for(game);
    let mut best = Best::new();
    for region in regions {
        for (i, line) in region.lines.iter().enumerate() {
            let pair = paired_text(region, i, |text| bare_number(text).is_some());
            for field in [OcrSavingsField::Currency, OcrSavingsField::Tickets] {
                for (labels, trust) in &sets {
                    // Longest label first, so "Genesis Crystals" wins over "Crystals".
                    let mut ordered = labels.field(field).to_vec();
                    ordered.sort_by_key(|label| std::cmp::Reverse(label.encode_utf16().count()));
                    for label in ordered {
                        let mut value = number_beside_savings_label(line, label);
                        let mut text = line;
                        let mut confidence = *trust;
                        if value.is_none()
                            && let Some(pair) = &pair
                        {
                            value = number_beside_savings_label(&pair.text, label);
                            text = &pair.text;
                            if pair.above {
                                confidence = trust.lowered();
                            }
                        }
                        let Some(value) = value.filter(|&value| value <= savings_max(field)) else {
                            continue;
                        };
                        let candidate = OcrSavingsCandidate {
                            field,
                            label: label.to_string(),
                            value,
                            confidence,
                            line: string(text),
                        };
                        best.offer(field, candidate, |c| c.confidence);
                        break;
                    }
                }
            }
        }
    }
    best.items
}

// ---------------------------------------------------------------------------
// Endgame cycles.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct EndgameMode {
    /// The game it belongs to, by preset key; empty for a cycle known only by its timeline name.
    preset: &'static str,
    /// Names as the screen shows them. An event whose name holds one of them is this mode's.
    names: Vec<String>,
    /// Totals read as stars ("36/36 ★").
    stars: &'static [u64],
    /// Other totals the mode shows: stages, floors, acts.
    stages: &'static [u64],
    /// The word before the stage reached ("Act 10") and the stage that clears the mode.
    stage: Option<(&'static str, u64)>,
    /// Rooms inside each stage, shown on the HUD while one is being fought ("Floor 12 Chamber 3"): the
    /// room word, the first stage counted and the rooms per stage. A room in progress is never a clear.
    rooms: Option<(&'static str, u64, u64)>,
    /// Shows a letter rank; S is the clear.
    ranked: bool,
    /// Shows a points total, which says it was played but not how far.
    scored: bool,
}

impl EndgameMode {
    fn new(preset: &'static str, names: &[&str]) -> Self {
        Self {
            preset,
            names: names.iter().map(|name| name.to_string()).collect(),
            stars: &[],
            stages: &[],
            stage: None,
            rooms: None,
            ranked: false,
            scored: false,
        }
    }
}

fn known_modes() -> Vec<EndgameMode> {
    let mode = EndgameMode::new;
    vec![
        EndgameMode {
            stars: &[36],
            stage: Some(("Floor", 12)),
            // Floors 9 to 12 hold three chambers each: the stars that count.
            rooms: Some(("Chamber", 9, 3)),
            ..mode("genshin", &["Spiral Abyss", "Abyssal Stars"])
        },
        EndgameMode {
            stages: &[10],
            stage: Some(("Act", 10)),
            ..mode("genshin", &["Imaginarium Theater", "Imaginarium Theatre"])
        },
        mode("genshin", &["Stygian Onslaught"]),
        EndgameMode {
            stars: &[36],
            stages: &[12],
            stage: Some(("Stage", 12)),
            ..mode("hsr", &["Memory of Chaos", "Forgotten Hall"])
        },
        EndgameMode {
            stars: &[12],
            scored: true,
            ..mode("hsr", &["Pure Fiction"])
        },
        EndgameMode {
            stars: &[12],
            ..mode("hsr", &["Apocalyptic Shadow"])
        },
        mode("hsr", &["Anomaly Arbitration"]),
        EndgameMode {
            stages: &[7],
            ranked: true,
            ..mode("zzz", &["Shiyu Defense", "Shiyu Defence"])
        },
        EndgameMode {
            stars: &[9],
            ..mode("zzz", &["Deadly Assault"])
        },
        EndgameMode {
            stars: &[30],
            ..mode("wuwa", &["Tower of Adversity", "Hazard Zone"])
        },
        mode("wuwa", &["Whimpering Wastes"]),
    ]
}

fn names_mode(text: &[u16], mode: &EndgameMode) -> bool {
    let flat = compact(text);
    mode.names.iter().any(|name| contains(&flat, &compact_str(name)))
}

/// `name.split(/[:(—–]| - /)[0]`.
fn cycle_label(name: &str) -> String {
    let text = units(name);
    let dash = units(" - ");
    let cut = (0..text.len())
        .find(|&i| one_of(":(—–")(text[i]) || text[i..].starts_with(&dash))
        .unwrap_or(text.len());
    string(trim(&text[..cut]))
}

/// The modes these events can take: the known ones, plus any other cycle by its own name ("Beyond the Rails").
fn endgame_modes(pool: &[&GameEvent]) -> Vec<EndgameMode> {
    let mut modes = known_modes();
    let known = modes.len();
    for ev in pool {
        let name = units(&ev.name);
        if modes[..known].iter().any(|mode| names_mode(&name, mode)) {
            continue;
        }
        let label = cycle_label(&ev.name);
        let flat = compact_str(&label);
        if flat.len() >= 6 && !modes[known..].iter().any(|mode| compact_str(&mode.names[0]) == flat) {
            modes.push(EndgameMode {
                names: vec![label],
                ..EndgameMode::new("", &[])
            });
        }
    }
    modes
}

const DAY_MS: i64 = 86_400_000;

/// The mode's cycle on the timeline: the one open at `at`, else one that closed within the last day.
fn cycle_event_for<'e>(pool: &[&'e GameEvent], mode: &EndgameMode, at: i64) -> Option<&'e GameEvent> {
    let named: Vec<&GameEvent> = pool
        .iter()
        .copied()
        .filter(|ev| names_mode(&units(&ev.name), mode))
        .collect();
    if let Some(open) = named.iter().find(|ev| ev.start <= at && at < ev.end) {
        return Some(open);
    }
    let mut closed: Vec<&GameEvent> = named
        .into_iter()
        .filter(|ev| ev.end <= at && at - ev.end < DAY_MS)
        .collect();
    closed.sort_by_key(|ev| std::cmp::Reverse(ev.end));
    closed.first().copied()
}

struct EndgameReading {
    progress: EventProgress,
    parts: Option<(u64, u64)>,
    detail: String,
    confidence: OcrConfidence,
}

/// Totals beyond this are not stars or stages (a bar's 200, a score).
const MAX_STAGE_TOTAL: u64 = 60;

fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn parse_small(text: &[u16]) -> u64 {
    savings_number(text).unwrap_or(0)
}

/// The stage and room a HUD shows ("Floor 12 Chamber 3"), when both are ones the mode has.
fn room_reached(text: &[u16], mode: &EndgameMode) -> Option<(u64, u64)> {
    let ((word, full), (room_word, first, per)) = (mode.stage?, mode.rooms?);
    let sep = || opt(run(folded(one_of(":#.")), 1, 1));
    let pattern = vec![
        assert(|t, at| !before(t, at, is_alpha)),
        lit_str(word, true),
        spaces(),
        sep(),
        spaces(),
        run(is_digit, 1, 2),
        spaces(),
        opt(run(one_of(",:·•-–—"), 1, 1)),
        spaces(),
        lit_str(room_word, true),
        spaces(),
        sep(),
        spaces(),
        run(is_digit, 1, 1),
        assert(|t, at| !after(t, at, is_digit)),
    ];
    let found = exec(text, &pattern);
    let stage = found.as_ref().and_then(|m| m.group(text, 5)).map_or(0, parse_small);
    let room = found.as_ref().and_then(|m| m.group(text, 13)).map_or(0, parse_small);
    ((first..=full).contains(&stage) && (1..=per).contains(&room)).then_some((stage, room))
}

/// What the text says about one mode: a star or stage fraction, stars, the stage reached, a rank or a score.
fn read_endgame(text: &[u16], mode: &EndgameMode) -> Option<EndgameReading> {
    let known = |total: u64| mode.stars.contains(&total) || mode.stages.contains(&total);
    let fraction = line_fractions(text)
        .into_iter()
        .flatten()
        .find(|f| f.value > 0 && f.value <= f.total && f.total <= MAX_STAGE_TOTAL && (!f.glyph || known(f.total)));
    if let Some(Fraction { value, total, .. }) = fraction {
        return Some(EndgameReading {
            progress: if value >= total {
                EventProgress::Done
            } else {
                EventProgress::Partial
            },
            parts: Some((value, total)),
            detail: if mode.stars.contains(&total) {
                format!("{value}/{total} ★")
            } else {
                format!("{value}/{total}")
            },
            confidence: if known(total) {
                OcrConfidence::High
            } else {
                OcrConfidence::Medium
            },
        });
    }
    if let Some(&full_stars) = mode.stars.first().filter(|&&full| full > 0) {
        let pattern = vec![
            assert(|t, at| !before(t, at, |c| is_digit(c) || one_of(",./\\")(c))),
            run(is_digit, 1, 2),
            spaces(),
            run(one_of("★☆✦*"), 1, 1),
        ];
        let stars = exec(text, &pattern)
            .and_then(|m| m.group(text, 1))
            .map_or(0, parse_small);
        if stars > 0 && stars <= full_stars {
            return Some(EndgameReading {
                progress: if stars >= full_stars {
                    EventProgress::Done
                } else {
                    EventProgress::Partial
                },
                parts: Some((stars, full_stars)),
                detail: format!("{stars} ★"),
                confidence: OcrConfidence::High,
            });
        }
    }
    // A room on the HUD is the one being fought, so the chamber itself is not yet cleared.
    if let (Some((stage, room)), Some((word, full)), Some((room_word, first, per))) =
        (room_reached(text, mode), mode.stage, mode.rooms)
    {
        return Some(EndgameReading {
            progress: EventProgress::Partial,
            parts: Some(((stage - first) * per + room - 1, (full - first + 1) * per)),
            detail: format!("{word} {stage} {room_word} {room}"),
            confidence: OcrConfidence::Low,
        });
    }
    if let Some((word, full)) = mode.stage {
        let pattern = vec![
            assert(|t, at| !before(t, at, is_alpha)),
            lit_str(word, true),
            spaces(),
            opt(run(folded(one_of(":#.")), 1, 1)),
            spaces(),
            run(is_digit, 1, 2),
            assert(|t, at| !after(t, at, is_digit)),
        ];
        let reached = exec(text, &pattern)
            .and_then(|m| m.group(text, 5))
            .map_or(0, parse_small);
        if reached > 0 && reached <= full {
            return Some(EndgameReading {
                progress: if reached >= full {
                    EventProgress::Done
                } else {
                    EventProgress::Partial
                },
                parts: Some((reached, full)),
                detail: format!("{word} {reached}"),
                // Where stars are the real measure, the stage reached says less.
                confidence: if mode.stars.is_empty() {
                    OcrConfidence::High
                } else {
                    OcrConfidence::Medium
                },
            });
        }
    }
    if mode.ranked {
        let pattern = vec![
            assert(|t, at| !before(t, at, |c| is_alpha(c) || is_digit(c))),
            alt(vec![
                seq(vec![lit_str("S", false), opt(lit_str("+", false))]),
                lit_str("A", false),
                lit_str("B", false),
            ]),
            assert(|t, at| !after(t, at, |c| is_alpha(c) || is_digit(c) || c == u16::from(b'+'))),
        ];
        if let Some(rank) = exec(text, &pattern).and_then(|m| m.group(text, 1).map(string)) {
            return Some(EndgameReading {
                progress: if rank.starts_with('S') {
                    EventProgress::Done
                } else {
                    EventProgress::Partial
                },
                parts: None,
                detail: format!("Rank {rank}"),
                confidence: OcrConfidence::Medium,
            });
        }
    }
    if mode.scored {
        let pattern = vec![
            assert(|t, at| !before(t, at, |c| is_digit(c) || one_of(",./\\:")(c))),
            alt(vec![grouped(is_digit, thousands), run(is_digit, 4, 7)]),
            assert(|t, at| {
                !(after(t, at, |c| is_digit(c) || one_of("%:")(c))
                    || (after(t, at, one_of(",.")) && after(t, at + 1, is_digit))
                    || slash_digit_after(t, at))
            }),
        ];
        let score = exec(text, &pattern).and_then(|m| savings_number(m.group(text, 1)?));
        if let Some(score) = score.filter(|&score| score > 0) {
            return Some(EndgameReading {
                progress: EventProgress::Partial,
                parts: None,
                detail: format!("{} pts", group_thousands(score)),
                confidence: OcrConfidence::Medium,
            });
        }
    }
    clear_words(text).then(|| EndgameReading {
        progress: EventProgress::Done,
        parts: None,
        detail: "Cleared".into(),
        confidence: OcrConfidence::Medium,
    })
}

fn match_events(
    regions: &[Region],
    pool: &[&GameEvent],
    modes: &[EndgameMode],
    at: i64,
    bare_preset: Option<&str>,
    anywhere: bool,
) -> Vec<OcrEventCandidate> {
    if pool.is_empty() {
        return Vec::new();
    }
    let mut best = Best::new();
    for region in regions {
        for (i, line) in region.lines.iter().enumerate() {
            for mode in modes {
                // The HUD inside a mode shows its room without the mode's name ("Floor 12 Chamber 3"). Read
                // alone only for the mode's own game, and in a whole window only beside a clean bar or in
                // its top band.
                let bare = !mode.preset.is_empty()
                    && Some(mode.preset) == bare_preset
                    && (anywhere || region.bar[i])
                    && room_reached(line, mode).is_some();
                if !bare && !names_mode(line, mode) {
                    continue;
                }
                let Some(event) = cycle_event_for(pool, mode, at) else {
                    continue;
                };
                let (reading, text, above) = match read_endgame(line, mode) {
                    Some(reading) => (reading, line.clone(), false),
                    None => {
                        let Some(pair) = paired_text(region, i, |other| read_endgame(other, mode).is_some()) else {
                            continue;
                        };
                        let Some(reading) = read_endgame(&pair.text, mode) else {
                            continue;
                        };
                        (reading, pair.text, pair.above)
                    }
                };
                let candidate = OcrEventCandidate {
                    event_id: event.id.clone(),
                    event_name: event.name.clone(),
                    progress: reading.progress,
                    parts_done: reading.parts.map(|(done, _)| done),
                    parts_total: reading.parts.map(|(_, total)| total),
                    detail: reading.detail,
                    line: string(&text),
                    confidence: if above {
                        reading.confidence.lowered()
                    } else {
                        reading.confidence
                    },
                };
                best.offer(event.id.clone(), candidate, |c| c.confidence);
            }
        }
    }
    best.items
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Every bar, reserve, task, savings count and endgame cycle a screenshot shows, in one pass.
pub fn match_screenshot_ocr<S: AsRef<str>>(lines: &[S], context: &OcrScreenshotContext<'_>) -> OcrScreenshotMatches {
    let lines: Vec<Text> = lines.iter().map(|line| units(line.as_ref())).collect();
    screenshot(&lines, context)
}

fn screenshot(lines: &[Text], context: &OcrScreenshotContext<'_>) -> OcrScreenshotMatches {
    let game = context.game;
    let resources: Vec<&Resource> = context.resources.iter().filter(|res| !res.deleted).collect();
    let tasks: Vec<&Task> = context.tasks.iter().filter(|task| !task.deleted).collect();
    let pool: Vec<&GameEvent> = context
        .events
        .iter()
        .filter(|ev| !ev.deleted && ev.kind == EventType::Cycle && game.is_none_or(|game| ev.game_id == game.id))
        .collect();
    let modes = endgame_modes(&pool);
    let regions = ocr_regions(
        lines,
        &LabelIndex {
            resources: &resources,
            tasks: &tasks,
            savings: all_savings_labels(game),
            modes: modes
                .iter()
                .flat_map(|mode| mode.names.iter().map(|name| compact_str(name)))
                .collect(),
        },
    );
    let preset_key = game.and_then(preset_for_game).map(|preset| preset.key);
    // Stray text fills a whole window; its top band, a snip or a file holds the HUD and little else.
    let hud = context.capture != Some(OcrCapture::Window) || context.pass == Some(OcrPassName::TopBand2x);
    let rules = ReadingRules {
        disambiguate: true,
        glued: (game.is_some() && hud).then(|| real_caps(&resources, preset_key)),
        beside: preset_key == Some("wuwa") && hud,
    };
    OcrScreenshotMatches {
        readings: collect_readings(&regions, &resources, &rules),
        tasks: match_tasks(&regions, &tasks),
        savings: match_savings(&regions, game),
        events: match_events(
            &regions,
            &pool,
            &modes,
            context.observed_at.unwrap_or_else(now_ms),
            preset_key,
            hud,
        ),
    }
}

/// Every cap and reserve cap a game really has: its own bars' and its preset's.
fn real_caps(resources: &[&Resource], preset_key: Option<&str>) -> Vec<f64> {
    let own = resources.iter().flat_map(|res| [res.cap, res.reserve_cap]);
    let preset_caps = preset_key
        .and_then(preset)
        .into_iter()
        .flat_map(|preset| preset.resources.iter().flat_map(|res| [res.cap, res.reserve_cap]));
    own.chain(preset_caps).filter(|&cap| cap > 0.0).collect()
}

// ---------------------------------------------------------------------------
// Several passes over the same regions.
// ---------------------------------------------------------------------------

/// `lines` cut at every empty line, so region i of the text is region i of the passes.
fn split_regions<S: AsRef<str>>(lines: &[S]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = vec![Vec::new()];
    for line in lines {
        let line = line.as_ref();
        if trim(&units(line)).is_empty() {
            out.push(Vec::new());
        } else {
            let last = out.len() - 1;
            out[last].push(line.to_string());
        }
    }
    out
}

trait Candidate: Clone {
    type Key: Eq + Hash;
    fn key(&self) -> Self::Key;
    fn confidence(&self) -> OcrConfidence;
    fn with_confidence(self, confidence: OcrConfidence) -> Self;
    /// Read by a guessing rule.
    fn guessed(&self) -> bool {
        false
    }
    /// The views agree on what was read.
    fn same(&self, other: &Self) -> bool;
}

impl Candidate for OcrReadingCandidate {
    type Key = (String, OcrField);
    fn key(&self) -> Self::Key {
        (self.resource_id.clone(), self.field)
    }
    fn confidence(&self) -> OcrConfidence {
        self.confidence
    }
    fn with_confidence(self, confidence: OcrConfidence) -> Self {
        Self { confidence, ..self }
    }
    fn guessed(&self) -> bool {
        self.rule.is_some()
    }
    fn same(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Candidate for OcrTaskCandidate {
    type Key = String;
    fn key(&self) -> Self::Key {
        self.task_id.clone()
    }
    fn confidence(&self) -> OcrConfidence {
        self.confidence
    }
    fn with_confidence(self, confidence: OcrConfidence) -> Self {
        Self { confidence, ..self }
    }
    fn same(&self, other: &Self) -> bool {
        self.action == other.action && self.count_done == other.count_done
    }
}

impl Candidate for OcrSavingsCandidate {
    type Key = OcrSavingsField;
    fn key(&self) -> Self::Key {
        self.field
    }
    fn confidence(&self) -> OcrConfidence {
        self.confidence
    }
    fn with_confidence(self, confidence: OcrConfidence) -> Self {
        Self { confidence, ..self }
    }
    fn same(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Candidate for OcrEventCandidate {
    type Key = String;
    fn key(&self) -> Self::Key {
        self.event_id.clone()
    }
    fn confidence(&self) -> OcrConfidence {
        self.confidence
    }
    fn with_confidence(self, confidence: OcrConfidence) -> Self {
        Self { confidence, ..self }
    }
    fn same(&self, other: &Self) -> bool {
        self.progress == other.progress && self.parts_done == other.parts_done
    }
}

/// One candidate per key from several reads of one region. The views show the same picture, so they
/// vote no further than this: a plain read beats a rule's guess (and lifts it when they agree), two
/// guesses never lift each other, and views that disagree on the value leave only a rough match.
fn merge_views<T: Candidate>(views: Vec<Vec<T>>) -> Vec<T> {
    let mut index: HashMap<T::Key, usize> = HashMap::new();
    let mut groups: Vec<Vec<T>> = Vec::new();
    for candidate in views.into_iter().flatten() {
        match index.get(&candidate.key()) {
            Some(&at) => groups[at].push(candidate),
            None => {
                index.insert(candidate.key(), groups.len());
                groups.push(vec![candidate]);
            }
        }
    }
    groups
        .into_iter()
        .map(|group| {
            // Stable: on a tie the earlier view wins.
            let mut ordered = group.clone();
            ordered.sort_by(|a, b| a.guessed().cmp(&b.guessed()).then(b.confidence().cmp(&a.confidence())));
            let best = ordered.swap_remove(0);
            if group.iter().all(|other| other.same(&best)) {
                best
            } else {
                best.with_confidence(OcrConfidence::Low)
            }
        })
        .collect()
}

/// The most confident candidate per key across regions, the first seen on a tie.
fn best_per_key<T: Candidate>(lists: Vec<Vec<T>>) -> Vec<T> {
    let mut best = Best::new();
    for candidate in lists.into_iter().flatten() {
        best.offer(candidate.key(), candidate, T::confidence);
    }
    best.items
}

fn region_of(pass: &OcrPass) -> usize {
    pass.region.and_then(|region| usize::try_from(region).ok()).unwrap_or(0)
}

/// [`match_screenshot_ocr`] over every pass of every region: a region's passes are merged (see
/// `merge_views`), then regions keep the most confident candidate. Without passes or captures it is
/// [`match_screenshot_ocr`] on `lines`.
pub fn match_screenshot_ocr_passes(
    input: &OcrScreenshotInput<'_>,
    context: &OcrScreenshotContext<'_>,
) -> OcrScreenshotMatches {
    if input.passes.is_empty() && !input.captures.iter().any(Option::is_some) {
        return match_screenshot_ocr(input.lines, context);
    }
    let texts = split_regions(input.lines);
    let count = input
        .passes
        .iter()
        .map(|pass| region_of(pass) + 1)
        .fold(texts.len(), usize::max);
    let mut regions: Vec<OcrScreenshotMatches> = Vec::with_capacity(count);
    for region in 0..count {
        let own: Vec<&OcrPass> = input.passes.iter().filter(|pass| region_of(pass) == region).collect();
        let capture = input.captures.get(region).copied().flatten().or(context.capture);
        let views: Vec<(Option<OcrPassName>, &[String])> = if own.is_empty() {
            vec![(None, texts.get(region).map_or(&[][..], Vec::as_slice))]
        } else {
            own.iter()
                .map(|pass| (Some(pass.name), pass.lines.as_slice()))
                .collect()
        };
        let views: Vec<OcrScreenshotMatches> = views
            .into_iter()
            .filter(|(_, lines)| lines.iter().any(|line| !trim(&units(line)).is_empty()))
            .map(|(name, lines)| {
                let view = OcrScreenshotContext {
                    capture,
                    pass: name.or(context.pass),
                    ..*context
                };
                match_screenshot_ocr(lines, &view)
            })
            .collect();
        let mut readings = Vec::new();
        let mut tasks = Vec::new();
        let mut savings = Vec::new();
        let mut events = Vec::new();
        for view in views {
            readings.push(view.readings);
            tasks.push(view.tasks);
            savings.push(view.savings);
            events.push(view.events);
        }
        regions.push(OcrScreenshotMatches {
            readings: merge_views(readings),
            tasks: merge_views(tasks),
            savings: merge_views(savings),
            events: merge_views(events),
        });
    }
    let mut readings = Vec::new();
    let mut tasks = Vec::new();
    let mut savings = Vec::new();
    let mut events = Vec::new();
    for region in regions {
        readings.push(region.readings);
        tasks.push(region.tasks);
        savings.push(region.savings);
        events.push(region.events);
    }
    let mut readings = best_per_key(readings);
    readings.sort_by_key(|reading| std::cmp::Reverse(reading.confidence));
    OcrScreenshotMatches {
        readings,
        tasks: best_per_key(tasks),
        savings: best_per_key(savings),
        events: best_per_key(events),
    }
}

// ---------------------------------------------------------------------------
// Which game a screenshot shows.
// ---------------------------------------------------------------------------

fn reading_score(confidence: OcrConfidence) -> u32 {
    match confidence {
        OcrConfidence::High => 6,
        OcrConfidence::Medium => 3,
        OcrConfidence::Low => 1,
    }
}

fn other_score(confidence: OcrConfidence) -> u32 {
    match confidence {
        OcrConfidence::High => 5,
        OcrConfidence::Medium => 3,
        OcrConfidence::Low => 0,
    }
}

/// A name only one game uses (a currency, an endgame mode), seen anywhere, even with its number elsewhere.
const CUE_SCORE: u32 = 3;

/// Singular and plural alike: "Crystal" collides with "Crystals".
fn label_stem(label: &str) -> Text {
    strip_plural(&lower(&units(label))).to_vec()
}

/// Savings labels a single preset owns: "Primogems" points at Genshin, "Gems" at nothing.
fn preset_cues(preset_key: &str) -> Vec<&'static str> {
    let Some(own) = own_savings(preset_key) else {
        return Vec::new();
    };
    let others: Vec<Text> = GENERIC_SAVINGS
        .all()
        .chain(
            SAVINGS_LABELS
                .iter()
                .filter(|(key, _)| *key != preset_key)
                .flat_map(|(_, labels)| labels.all()),
        )
        .map(label_stem)
        .collect();
    own.all().filter(|label| !others.contains(&label_stem(label))).collect()
}

/// How many presets have a bar or reserve with this cap: 200 is Genshin's alone, 240 is three games'.
fn presets_with_cap(cap: f64) -> usize {
    PRESETS
        .iter()
        .filter(|preset| {
            preset
                .resources
                .iter()
                .any(|res| res.cap == cap || res.reserve_cap == cap)
        })
        .count()
}

/// Whether a reading says which game this is. A guessed reserve never does, nor a glued cap two games share.
fn points_at_game(reading: &OcrReadingCandidate) -> bool {
    match reading.rule {
        Some(OcrReadingRule::ReserveBesideBar) => false,
        Some(OcrReadingRule::GluedGlyph) => presets_with_cap(reading.cap) == 1,
        None => true,
    }
}

/// The game a screenshot most likely shows, or None when nothing points at one game alone.
pub fn infer_screenshot_game(input: &OcrScreenshotInput<'_>, context: &OcrInferContext<'_>) -> Option<String> {
    let all_lines: Vec<&str> = input
        .lines
        .iter()
        .chain(input.passes.iter().flat_map(|pass| pass.lines.iter()))
        .map(String::as_str)
        .collect();
    let hud_views: Vec<(Vec<String>, Option<OcrCapture>, Option<OcrPassName>)> = if input.passes.is_empty() {
        split_regions(input.lines)
            .into_iter()
            .enumerate()
            .map(|(region, lines)| (lines, input.captures.get(region).copied().flatten(), None))
            .collect()
    } else {
        input
            .passes
            .iter()
            .map(|pass| {
                (
                    pass.lines.clone(),
                    input.captures.get(region_of(pass)).copied().flatten(),
                    Some(pass.name),
                )
            })
            .collect()
    };
    let text = lower(&units(&all_lines.join("\n")));
    // Joined across lines too, so a label the OCR wrapped ("Spiral" / "Abyss") still reads.
    let flat = compact(&text);
    let mut best_id: Option<&str> = None;
    let mut best_score = 0;
    let mut tied = false;
    for game in context.games.iter().filter(|game| !game.deleted) {
        let own: Vec<Resource> = context
            .resources
            .iter()
            .filter(|res| res.game_id == game.id && !res.deleted)
            .cloned()
            .collect();
        let tasks: Vec<Task> = context
            .tasks
            .iter()
            .filter(|task| task.game_id == game.id)
            .cloned()
            .collect();
        let found = match_screenshot_ocr_passes(
            input,
            &OcrScreenshotContext {
                game: Some(game),
                resources: &own,
                tasks: &tasks,
                events: context.events,
                observed_at: context.observed_at,
                capture: None,
                pass: None,
            },
        );
        let mut score = 0;
        for reading in found.readings.iter().filter(|reading| points_at_game(reading)) {
            score += reading_score(reading.confidence);
            if let Some(res) = own.iter().find(|res| res.id == reading.resource_id)
                && resource_named(&units(&reading.line), res)
            {
                score += 4;
            }
        }
        score += found.tasks.iter().map(|c| other_score(c.confidence)).sum::<u32>();
        score += found.savings.iter().map(|c| other_score(c.confidence)).sum::<u32>();
        score += found.events.iter().map(|c| other_score(c.confidence)).sum::<u32>();
        if let Some(preset_key) = preset_for_game(game).map(|preset| preset.key) {
            let own_refs: Vec<&Resource> = own.iter().collect();
            let label_cues = preset_cues(preset_key)
                .into_iter()
                .filter(|label| includes_word(&text, label))
                .count();
            // A mode's name, or the room a single HUD line shows when its view allows it.
            let mode_cues = known_modes()
                .iter()
                .filter(|mode| mode.preset == preset_key)
                .filter(|mode| {
                    names_mode(&flat, mode)
                        || hud_views.iter().any(|(lines, capture, pass)| {
                            let hud = *capture != Some(OcrCapture::Window) || *pass == Some(OcrPassName::TopBand2x);
                            lines.iter().any(|line| {
                                let line = units(line);
                                room_reached(&line, mode).is_some()
                                    && (hud
                                        || fraction_matches(&line)
                                            .iter()
                                            .any(|m| m.fractions.iter().any(|f| bar_fraction(&own_refs, f))))
                            })
                        })
                })
                .count();
            score += (label_cues + mode_cues) as u32 * CUE_SCORE;
        }
        if [&game.name, &game.short].iter().any(|label| {
            let label = trim(&units(label)).to_vec();
            !label.is_empty() && includes_word(&text, &string(&label))
        }) {
            score += 8;
        }
        if score > best_score {
            best_score = score;
            best_id = Some(game.id.as_str());
            tied = false;
        } else if score == best_score && score > 0 {
            tied = true;
        }
    }
    if tied { None } else { best_id.map(str::to_string) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_names_lose_their_counts_and_notes() {
        assert_eq!(string(&clean_task_name("Daily Commissions ×4")), "daily commissions");
        assert_eq!(string(&clean_task_name("Daily Training (500)")), "daily training");
        assert_eq!(
            string(&clean_task_name("Weekly points: Divergent Universe / Currency Wars")),
            "weekly points"
        );
        assert_eq!(string(&clean_task_name("Coral  Exchange X7 (shop)")), "coral exchange");
        assert_eq!(string(&clean_task_name("x3a run")), "x3a run");
        assert_eq!(count_target_from_name("Echo of War"), Some(3));
        assert_eq!(count_target_from_name("Guest Legacies X 5"), Some(5));
        assert_eq!(count_target_from_name("Dailies"), None);
    }

    #[test]
    fn numbers_read_like_javascript() {
        assert_eq!(fraction_digits(&units("l2O")), Some(120));
        assert_eq!(fraction_digits(&units("1234567")), None);
        assert_eq!(savings_number(&units("l4,25O")), Some(14250));
        assert_eq!(savings_number(&units("Lo")), None);
        assert_eq!(bare_number(&units("◆ 1,200")), Some(1200));
        assert_eq!(bare_number(&units("×35")), Some(35));
        assert_eq!(bare_number(&units("Lv 35")), None);
        assert_eq!(group_thousands(60000), "60,000");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(cycle_label("Beyond the Rails: Sunset Circle"), "Beyond the Rails");
        assert_eq!(cycle_label("Event - Part (2)"), "Event");
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(0.499_999_999_999_999_94), 0.0);
    }

    #[test]
    fn fractions_skip_dates_versions_and_times() {
        let totals = |line: &str| -> Vec<Vec<(u64, u64)>> {
            line_fractions(&units(line))
                .iter()
                .map(|g| g.iter().map(|f| (f.value, f.total)).collect())
                .collect()
        };
        assert_eq!(totals("Lv 80 145/200"), [vec![(80145, 200), (145, 200)]]);
        assert_eq!(
            totals("1 200 / 2 400"),
            [vec![(1200, 2400), (1200, 2), (200, 2400), (200, 2)]]
        );
        assert!(totals("2026/11/24").is_empty());
        assert!(totals("v2/3").is_empty());
        assert!(totals("Ends 11/24 04:00").is_empty());
        assert_eq!(totals("Resin |145/200"), [vec![(1145, 200), (145, 200)]]);
    }
}
