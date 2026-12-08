//! Node refs, quest-mark ids and event progress (`actions.ts`, `quests.ts`,
//! `event-parts.ts`, the ledger codes of `achievements.ts`).
//!
//! A node of the to-do tree is a string:
//! - `archon-ch7-act5` a catalog quest, `archon-ch7-act5|2` one of its parts
//! - `my:<id>` a custom quest (and `my:<id>|<part>`)
//! - `ev:<sourceKey>` a feed or imported event, `ev:id:<eventId>` one without a source
//! - `ser:<slug>` a series, `ach:<id>` an achievement, `u:<id>` a user group

use std::cmp::Ordering;
use std::collections::HashMap;

use memoria_core::hlc::compare_hlc;
use memoria_core::js::{is_js_whitespace, utf16_len};

use crate::model::{EventRow, QuestMark, QuestState};

/// Custom quests share the id space with the catalog, behind a prefix the catalog cannot use.
pub const CUSTOM_QUEST_PREFIX: &str = "my:";
/// Quest-mark ids allow 160 characters; a ref that cannot fit is not markable.
const MAX_MARK_QUEST_ID: usize = 160;

/// `QUEST_ID_PATTERN`: `^[a-z0-9][a-z0-9-]{0,119}$`.
pub fn is_quest_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    let word = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    !bytes.is_empty() && bytes.len() <= 120 && word(&bytes[0]) && bytes[1..].iter().all(|b| word(b) || *b == b'-')
}

/// `^[^|\s]{1,120}$`, counted in UTF-16 code units as JS does.
fn is_simple_id(value: &str) -> bool {
    (1..=120).contains(&utf16_len(value)) && !value.chars().any(|c| c == '|' || is_js_whitespace(c))
}

/// `^[^|]{1,60}$`.
fn is_part_id(value: &str) -> bool {
    (1..=60).contains(&utf16_len(value)) && !value.contains('|')
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedNodeRef {
    Quest { quest_id: String, part_id: Option<String> },
    Custom { quest_id: String, part_id: Option<String> },
    Event { source_key: String },
    EventId { event_id: String },
    Series { slug: String },
    Achievement { id: String },
    User { id: String },
}

/// `parseNodeRef`.
pub fn parse_node_ref(node_ref: &str) -> Option<ParsedNodeRef> {
    if node_ref.is_empty() || utf16_len(node_ref) > 400 {
        return None;
    }
    if let Some(event_id) = node_ref.strip_prefix("ev:id:") {
        return is_simple_id(event_id).then(|| ParsedNodeRef::EventId {
            event_id: event_id.to_owned(),
        });
    }
    if let Some(source_key) = node_ref.strip_prefix("ev:") {
        let fits = !source_key.is_empty() && utf16_len(source_key) <= 300 && !source_key.contains('|');
        return fits.then(|| ParsedNodeRef::Event {
            source_key: source_key.to_owned(),
        });
    }
    for prefix in ["ser:", "ach:", "u:"] {
        let Some(value) = node_ref.strip_prefix(prefix) else {
            continue;
        };
        if !is_simple_id(value) {
            return None;
        }
        let value = value.to_owned();
        return Some(match prefix {
            "ser:" => ParsedNodeRef::Series { slug: value },
            "ach:" => ParsedNodeRef::Achievement { id: value },
            _ => ParsedNodeRef::User { id: value },
        });
    }
    let mut pieces = node_ref.split('|');
    let quest = pieces.next()?;
    let part = pieces.next();
    if pieces.next().is_some() || part.is_some_and(|part| !is_part_id(part)) {
        return None;
    }
    let part_id = part.map(str::to_owned);
    if let Some(custom) = quest.strip_prefix(CUSTOM_QUEST_PREFIX) {
        return is_simple_id(custom).then(|| ParsedNodeRef::Custom {
            quest_id: quest.to_owned(),
            part_id,
        });
    }
    is_quest_id(quest).then(|| ParsedNodeRef::Quest {
        quest_id: quest.to_owned(),
        part_id,
    })
}

/// Where a ref's mark lives in `questMarks`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkTarget {
    pub quest_id: String,
    pub part_id: Option<String>,
}

/// `markTarget`. Achievements live in their ledger and user groups are derived,
/// so neither has a target here.
pub fn mark_target(node_ref: &str) -> Option<MarkTarget> {
    match parse_node_ref(node_ref)? {
        ParsedNodeRef::Quest { quest_id, part_id } | ParsedNodeRef::Custom { quest_id, part_id } => {
            Some(MarkTarget { quest_id, part_id })
        }
        ParsedNodeRef::Event { .. } | ParsedNodeRef::EventId { .. } | ParsedNodeRef::Series { .. } => {
            (utf16_len(node_ref) <= MAX_MARK_QUEST_ID).then(|| MarkTarget {
                quest_id: node_ref.to_owned(),
                part_id: None,
            })
        }
        ParsedNodeRef::Achievement { .. } | ParsedNodeRef::User { .. } => None,
    }
}

