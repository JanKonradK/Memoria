//! The stylesheet, as named layers any Dioxus shell (desktop, mobile, web)
//! loads the same way: [`MemoriaApp`](crate::MemoriaApp) inlines it through
//! [`MemoriaStyles`], or a shell that bundles its own CSS takes
//! [`stylesheet`] (or the [`LAYERS`] one by one) and passes `include_styles: false`.
//!
//! Cascade order is fixed with `@layer`: tokens → palettes → primitives →
//! shell → today → views → looks, so a look's overrides always win.

use std::sync::OnceLock;

use dioxus::prelude::*;

use crate::state::{Choice, LookId, PaletteId, PaletteVariant, Theme};

/// One named part of the stylesheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyleLayer {
    /// The `@layer memoria.<id>` it is wrapped in.
    pub id: &'static str,
    pub purpose: &'static str,
    pub css: &'static str,
}

/// The hand-written layers, in cascade order. Palettes are generated (see [`palette_css`]).
pub const LAYERS: [StyleLayer; 6] = [
    StyleLayer {
        id: "tokens",
        purpose: "Base tokens: Memoria's dark and light surfaces, inks, type scale, motion",
        css: include_str!("../assets/tokens.css"),
    },
    StyleLayer {
        id: "primitives",
        purpose: "Buttons, pills, badges, sheet, popover, switch, segmented control, meters, capsule, avatar",
        css: include_str!("../assets/primitives.css"),
    },
    StyleLayer {
        id: "shell",
        purpose: "Root, title bar, rail (landscape) / dock (portrait) navigation, toasts",
        css: include_str!("../assets/shell.css"),
    },
    StyleLayer {
        id: "today",
        purpose: "Today: options sheet, pinboard, game-tinted step cards, Games overview",
        css: include_str!("../assets/today.css"),
    },
    StyleLayer {
        id: "views",
        purpose: "Calendar, Games, Backlog and Settings",
        css: include_str!("../assets/views.css"),
    },
    StyleLayer {
        id: "looks",
        purpose: "The eight looks, each under [data-look='…']",
        css: include_str!("../assets/looks.css"),
    },
];

/// The layer order statement every stylesheet starts with.
pub const LAYER_ORDER: &str = "@layer memoria.tokens, memoria.palettes, memoria.primitives, memoria.shell, memoria.today, memoria.views, memoria.looks;";

/// The selector a look's rules hang from.
pub fn look_selector(look: LookId) -> String {
    format!("[data-look='{}']", look.id())
}

/// Relative luminance of `rrggbb`, for picking ink on an accent.
fn luminance(hex: &str) -> f64 {
    let channel = |at: usize| {
        let value = f64::from(u8::from_str_radix(hex.get(at..at + 2).unwrap_or("00"), 16).unwrap_or(0)) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4)
}

/// Dark ink or light ink, whichever reads better on `hex`.
pub fn on_color(hex: &str) -> &'static str {
    let lum = luminance(hex);
    let dark = (lum + 0.05) / (luminance("0a0a0b") + 0.05);
    let light = (luminance("f4f4f6") + 0.05) / (lum + 0.05);
    if dark >= light { "#0a0a0b" } else { "#f4f4f6" }
}

fn rgb(hex: &str) -> [f64; 3] {
    let hex = hex.trim_start_matches('#');
    [0, 2, 4].map(|at| f64::from(u8::from_str_radix(hex.get(at..at + 2).unwrap_or("00"), 16).unwrap_or(0)))
}

/// `a` moved `t` of the way to `b`, in sRGB, as `rrggbb`.
fn mix(a: &str, b: &str, t: f64) -> String {
    let (a, b) = (rgb(a), rgb(b));
    let channel = |i: usize| (a[i] + (b[i] - a[i]) * t).round().clamp(0.0, 255.0) as u8;
    format!("{:02x}{:02x}{:02x}", channel(0), channel(1), channel(2))
}

/// WCAG contrast ratio between two `rrggbb` colours.
pub fn contrast(a: &str, b: &str) -> f64 {
    let (a, b) = (
        luminance(a.trim_start_matches('#')),
        luminance(b.trim_start_matches('#')),
    );
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    (hi + 0.05) / (lo + 0.05)
}

/// The text contrast a semantic hue must hold on every surface it sits on.
pub const LEGIBLE: f64 = 4.5;

