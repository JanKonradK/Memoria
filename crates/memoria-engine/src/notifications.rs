//! `event-reward.ts`: what an event pays, for the notification plan's event
//! lines. The plan itself (`notification-plan.ts`) is not ported yet.

use std::sync::LazyLock;

use regex::Regex;

use crate::js::en_us;
use crate::presets::preset_for_game;

/// `PULL_CURRENCY`: each game's premium currency, the one pulls are bought with.
pub const PULL_CURRENCY: [(&str, &str); 10] = [
    ("genshin", "Primogems"),
    ("hsr", "Stellar Jade"),
    ("zzz", "Polychromes"),
    ("wuwa", "Astrite"),
    ("lads", "Diamonds"),
    ("uma", "Carats"),
    ("nikke", "Gems"),
    ("endfield", "Oroberyl"),
    ("nte", "Annulith"),
    ("crumble", "Crystals"),
];

static AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)([0-9]{1,3}(?:,[0-9]{3})+|[0-9]+)\s+(Primogems|Stellar Jade|Polychromes|Astrite|Diamonds|Carats|Gems|Oroberyl|Annulith|Crystals)\b",
    )
    .expect("a valid pattern")
});

/// The game an event belongs to, as `eventReward` reads it.
#[derive(Debug, Clone, Copy, Default)]
pub struct RewardGame<'a> {
    pub name: &'a str,
    pub short: &'a str,
    pub preset_key: Option<&'a str>,
}

/// `EventReward`.
#[derive(Debug, Clone, PartialEq)]
pub struct EventReward {
    pub amount: f64,
    pub currency: String,
    /// "420 Primogems".
    pub label: String,
}

/// `eventReward`: the feed's `reward`, or failing that an amount of the game's
/// currency stated in the notes.
pub fn event_reward(reward: Option<f64>, notes: Option<&str>, game: Option<RewardGame<'_>>) -> Option<EventReward> {
    if let Some(amount) = reward.filter(|value| *value != 0.0 && !value.is_nan()) {
        let key = game.and_then(|game| {
            game.preset_key
                .or_else(|| preset_for_game(game.name, game.short, None).map(|preset| preset.key.as_str()))
        });
        let currency = key
            .and_then(|key| PULL_CURRENCY.iter().find(|(k, _)| *k == key))
            .map_or("currency", |(_, currency)| *currency);
        return Some(EventReward {
            amount,
            currency: currency.to_owned(),
            label: format!("{} {currency}", en_us(amount)),
        });
    }
    let captures = AMOUNT.captures(notes.unwrap_or(""))?;
    let amount: f64 = captures[1].replace(',', "").parse().ok()?;
    let currency = captures[2].to_owned();
    (amount > 0.0).then(|| EventReward {
        amount,
        label: format!("{} {currency}", en_us(amount)),
        currency,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_feed_reward_then_the_notes() {
        let genshin = RewardGame {
            name: "Genshin Impact",
            short: "GI",
            preset_key: Some("genshin"),
        };
        assert_eq!(
            event_reward(Some(420.0), Some(""), Some(genshin)).unwrap().label,
            "420 Primogems"
        );
        assert_eq!(
            event_reward(Some(1600.0), None, Some(genshin)).unwrap().label,
            "1,600 Primogems"
        );
        assert_eq!(
            event_reward(None, Some("Explore five areas for 1,600 Primogems."), None)
                .unwrap()
                .amount,
            1600.0
        );
        assert_eq!(event_reward(None, Some("No currency here."), None), None);
        assert_eq!(event_reward(Some(50.0), None, None).unwrap().label, "50 currency");
        assert_eq!(event_reward(Some(0.0), Some("0 Astrite"), None), None);
    }
}