/// `eventRef`: the ref an event's mark is stored under, its source when it has one that fits.
pub fn event_ref(event_id: &str, source_key: Option<&str>) -> String {
    if let Some(key) = source_key.filter(|key| !key.is_empty()) {
        let by_source = format!("ev:{key}");
        if mark_target(&by_source).is_some() {
            return by_source;
        }
    }
    format!("ev:id:{event_id}")
}

/// `questMarkId`.
pub fn quest_mark_id(game_id: &str, quest_id: &str, part_id: Option<&str>) -> String {
    match part_id {
        Some(part) => format!("{game_id}|{quest_id}|{part}"),
        None => format!("{game_id}|{quest_id}"),
    }
}

/// `questMarkIndex`: live marks of one game, by mark id.
pub fn quest_mark_index<'a>(marks: &'a [QuestMark], game_id: &str) -> HashMap<&'a str, QuestState> {
    marks
        .iter()
        .filter(|mark| !mark.deleted && mark.game_id == game_id)
        .map(|mark| (mark.id.as_str(), mark.state))
        .collect()
}

/// The two mark rows an event's progress can live in.
fn event_mark_ids(game_id: &str, event_id: &str, source_key: Option<&str>) -> [Option<String>; 2] {
    [
        Some(quest_mark_id(game_id, &format!("ev:id:{event_id}"), None)),
        source_key
            .filter(|key| !key.is_empty())
            .map(|key| quest_mark_id(game_id, &format!("ev:{key}"), None)),
    ]
}

/// `eventMark`: the newer of the event's two possible mark rows, live or cleared.
pub fn event_mark<'a>(
    marks: &'a [QuestMark],
    game_id: &str,
    event_id: &str,
    source_key: Option<&str>,
) -> Option<&'a QuestMark> {
    let ids = event_mark_ids(game_id, event_id, source_key);
    let mut newest: Option<&QuestMark> = None;
    for mark in marks {
        if !ids.iter().flatten().any(|id| *id == mark.id) {
            continue;
        }
        if newest.is_none_or(|current| compare_hlc(&mark.clock(), &current.clock()) == Ordering::Greater) {
            newest = Some(mark);
        }
    }
    newest
}

/// An event's three states (`EventProgress`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventProgress {
    None,
    Partial,
    Done,
}

/// Steps from not started to done: partly done, then done.
pub const EVENT_STEPS: f64 = 2.0;

/// `eventProgress`: `done` is the authority; any ticked part short of done is partial.
pub fn event_progress(done: bool, parts_done: Option<f64>) -> EventProgress {
    if done {
        EventProgress::Done
    } else if parts_done.is_some_and(|n| n.is_finite() && n > 0.0) {
        EventProgress::Partial
    } else {
        EventProgress::None
    }
}

/// `eventStatus`: a mark is the authority once one exists (a cleared one reads as
/// not started); without one, the row's legacy `done` / `partsDone` decide.
pub fn event_status(marks: &[QuestMark], event: &EventRow) -> EventProgress {
    match event_mark(marks, &event.game_id, &event.id, event.source_key.as_deref()) {
        None => event_progress(event.done, event.parts_done),
        Some(mark) if mark.deleted => EventProgress::None,
        Some(mark) => match mark.state {
            QuestState::Done => EventProgress::Done,
            QuestState::Partial => EventProgress::Partial,
            QuestState::Skipped => EventProgress::None,
        },
    }
}

/// `eventProgressPatch`: the fields to save for a state, keeping a stored `parts`
/// count. Returns `(parts, partsDone, done)`; `parts` None clears the field.
pub fn event_progress_patch(
    parts: Option<f64>,
    parts_done: Option<f64>,
    progress: EventProgress,
) -> (Option<f64>, f64, bool) {
    let done = progress == EventProgress::Done;
    match parts.filter(|parts| *parts > 0.0) {
        None => {
            let steps = match progress {
                EventProgress::Done => EVENT_STEPS,
                EventProgress::Partial => 1.0,
                EventProgress::None => 0.0,
            };
            (None, steps, done)
        }
        Some(parts) => {
            // `event.partsDone || 1`: absent, zero and NaN all read as one.
            let ticked = parts_done.filter(|n| *n != 0.0 && !n.is_nan()).unwrap_or(1.0);
            let tally = match progress {
                EventProgress::Done => parts,
                EventProgress::Partial => crate::js::max(1.0, crate::js::min(parts - 1.0, ticked)),
                EventProgress::None => 0.0,
            };
            (Some(parts), tally, done)
        }
    }
}

