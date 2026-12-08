//! The parts of the preset library the connectors read: each game's identity and its bars' caps.
//!
//! A copy of `shared/src/presets.ts` (key, name, short and resources only), kept in the same order
//! because matching walks it in order. Presets are data: change them there and here together until
//! the catalogs crate owns them.

use crate::model::Game;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresetResource {
    pub name: &'static str,
    pub cap: f64,
    pub reserve_cap: f64,
    pub reserve_label: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preset {
    pub key: &'static str,
    pub name: &'static str,
    pub short: &'static str,
    pub resources: &'static [PresetResource],
}

const fn bar(name: &'static str, cap: f64) -> PresetResource {
    PresetResource {
        name,
        cap,
        reserve_cap: 0.0,
        reserve_label: None,
    }
}

const fn reserved(name: &'static str, cap: f64, reserve_cap: f64, label: &'static str) -> PresetResource {
    PresetResource {
        name,
        cap,
        reserve_cap,
        reserve_label: Some(label),
    }
}

pub static PRESETS: [Preset; 10] = [
    Preset {
        key: "genshin",
        name: "Genshin Impact",
        short: "Genshin",
        resources: &[
            bar("Original Resin", 200.0),
            bar("Condensed Resin", 5.0),
            bar("Realm Currency", 2400.0),
        ],
    },
    Preset {
        key: "hsr",
        name: "Honkai: Star Rail",
        short: "HSR",
        resources: &[reserved("Trailblaze Power", 300.0, 2400.0, "Reserved Trailblaze Power")],
    },
    Preset {
        key: "zzz",
        name: "Zenless Zone Zero",
        short: "ZZZ",
        resources: &[reserved("Battery Charge", 240.0, 2400.0, "Backup Battery Charge")],
    },
    Preset {
        key: "wuwa",
        name: "Wuthering Waves",
        short: "WuWa",
        resources: &[reserved("Waveplates", 240.0, 480.0, "Waveplate Crystals")],
    },
    Preset {
        key: "nte",
        name: "Neverness to Everness",
        short: "NTE",
        resources: &[
            reserved("Character Pixels", 240.0, 2400.0, "Photo Paper Supply"),
            bar("City Stamina", 700.0),
        ],
    },
    Preset {
        key: "lads",
        name: "Love and Deepspace",
        short: "LADS",
        resources: &[bar("Stamina", 120.0), bar("Vitality", 480.0)],
    },
    Preset {
        key: "uma",
        name: "Umamusume: Pretty Derby",
        short: "Uma",
        resources: &[bar("TP", 100.0), bar("RP", 5.0)],
    },
    Preset {
        key: "nikke",
        name: "Goddess of Victory: Nikke",
        short: "NIKKE",
        resources: &[bar("Interception attempts", 3.0), bar("Outpost Defense", 24.0)],
    },
    Preset {
        key: "endfield",
        name: "Arknights: Endfield",
        short: "Endfield",
        resources: &[bar("Sanity", 360.0)],
    },
    Preset {
        key: "crumble",
        name: "CookieRun: Crumble",
        short: "Crumble",
        resources: &[bar("Auto Hunt", 8.0)],
    },
];

/// Shorts games once carried: a renamed legacy game with no preset key still finds its preset.
const LEGACY_SHORTS: [(&str, &[&str]); 1] = [("genshin", &["gi"])];

pub fn preset(key: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|preset| preset.key == key)
}

/// The preset a game was created from: by its stored key, else its short, a legacy short or its name.
pub fn preset_for_game(game: &Game) -> Option<&'static Preset> {
    let short = game.short.trim().to_lowercase();
    let name = game.name.trim().to_lowercase();
    game.preset_key
        .as_deref()
        .and_then(preset)
        .or_else(|| PRESETS.iter().find(|preset| preset.short.to_lowercase() == short))
        .or_else(|| {
            PRESETS.iter().find(|preset| {
                LEGACY_SHORTS
                    .iter()
                    .any(|(key, shorts)| *key == preset.key && shorts.contains(&short.as_str()))
            })
        })
        .or_else(|| PRESETS.iter().find(|preset| preset.name.to_lowercase() == name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(name: &str, short: &str, key: Option<&str>) -> Game {
        Game {
            name: name.into(),
            short: short.into(),
            preset_key: key.map(str::to_string),
            ..Game::default()
        }
    }

    #[test]
    fn games_find_their_preset() {
        assert_eq!(preset_for_game(&game("x", "y", Some("hsr"))).unwrap().key, "hsr");
        assert_eq!(preset_for_game(&game("x", " wuwa ", None)).unwrap().key, "wuwa");
        assert_eq!(preset_for_game(&game("x", "GI", None)).unwrap().key, "genshin");
        assert_eq!(
            preset_for_game(&game(" zenless zone zero", "z", None)).unwrap().key,
            "zzz"
        );
        assert!(preset_for_game(&game("x", "y", Some("nope"))).is_none());
        assert_eq!(PRESETS.len(), 10);
    }
}
