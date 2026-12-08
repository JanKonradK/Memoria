//! Stylesheets, faces and the icon, compiled into the binary. The CSS goes
//! into each window's `<head>` so the first paint is already Memoria's; the
//! DM Sans faces are served from memory under `/fonts/` (no dx bundling).
//!
//! The main window takes memoria-ui's layered stylesheet (tokens, the eight
//! looks, the eleven palettes, every place) plus the title bar and the
//! desktop's own pieces. The snip overlay has no app in it: the base tokens
//! and its own rules are enough.

use dioxus::desktop::wry::http::{Response, StatusCode};
use dioxus::desktop::{AssetRequest, use_asset_handler};

pub const TOKENS: &str = include_str!("../assets/tokens.css");
pub const CHROME: &str = include_str!("../assets/chrome.css");
pub const DESKTOP: &str = include_str!("../assets/desktop.css");
pub const SNIP: &str = include_str!("../assets/snip.css");
pub const ICON: &[u8] = include_bytes!("../assets/memoria.ico");

/// The weights the app loads (main.tsx), latin only.
const FONTS: [(&str, u16, &[u8]); 4] = [
    (
        "dm-sans-latin-400-normal.woff2",
        400,
        include_bytes!("../assets/fonts/dm-sans-latin-400-normal.woff2"),
    ),
    (
        "dm-sans-latin-500-normal.woff2",
        500,
        include_bytes!("../assets/fonts/dm-sans-latin-500-normal.woff2"),
    ),
    (
        "dm-sans-latin-600-normal.woff2",
        600,
        include_bytes!("../assets/fonts/dm-sans-latin-600-normal.woff2"),
    ),
    (
        "dm-sans-latin-700-normal.woff2",
        700,
        include_bytes!("../assets/fonts/dm-sans-latin-700-normal.woff2"),
    ),
];
pub const FONT_ROUTE: &str = "fonts";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Main,
    Snip,
}

impl Surface {
    pub fn data(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Snip => "snip",
        }
    }
}

fn font_faces() -> String {
    FONTS
        .iter()
        .map(|(file, weight, _)| {
            format!(
                "@font-face{{font-family:'DM Sans';font-style:normal;font-display:swap;font-weight:{weight};\
                 src:url('/{FONT_ROUTE}/{file}') format('woff2');}}"
            )
        })
        .collect()
}

/// The `<head>` each window opens with. The main window's look, theme and
/// palette live on memoria-ui's root element, not on `<html>`.
pub fn head(surface: Surface) -> String {
    let faces = font_faces();
    match surface {
        Surface::Main => format!(
            "<meta name=\"color-scheme\" content=\"dark light\">             <script>document.documentElement.dataset.surface='main'</script>             <style>{faces}
{ui}
{CHROME}
{DESKTOP}</style>",
            ui = memoria_ui::stylesheet(),
        ),
        Surface::Snip => format!(
            "<meta name=\"color-scheme\" content=\"dark light\">             <script>(function(r){{r.dataset.surface='snip';r.dataset.theme='dark';}})(document.documentElement)</script>             <style>{faces}
{TOKENS}
{SNIP}</style>"
        ),
    }
}

/// The bytes for `/fonts/<file>`, if it is one of ours.
pub fn font(path: &str) -> Option<&'static [u8]> {
    let file = path
        .trim_start_matches('/')
        .strip_prefix(FONT_ROUTE)?
        .strip_prefix('/')?;
    FONTS
        .iter()
        .find(|(name, _, _)| *name == file)
        .map(|(_, _, bytes)| *bytes)
}