/// `achievementLedgerId`: the one ledger row of an account.
pub fn achievement_ledger_id(game_id: &str) -> String {
    format!("ach:{game_id}")
}

/// `achievementCode`: 0 cleared, 1 done, 2 skipped, 3 partial.
pub fn achievement_code(state: Option<QuestState>) -> u8 {
    match state {
        None => 0,
        Some(QuestState::Done) => 1,
        Some(QuestState::Skipped) => 2,
        Some(QuestState::Partial) => 3,
    }
}

/// `achievementCodeState`.
pub fn achievement_code_state(code: f64) -> Option<QuestState> {
    match code as i64 {
        1 if code == 1.0 => Some(QuestState::Done),
        2 if code == 2.0 => Some(QuestState::Skipped),
        3 if code == 3.0 => Some(QuestState::Partial),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quest(quest_id: &str, part_id: Option<&str>) -> Option<ParsedNodeRef> {
        Some(ParsedNodeRef::Quest {
            quest_id: quest_id.into(),
            part_id: part_id.map(Into::into),
        })
    }

    #[test]
    fn parses_every_kind() {
        assert_eq!(parse_node_ref("archon-ch7-act5"), quest("archon-ch7-act5", None));
        assert_eq!(parse_node_ref("archon-ch7-act5|2"), quest("archon-ch7-act5", Some("2")));
        assert_eq!(
            parse_node_ref("my:abc|1"),
            Some(ParsedNodeRef::Custom {
                quest_id: "my:abc".into(),
                part_id: Some("1".into())
            })
        );
        assert_eq!(
            parse_node_ref("ev:genshin:21970"),
            Some(ParsedNodeRef::Event {
                source_key: "genshin:21970".into()
            })
        );
        assert_eq!(
            parse_node_ref("ev:id:e1"),
            Some(ParsedNodeRef::EventId { event_id: "e1".into() })
        );
        assert_eq!(
            parse_node_ref("ser:chapter-vii"),
            Some(ParsedNodeRef::Series {
                slug: "chapter-vii".into()
            })
        );
        assert_eq!(
            parse_node_ref("ach:84517"),
            Some(ParsedNodeRef::Achievement { id: "84517".into() })
        );
        assert_eq!(parse_node_ref("u:x"), Some(ParsedNodeRef::User { id: "x".into() }));
    }

    #[test]
    fn rejects_malformed_refs() {
        let long = "x".repeat(401);
        for bad in [
            "",
            "Archon Act",
            "a|1|2",
            "a|",
            "ev:",
            "ev:a|b",
            "ev:id:",
            "my:",
            "ser:",
            long.as_str(),
        ] {
            assert_eq!(parse_node_ref(bad), None, "{bad}");
        }
    }

    #[test]
    fn marks_quests_parts_events_and_series_only() {
        let target = |quest_id: &str, part_id: Option<&str>| {
            Some(MarkTarget {
                quest_id: quest_id.into(),
                part_id: part_id.map(Into::into),
            })
        };
        assert_eq!(mark_target("q|3"), target("q", Some("3")));
        assert_eq!(mark_target("ev:genshin:1"), target("ev:genshin:1", None));
        assert_eq!(mark_target("ser:x"), target("ser:x", None));
        assert_eq!(mark_target("ach:1"), None);
        assert_eq!(mark_target("u:1"), None);
        assert_eq!(mark_target(&format!("ev:{}", "k".repeat(200))), None);
    }

    #[test]
    fn refers_to_an_event_by_source_when_it_fits() {
        assert_eq!(event_ref("e1", Some("genshin:21970")), "ev:genshin:21970");
        assert_eq!(event_ref("e9", None), "ev:id:e9");
        assert_eq!(event_ref("e9", Some(&"k".repeat(200))), "ev:id:e9");
    }

    #[test]
    fn progress_patches_keep_a_parts_tally() {
        assert_eq!(event_progress_patch(None, None, EventProgress::Done), (None, 2.0, true));
        assert_eq!(
            event_progress_patch(Some(3.0), None, EventProgress::Partial),
            (Some(3.0), 1.0, false)
        );
        assert_eq!(
            event_progress_patch(Some(3.0), Some(2.0), EventProgress::Done),
            (Some(3.0), 3.0, true)
        );
        assert_eq!(event_progress(false, Some(1.0)), EventProgress::Partial);
        assert_eq!(event_progress(false, Some(0.0)), EventProgress::None);
    }
}