/// `hue` as itself when it already reads at [`LEGIBLE`] on every one of
/// `grounds`, otherwise nudged toward the theme's ink (white on dark, black
/// on light) just far enough that it does. `rrggbb`.
pub fn legible(hue: &str, grounds: &[&str], theme: Theme) -> String {
    let toward = if theme == Theme::Dark { "ffffff" } else { "000000" };
    let hue = hue.trim_start_matches('#');
    (0..=40)
        .map(|step| mix(hue, toward, f64::from(step) / 40.0))
        .find(|candidate| grounds.iter().all(|ground| contrast(candidate, ground) >= LEGIBLE))
        .unwrap_or_else(|| toward.to_string())
}

/// Memoria's own semantic hues (tokens.css), per theme: what each palette's
/// legible hues start from.
fn base_hues(theme: Theme) -> [(&'static str, &'static str); 10] {
    match theme {
        Theme::Dark => [
            ("ok", "46d69c"),
            ("warn", "f2b65c"),
            ("danger", "ff6b78"),
            ("rose", "ff8ab6"),
            ("gold", "e0c07a"),
            ("tag-event", "7eaaff"),
            ("tag-banner", "c9a0ff"),
            ("tag-cycle", "46d69c"),
            ("tag-patch", "a6a8b2"),
            ("tag-maintenance", "ff6b78"),
        ],
        Theme::Light => [
            ("ok", "16784b"),
            ("warn", "935700"),
            ("danger", "c0283b"),
            ("rose", "b02a62"),
            ("gold", "86651c"),
            ("tag-event", "2a5bc4"),
            ("tag-banner", "7440b8"),
            ("tag-cycle", "16784b"),
            ("tag-patch", "60616b"),
            ("tag-maintenance", "c0283b"),
        ],
    }
}

/// A palette's semantic hues (`--color-ok`, `--color-danger`, the tag hues…),
/// each held to [`LEGIBLE`] on the palette's ground and raised surfaces, plus
/// the danger and warn washes mixed into its own ground.
pub fn hue_tokens(theme: Theme, colors: &PaletteVariant) -> Vec<(String, String)> {
    let grounds = [colors.ground, colors.raised];
    let base = base_hues(theme);
    let mut tokens: Vec<(String, String)> = base
        .iter()
        .map(|(name, hue)| (format!("--color-{name}"), format!("#{}", legible(hue, &grounds, theme))))
        .collect();
    let wash = if theme == Theme::Dark { 0.14 } else { 0.09 };
    for (name, hue) in [("danger-bg", "danger"), ("warn-bg", "warn")] {
        let ink = base.iter().find(|(id, _)| *id == hue).map_or("888888", |(_, hex)| *hex);
        tokens.push((format!("--color-{name}"), format!("#{}", mix(colors.ground, ink, wash))));
    }
    tokens
}

fn variant_rule(palette: PaletteId, theme: Theme, colors: PaletteVariant) -> String {
    let toward = if theme == Theme::Dark { "black" } else { "white" };
    let panel = colors.panel.map_or_else(
        || format!("color-mix(in srgb, #{} 40%, #{})", colors.raised, colors.ground),
        |panel| format!("#{panel}"),
    );
    let inset = colors.inset.map_or_else(
        || format!("color-mix(in srgb, #{} 80%, {toward})", colors.ground),
        |inset| format!("#{inset}"),
    );
    let soft = colors.soft.unwrap_or(colors.fg);
    let hues: String = hue_tokens(theme, &colors)
        .iter()
        .map(|(name, value)| format!("  {name}: {value};\n"))
        .collect();
    format!(
        ".memoria-root[data-palette='{id}'][data-theme='{theme}'] {{\n  \
         --color-surface-0: #{ground};\n  --color-surface-1: {panel};\n  --color-surface-2: #{raised};\n  \
         --color-inset: {inset};\n  --color-popover: #{raised};\n  --panel-hi: {panel};\n  --panel-lo: {panel};\n  \
         --color-fg: #{fg};\n  --color-fg-soft: #{soft};\n  --color-muted: #{muted};\n  \
         --color-dim: color-mix(in srgb, #{muted} 75%, #{ground});\n  --color-faint: #{faint};\n  \
         --color-fg-invert: #{ground};\n  --color-accent: #{accent};\n  --color-on-accent: {on_accent};\n  \
         --color-line-hairline: color-mix(in srgb, #{fg} 6%, #{ground});\n  \
         --color-line: color-mix(in srgb, #{fg} 10%, #{ground});\n  \
         --color-line-edge: color-mix(in srgb, #{fg} 16%, #{ground});\n  \
         --color-line-strong: color-mix(in srgb, #{fg} 24%, #{ground});\n{hues}}}\n",
        id = palette.id(),
        theme = theme.as_str(),
        ground = colors.ground,
        raised = colors.raised,
        fg = colors.fg,
        muted = colors.muted,
        faint = colors.faint,
        accent = colors.accent,
        on_accent = on_color(colors.accent),
    )
}

