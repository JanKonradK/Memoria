# memoria-desktop

Memoria on Dioxus, Phase 0. This spike proves the Windows shell the Tauri app
relies on, and adds one real surface, Today Steps, rendered in RSX with
Memoria's own CSS.

It builds on its own: `Cargo.toml` has an empty `[workspace]`, so the build
goes into `apps/memoria-desktop/target/` and never touches
`desktop/tauri/target/release/Memoria.exe`.

## Commands

```sh
# from the repo root
cargo check --all-targets --manifest-path apps/memoria-desktop/Cargo.toml
cargo test --manifest-path apps/memoria-desktop/Cargo.toml
cargo clippy --all-targets --manifest-path apps/memoria-desktop/Cargo.toml
cargo run --manifest-path apps/memoria-desktop/Cargo.toml

# a second, isolated instance with CDP (both variables are needed)
MEMORIA_INSTANCE=spike MEMORIA_CDP_PORT=9333 cargo run --manifest-path apps/memoria-desktop/Cargo.toml
curl http://127.0.0.1:9333/json/list
```

| Variable | Effect |
| --- | --- |
| `MEMORIA_INSTANCE` | Gives the instance its own WebView2 profile at `%LOCALAPPDATA%/Memoria/dioxus/instances/<name>/webview` and the title `Memoria (<name>)`. Up to 32 ASCII letters or digits. |
| `MEMORIA_CDP_PORT` (or `MEMORIA_DEBUG_PORT`) | Adds `--remote-debugging-port`. It only works when `MEMORIA_INSTANCE` is set too, the same gating as Tauri. |
| `MEMORIA_SNIP_SHORTCUT` | Asks for a different global shortcut, such as `Ctrl+Alt+K`. |

Without an instance, the profile lives at `%LOCALAPPDATA%/Memoria/dioxus/webview`.
That keeps it away from the Tauri app's `EBWebView`.

`dx` (dioxus-cli) is not installed and plain `cargo` is enough. You need
`cargo install dioxus-cli` only for `dx serve` hot reload and `dx bundle`
installers.

## Versions

| Crate | Version |
| --- | --- |
| dioxus, dioxus-desktop | 0.7.10 (0.8 is still alpha) |
| tao / wry | 0.34.8 / 0.53.5 |
| tray-icon / muda | 0.21.3 / 0.17.2 |
| global-hotkey | 0.7.0 |
| webview2-com | 0.38.2 |
| jiff / tokio | 1.1.0 / 1.54.1 |

Built with rustc 1.100.0 on WebView2 Edg/158. The release exe is 4.5 MB
(`opt-level = "z"`, LTO, stripped). Fonts and CSS are compiled into it.

## What it proves

Each item below was checked on the running app, over CDP and with native
Win32 calls, except those under "Built, not yet driven by hand".

- **Frameless window and custom title bar.** The bar's computed style is
  `app-region: drag`. Maximize and restore work from the title bar.
- **Close-to-tray.** With "Keep running when closed" on, the close button and
  a native `WM_CLOSE` both hide the window, and Show / hide brings it back.
  With it off, they exit with code 0.
- **Global hotkey.** Ctrl+Shift+M was already taken on this machine, so it
  fell back to Alt+Shift+S without failing. A real key press opened the
  overlay. Quiet mode swallows the press but still counts it.
- **Snip overlay.** A second window: borderless, transparent, always on top,
  hidden from the taskbar, sized to the main window's monitor. Escape cancels
  it. A drag reports a physical-pixel rectangle back to the main window,
  checked with both CDP and a real mouse drag.
- **WebView2 setup.** Memoria's browser args, a custom data dir, and CDP per
  instance. DevTools and the context menu are on in debug builds and when CDP
  is set.
- **Today Steps.** Ported from `today-steps.tsx` with its markup, its classes
  and today-steps.css copied verbatim. It covers hour, reset and later groups,
  Other bars, the Done fold, a one-second countdown tick, inline energy edits
  (± steppers, A/S/D/F, Enter and Escape), +20 and Full, and task ticks.
- **Looks.** Default Dark, Default Light and Glass. Glass's `backdrop-filter`
  blur, its aurora ground and `@scope` rules all render in WebView2.
  `tokens_still_match_the_app` fails the tests if a `--color-*` token drifts
  from `app/src/index.css`.

Built, not yet driven by hand:

- **Tray menu.** Show / hide, Capture game screenshot, and two checks (Keep
  running when closed, Quiet mode) followed by Quit. The menu uses the same
  `Command` ids as the in-app chips, so a click runs the tested path, and
  `Tray::sync` keeps the checks in line. Nothing clicked the tray menu itself.
- **Window gestures.** A real mouse drag on the title bar, a double press to
  maximize (`drag_window` fallback), and resizing from the edges
  (`drag_resize_window`).

## Gotchas

Dioxus 0.7 desktop:

- `Config::new()` sets `always_on_top` in debug builds. `with_window` replaces
  the whole builder, so `window.rs` sets every attribute itself, including
  `with_always_on_top(false)`.
- Turning decorations off doesn't remove the default menu bar. Use
  `with_menu(None)`.
- `document::Title` sets only the native title, never `document.title`. CDP
  targets show "Dioxus app" until the page sets it with `eval`.
- The `&str` shortcut API unwraps a bad spec and panics. Parse into a
  `global_hotkey::HotKey` and call `window().create_shortcut`, which returns a
  `Result`. dioxus-desktop doesn't re-export `HotKey`, so depend on the same
  `global-hotkey` minor version.
- The tray's menu events arrive on `use_tray_menu_event_handler`, because the
  last receiver set wins. Both handlers are wired.
- `new_window` is async (`PendingDesktopContext`). Signals don't cross
  VirtualDoms, so the overlay reports back over an mpsc channel.
- `with_focused(true)` loses to Windows' foreground lock when the shortcut
  fires over another app: the overlay shows, but keys go to the old window.
  Call `set_focus()` after the window opens (tao's `force_window_active`).
- `with_windows_browser_args` replaces wry's defaults. Every webview on one
  profile must pass the same args, or WebView2 refuses to create the second
  one.
- DevTools follow the context menu: `with_disable_context_menu(false)`.
- Asset handlers are per window, so the overlay registers the fonts handler
  again. Without a `favicon.ico` handler, every load logs a 404.

Memoria's CSS:

- Any element with `data-look` roots a look scope. Put the look on `<html>`,
  as the app does, never on a wrapper, or the rows lose their background.

Undecorated tao windows:

- `with_undecorated_shadow(true)` brings back the drop shadow and the outside
  resize border. Maximized on a 2560×1440 monitor with the taskbar
  auto-hidden, the page measured 2559×1439. Check it with a visible taskbar.
- WebView2 keeps reporting `document.visibilityState === "visible"` while the
  window is hidden. Ask the window, not the page.

## Next

- Run on macOS and Linux. The tray and global hotkey are desktop-only:
  global-hotkey works on X11 only on Linux, and macOS needs an app menu. Gate
  them behind `cfg` before adding mobile targets.
- The snip overlay returns a rectangle. The screen capture itself (Tauri's
  `xcap` path) is not ported yet.
