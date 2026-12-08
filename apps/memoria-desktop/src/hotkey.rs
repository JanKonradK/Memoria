//! The snip shortcut. Reads `Ctrl+Shift+M`-style specs by the Tauri shell's
//! rules (connectors/capture.rs `parse_accelerator`) into global-hotkey's
//! `HotKey`, and walks a fallback list when another app already holds one:
//! a taken shortcut is a status to show, never a reason to stop.

use global_hotkey::hotkey::{Code, HotKey, Modifiers};

/// Memoria's own capture default, then one the Tauri app does not use, so a
/// copy running beside it still gets a shortcut.
pub const DEFAULT_SHORTCUT: &str = "Ctrl+Shift+M";
pub const FALLBACK_SHORTCUT: &str = "Alt+Shift+S";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accelerator {
    pub hotkey: HotKey,
    /// The normalised name, such as `Ctrl+Shift+M`.
    pub display: String,
}

fn key_code(key: &str) -> Option<(Code, String, bool)> {
    if matches!(key, "printscreen" | "prtsc" | "prtscn" | "prtscr" | "print") {
        return Some((Code::PrintScreen, "PrintScreen".into(), true));
    }
    if let [byte] = key.as_bytes() {
        let upper = byte.to_ascii_uppercase() as char;
        let code = match upper {
            'A'..='Z' => letter(upper),
            '0'..='9' => digit(upper),
            _ => None,
        }?;
        return Some((code, upper.to_string(), false));
    }
    let number: u8 = key.strip_prefix('f')?.parse().ok()?;
    const F: [Code; 12] = [
        Code::F1,
        Code::F2,
        Code::F3,
        Code::F4,
        Code::F5,
        Code::F6,
        Code::F7,
        Code::F8,
        Code::F9,
        Code::F10,
        Code::F11,
        Code::F12,
    ];
    let code = F.get(usize::from(number.checked_sub(1)?))?;
    Some((*code, format!("F{number}"), true))
}