/// Every palette but Memoria's (which is the base tokens) under both themes.
pub fn palette_css() -> String {
    PaletteId::ALL
        .iter()
        .copied()
        .filter(|palette| *palette != PaletteId::Memoria)
        .flat_map(|palette| {
            [Theme::Dark, Theme::Light].map(|theme| variant_rule(palette, theme, palette.variant(theme)))
        })
        .collect()
}

/// The whole stylesheet: the layer order, then each layer wrapped in its `@layer`.
pub fn stylesheet() -> &'static str {
    static SHEET: OnceLock<String> = OnceLock::new();
    SHEET.get_or_init(|| {
        let mut sheet = String::from(LAYER_ORDER);
        sheet.push('\n');
        for layer in LAYERS {
            sheet.push_str(&format!("@layer memoria.{} {{\n{}\n}}\n", layer.id, layer.css));
            if layer.id == "tokens" {
                sheet.push_str(&format!("@layer memoria.palettes {{\n{}}}\n", palette_css()));
            }
        }
        sheet
    })
}

/// Inlines [`stylesheet`] as one `<style>` element.
#[component]
pub fn MemoriaStyles() -> Element {
    rsx! {
        style { id: "memoria-styles", dangerous_inner_html: stylesheet() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_look_has_rules_except_classic() {
        let looks = LAYERS
            .iter()
            .find(|layer| layer.id == "looks")
            .map(|layer| layer.css)
            .unwrap_or_default();
        for look in LookId::ALL.iter().copied().filter(|look| *look != LookId::Classic) {
            assert!(looks.contains(&look_selector(look)), "{} has no rules", look.id());
        }
    }

    #[test]
    fn palettes_cover_both_themes() {
        let css = palette_css();
        for palette in PaletteId::ALL
            .iter()
            .copied()
            .filter(|palette| *palette != PaletteId::Memoria)
        {
            for theme in ["dark", "light"] {
                let selector = format!("[data-palette='{}'][data-theme='{theme}']", palette.id());
                assert!(css.contains(&selector), "missing {selector}");
            }
        }
        assert!(!css.contains("data-palette='memoria'"));
    }

    #[test]
    fn every_palette_hue_is_legible_on_its_surfaces() {
        for palette in PaletteId::ALL.iter().copied() {
            for theme in [Theme::Dark, Theme::Light] {
                let colors = palette.variant(theme);
                for (name, value) in hue_tokens(theme, &colors) {
                    if name.ends_with("-bg") {
                        continue;
                    }
                    for ground in [colors.ground, colors.raised] {
                        let ratio = contrast(&value, ground);
                        assert!(
                            ratio >= LEGIBLE,
                            "{} {theme:?} {name} {value} on #{ground}: {ratio:.2}",
                            palette.id()
                        );
                    }
                }
            }
        }
        let css = palette_css();
        for token in [
            "--color-ok:",
            "--color-warn:",
            "--color-danger:",
            "--color-danger-bg:",
            "--color-rose:",
            "--color-gold:",
            "--color-tag-banner:",
        ] {
            assert!(css.contains(token), "{token}");
        }
    }

    #[test]
    fn legible_keeps_a_hue_that_already_reads() {
        assert_eq!(legible("46d69c", &["121317"], Theme::Dark), "46d69c");
        let nudged = legible("46d69c", &["ffffff"], Theme::Light);
        assert!(contrast(&nudged, "ffffff") >= LEGIBLE);
    }

    #[test]
    fn accent_ink_contrasts() {
        assert_eq!(on_color("fabd2f"), "#0a0a0b");
        assert_eq!(on_color("0a5bd3"), "#f4f4f6");
    }

    #[test]
    fn stylesheet_is_layered_in_order() {
        let sheet = stylesheet();
        assert!(sheet.starts_with(LAYER_ORDER));
        let at = |id: &str| sheet.find(&format!("@layer memoria.{id} {{")).unwrap_or(usize::MAX);
        let order = ["tokens", "palettes", "primitives", "shell", "today", "views", "looks"];
        assert!(order.windows(2).all(|pair| at(pair[0]) < at(pair[1])));
    }
}