fn font_response(request: &AssetRequest) -> Response<Vec<u8>> {
    match font(request.uri().path()) {
        Some(bytes) => Response::builder()
            .header("Content-Type", "font/woff2")
            .header("Cache-Control", "max-age=31536000, immutable")
            .body(bytes.to_vec()),
        None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
    }
    .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// Serves the faces. Each window has its own handler registry, so every root
/// component calls this.
pub fn use_memoria_assets() {
    use_asset_handler(FONT_ROUTE, |request, responder| {
        responder.respond(font_response(&request))
    });
    use_asset_handler("favicon.ico", |_, responder| {
        let icon = Response::builder()
            .header("Content-Type", "image/x-icon")
            .body(ICON.to_vec());
        responder.respond(icon.unwrap_or_else(|_| Response::new(Vec::new())));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn strip_comments(css: &str) -> String {
        let mut out = String::with_capacity(css.len());
        let mut rest = css;
        while let Some(open) = rest.find("/*") {
            out.push_str(&rest[..open]);
            rest = rest[open + 2..].split_once("*/").map_or("", |(_, after)| after);
        }
        out.push_str(rest);
        out
    }

    /// `--color-*: value` pairs of the first block opened by `selector`.
    fn colours(css: &str, selector: &str) -> BTreeMap<String, String> {
        let css = strip_comments(css);
        let start = css.find(selector).unwrap_or_else(|| panic!("{selector} not found"));
        let body = &css[start..];
        let body = &body[body.find('{').unwrap() + 1..];
        let end = body.find('}').unwrap();
        body[..end]
            .split(';')
            .filter_map(|decl| {
                let (name, value) = decl.split_once(':')?;
                let name = name.trim();
                name.starts_with("--color-")
                    .then(|| (name.to_string(), value.trim().to_string()))
            })
            .collect()
    }

    #[test]
    fn the_main_head_carries_memoria_ui_the_chrome_and_the_faces() {
        let head = head(Surface::Main);
        for (name, css) in [
            ("ui", memoria_ui::stylesheet()),
            ("chrome", CHROME),
            ("desktop", DESKTOP),
        ] {
            assert!(head.contains(css), "{name} missing from <head>");
        }
        assert!(
            !head.contains(TOKENS),
            "the spike's unlayered tokens would beat memoria-ui's layers"
        );
        assert!(head.contains("dataset.surface='main'"));
        assert!(
            !head.contains("dataset.look"),
            "a look on <html> would root a second look scope"
        );
        assert_eq!(head.matches("@font-face").count(), 4);
        assert!(head.contains("url('/fonts/dm-sans-latin-600-normal.woff2')"));
        assert!(!head.contains("</style><style>"), "one stylesheet, one parse");
    }

    #[test]
    fn the_snip_head_is_tokens_and_its_own_rules() {
        let head = head(Surface::Snip);
        assert!(head.contains("dataset.surface='snip'"));
        assert!(head.contains(TOKENS) && head.contains(SNIP));
        assert!(!head.contains(memoria_ui::stylesheet()));
    }

    #[test]
    fn stylesheets_keep_balanced_braces_and_their_selectors() {
        for css in [TOKENS, CHROME, DESKTOP, SNIP] {
            assert_eq!(css.matches('{').count(), css.matches('}').count());
        }
        assert!(CHROME.contains("app-region: drag"));
        for selector in [
            ".shell-strip",
            ".resize-edge.n",
            "[data-look='glass'] .window-chrome",
            "--titlebar-h: 32px",
        ] {
            assert!(DESKTOP.contains(selector), "{selector}");
        }
        assert!(SNIP.contains(".snip-box") && SNIP.contains(":root[data-surface='snip']"));
        // Custom properties and desktop-only classes: no element resets over memoria-ui.
        for reset in [
            "
button {",
            "
input {",
            "
body {",
            "
* {",
        ] {
            assert!(!DESKTOP.contains(reset), "{reset}");
        }
    }

    #[test]
    fn faces_are_served_by_name_and_nothing_else() {
        let bytes = font("/fonts/dm-sans-latin-400-normal.woff2").unwrap();
        assert_eq!(&bytes[..4], b"wOF2");
        assert!(font("/fonts/dm-sans-latin-700-normal.woff2").is_some());
        assert!(font("/fonts/../tokens.css").is_none());
        assert!(font("/fonts/").is_none());
        assert!(font("/other/dm-sans-latin-400-normal.woff2").is_none());
        let request = dioxus::desktop::wry::http::Request::builder()
            .uri("/fonts/missing.woff2")
            .body(Vec::new())
            .unwrap();
        assert_eq!(font_response(&request).status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn the_icon_is_an_ico() {
        assert_eq!(&ICON[..4], &[0, 0, 1, 0]);
    }

    #[test]
    fn tokens_still_match_the_app() {
        let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/src/index.css");
        let Ok(source) = std::fs::read_to_string(&app) else {
            eprintln!("skipped: {} is not here", app.display());
            return;
        };
        for (ours, theirs) in [
            (":root {", "@theme {"),
            (":root[data-theme='light'] {", ":root[data-theme='light'] {"),
        ] {
            let mine = colours(TOKENS, ours);
            let app = colours(&source, theirs);
            assert!(mine.len() >= 40, "{ours}: only {} colours", mine.len());
            for (name, value) in &mine {
                assert_eq!(
                    app.get(name),
                    Some(value),
                    "{name} drifted from app/src/index.css ({theirs})"
                );
            }
        }
    }
}