fn letter(c: char) -> Option<Code> {
    use Code::*;
    const LETTERS: [Code; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO, KeyP, KeyQ, KeyR,
        KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    LETTERS.get((c as u8).checked_sub(b'A')? as usize).copied()
}

fn digit(c: char) -> Option<Code> {
    use Code::*;
    const DIGITS: [Code; 10] = [
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ];
    DIGITS.get((c as u8).checked_sub(b'0')? as usize).copied()
}

/// Ctrl, Alt, Shift and Win with one of A-Z, 0-9, F1-F12 or PrintScreen. A
/// letter or digit needs Ctrl, Alt or Win.
pub fn parse(spec: &str) -> Result<Accelerator, String> {
    let invalid = || "Choose a shortcut such as Ctrl+Shift+M.".to_string();
    if spec.len() > 64 {
        return Err(invalid());
    }
    let mut modifiers = Modifiers::empty();
    let mut key: Option<(Code, String, bool)> = None;
    for part in spec.split('+').map(str::trim) {
        if part.is_empty() {
            return Err(invalid());
        }
        let lower = part.to_ascii_lowercase();
        let modifier = match lower.as_str() {
            "ctrl" | "control" => Modifiers::CONTROL,
            "alt" => Modifiers::ALT,
            "shift" => Modifiers::SHIFT,
            "win" | "windows" | "super" | "meta" => Modifiers::SUPER,
            _ => Modifiers::empty(),
        };
        if !modifier.is_empty() {
            if modifiers.contains(modifier) {
                return Err(invalid());
            }
            modifiers |= modifier;
            continue;
        }
        if key.is_some() {
            return Err("Use one key with Ctrl, Alt, Shift or Win.".into());
        }
        key = Some(key_code(&lower).ok_or_else(invalid)?);
    }
    let (code, name, alone) = key.ok_or_else(invalid)?;
    if (modifiers - Modifiers::SHIFT).is_empty() && !alone {
        return Err("Add Ctrl, Alt or Win to the shortcut.".into());
    }
    let mut display: Vec<&str> = [
        (Modifiers::CONTROL, "Ctrl"),
        (Modifiers::ALT, "Alt"),
        (Modifiers::SHIFT, "Shift"),
        (Modifiers::SUPER, "Win"),
    ]
    .iter()
    .filter(|(flag, _)| modifiers.contains(*flag))
    .map(|(_, label)| *label)
    .collect();
    display.push(&name);
    let mods = (!modifiers.is_empty()).then_some(modifiers);
    Ok(Accelerator {
        hotkey: HotKey::new(mods, code),
        display: display.join("+"),
    })
}

/// The asked-for shortcut first (an unreadable one is skipped, not fatal),
/// then the defaults, without repeats.
pub fn candidates(wanted: Option<&str>) -> Vec<Result<Accelerator, (String, String)>> {
    let mut out: Vec<Result<Accelerator, (String, String)>> = Vec::new();
    let specs = wanted.into_iter().chain([DEFAULT_SHORTCUT, FALLBACK_SHORTCUT]);
    for spec in specs {
        let parsed = parse(spec).map_err(|error| (spec.to_string(), error));
        let repeat = out.iter().any(|seen| match (seen, &parsed) {
            (Ok(a), Ok(b)) => a.hotkey == b.hotkey,
            _ => false,
        });
        if !repeat {
            out.push(parsed);
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyStatus {
    Pending,
    /// Held. `fallback`: not the first choice, which another app holds.
    Registered {
        display: String,
        fallback: bool,
    },
    /// Every candidate failed; each with its reason.
    Unavailable {
        tried: Vec<(String, String)>,
    },
}

impl HotkeyStatus {
    pub fn label(&self) -> String {
        match self {
            Self::Pending => "…".into(),
            Self::Registered {
                display,
                fallback: false,
            } => display.clone(),
            Self::Registered {
                display,
                fallback: true,
            } => format!("{display} (fallback)"),
            Self::Unavailable { .. } => "Unavailable".into(),
        }
    }

    pub fn data(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Registered { fallback: false, .. } => "registered",
            Self::Registered { fallback: true, .. } => "fallback",
            Self::Unavailable { .. } => "unavailable",
        }
    }
}

/// Registers the first candidate `register` accepts. `register` is the real
/// OS call in the app and a stub in tests.
pub fn register_first<H>(
    candidates: Vec<Result<Accelerator, (String, String)>>,
    mut register: impl FnMut(&Accelerator) -> Result<H, String>,
) -> (Option<H>, HotkeyStatus) {
    let mut tried = Vec::new();
    for candidate in candidates {
        match candidate {
            Ok(accelerator) => match register(&accelerator) {
                Ok(handle) => {
                    let status = HotkeyStatus::Registered {
                        display: accelerator.display,
                        fallback: !tried.is_empty(),
                    };
                    return (Some(handle), status);
                }
                Err(error) => tried.push((accelerator.display, error)),
            },
            Err(unreadable) => tried.push(unreadable),
        }
    }
    (None, HotkeyStatus::Unavailable { tried })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accelerators_parse_and_normalise_like_tauri() {
        let default = parse(DEFAULT_SHORTCUT).unwrap();
        assert_eq!(
            default.hotkey,
            HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyM)
        );
        assert_eq!(default.display, "Ctrl+Shift+M");
        assert_eq!(parse("shift + control + m").unwrap().display, "Ctrl+Shift+M");
        let alt_win = parse("Alt+Win+5").unwrap();
        assert_eq!(
            alt_win.hotkey,
            HotKey::new(Some(Modifiers::ALT | Modifiers::SUPER), Code::Digit5)
        );
        assert_eq!(alt_win.display, "Alt+Win+5");
        let f9 = parse("F9").unwrap();
        assert_eq!((f9.hotkey, f9.display.as_str()), (HotKey::new(None, Code::F9), "F9"));
        assert_eq!(parse("F12").unwrap().hotkey.key, Code::F12);
        assert_eq!(parse("Ctrl+PrtSc").unwrap().display, "Ctrl+PrintScreen");
        assert!(parse("Shift+F9").is_ok());
        for bad in [
            "A",
            "Shift+A",
            "5",
            "Shift+5",
            "",
            "Ctrl",
            "Ctrl+",
            "Ctrl+Ctrl+M",
            "Ctrl+M+N",
            "Ctrl+F13",
            "Ctrl+F0",
            "Ctrl+Space",
            "Ctrl+Shift+MM",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse(&"Ctrl+".repeat(20)).is_err());
    }

    #[test]
    fn global_hotkey_agrees_on_the_parsed_key() {
        // The registry keys shortcuts by id; the same chord parsed two ways must match.
        let ours = parse("Ctrl+Shift+M").unwrap().hotkey;
        let theirs: HotKey = "control+shift+KeyM".parse().unwrap();
        assert_eq!(ours.id(), theirs.id());
    }

    #[test]
    fn candidates_put_the_wish_first_and_skip_repeats() {
        let list = candidates(Some("ctrl+shift+m"));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].as_ref().unwrap().display, "Ctrl+Shift+M");
        assert_eq!(list[1].as_ref().unwrap().display, "Alt+Shift+S");
        let custom = candidates(Some("Alt+Win+5"));
        assert_eq!(custom.len(), 3);
        let unreadable = candidates(Some("Ctrl+Space"));
        assert_eq!(unreadable[0].as_ref().unwrap_err().0, "Ctrl+Space");
    }

    #[test]
    fn a_taken_shortcut_falls_back_without_failing() {
        let (handle, status) = register_first(candidates(None), |a| {
            if a.display == "Ctrl+Shift+M" {
                Err("already registered".into())
            } else {
                Ok(7)
            }
        });
        assert_eq!(handle, Some(7));
        assert_eq!(
            status,
            HotkeyStatus::Registered {
                display: "Alt+Shift+S".into(),
                fallback: true
            }
        );
        assert_eq!(status.label(), "Alt+Shift+S (fallback)");
        assert_eq!(status.data(), "fallback");
    }

    #[test]
    fn every_shortcut_taken_reports_each_reason() {
        let (handle, status) = register_first::<()>(candidates(Some("Ctrl+Space")), |_| Err("taken".into()));
        assert!(handle.is_none());
        let HotkeyStatus::Unavailable { tried } = &status else {
            panic!("{status:?}")
        };
        assert_eq!(tried.len(), 3);
        assert_eq!(tried[0].0, "Ctrl+Space");
        assert_eq!(tried[1], ("Ctrl+Shift+M".to_string(), "taken".to_string()));
        assert_eq!(status.data(), "unavailable");
        let (_, first) = register_first(candidates(None), |_| Ok(()));
        assert_eq!(first.label(), "Ctrl+Shift+M");
    }
}
