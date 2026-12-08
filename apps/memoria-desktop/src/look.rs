//! The three looks this slice proves: Classic in both themes, and Glass. A
//! look is the app's `data-theme` and `data-look` on `<html>` (app/src/looks.ts).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    DefaultDark,
    DefaultLight,
    Glass,
}

impl Look {
    pub const ALL: [Look; 3] = [Self::DefaultDark, Self::DefaultLight, Self::Glass];

    pub fn name(self) -> &'static str {
        match self {
            Self::DefaultDark => "Dark",
            Self::DefaultLight => "Light",
            Self::Glass => "Glass",
        }
    }

    pub fn theme(self) -> &'static str {
        match self {
            Self::DefaultLight => "light",
            Self::DefaultDark | Self::Glass => "dark",
        }
    }

    pub fn look(self) -> &'static str {
        match self {
            Self::Glass => "glass",
            Self::DefaultDark | Self::DefaultLight => "classic",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::DefaultDark => "default-dark",
            Self::DefaultLight => "default-light",
            Self::Glass => "glass",
        }
    }

    /// Puts the look on `<html>`, where the app's selectors read it.
    pub fn script(self) -> String {
        format!(
            "document.documentElement.dataset.theme='{}';document.documentElement.dataset.look='{}';",
            self.theme(),
            self.look()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_map_to_the_apps_attributes() {
        assert_eq!((Look::default().theme(), Look::default().look()), ("dark", "classic"));
        assert_eq!(
            (Look::DefaultLight.theme(), Look::DefaultLight.look()),
            ("light", "classic")
        );
        assert_eq!((Look::Glass.theme(), Look::Glass.look()), ("dark", "glass"));
        assert_eq!(
            Look::Glass.script(),
            "document.documentElement.dataset.theme='dark';document.documentElement.dataset.look='glass';"
        );
        let mut ids: Vec<_> = Look::ALL.iter().map(|look| look.id()).collect();
        ids.dedup();
        assert_eq!(ids.len(), 3);
    }

    #[test]
    fn every_look_has_rules_in_the_bundle() {
        for look in Look::ALL {
            let selector = format!("[data-look='{}']", look.look());
            assert!(crate::assets::LOOKS.contains(&selector), "{selector}");
        }
        assert!(crate::assets::TOKENS.contains(":root[data-theme='light']"));
    }
}
