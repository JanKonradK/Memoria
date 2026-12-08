//! Hybrid logical clocks (shared/src/hlc.ts).

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::js::compare_utf16;

/// The clock that orders every synced edit, including across clock rollback.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hlc {
    pub wall: i64,
    pub counter: i64,
    pub device: String,
}

impl Hlc {
    pub fn new(wall: i64, counter: i64, device: impl Into<String>) -> Self {
        Self {
            wall,
            counter,
            device: device.into(),
        }
    }
}

/// `compareHlc`: wall, then counter, then device name by UTF-16 code unit,
/// exactly as JS `<` compares strings. A device named with an emoji sorts
/// before one named with a CJK or halfwidth character in JS, and after it by
/// Rust's `str` order, so the device tie-break must not use `str::cmp`.
pub fn compare_hlc(a: &Hlc, b: &Hlc) -> Ordering {
    a.wall
        .cmp(&b.wall)
        .then(a.counter.cmp(&b.counter))
        .then_with(|| compare_utf16(&a.device, &b.device))
}

impl Ord for Hlc {
    fn cmp(&self, other: &Self) -> Ordering {
        compare_hlc(self, other)
    }
}

impl PartialOrd for Hlc {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_by_wall_then_counter_then_device() {
        assert_eq!(
            compare_hlc(&Hlc::new(2, 0, "a"), &Hlc::new(1, 9, "z")),
            Ordering::Greater
        );
        assert_eq!(
            compare_hlc(&Hlc::new(1, 1, "a"), &Hlc::new(1, 0, "z")),
            Ordering::Greater
        );
        assert_eq!(compare_hlc(&Hlc::new(1, 0, "a"), &Hlc::new(1, 0, "b")), Ordering::Less);
        assert_eq!(compare_hlc(&Hlc::new(1, 0, "a"), &Hlc::new(1, 0, "a")), Ordering::Equal);
    }

    #[test]
    fn breaks_device_ties_by_utf16_not_utf8() {
        let emoji = Hlc::new(5, 0, "😀 Pixel");
        let halfwidth = Hlc::new(5, 0, "｡ Tablet");
        // UTF-8 / code point order says the emoji is greater...
        assert_eq!(emoji.device.cmp(&halfwidth.device), Ordering::Greater);
        // ...but JS compares the lead surrogate 0xD83D with 0xFF61.
        assert_eq!(compare_hlc(&emoji, &halfwidth), Ordering::Less);
        assert!(emoji < halfwidth);
        assert_eq!(
            compare_hlc(&Hlc::new(5, 0, "𝒳"), &Hlc::new(5, 0, "\u{FFFF}")),
            Ordering::Less
        );
    }
}
