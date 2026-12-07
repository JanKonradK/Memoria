# Memoria Design System — Porcelain Orrery

Memoria is a daily companion for ten live-service games, crafted with Apple macOS Sequoia / visionOS material precision: a frosted pearl or smoked carbon outer rail holding a floating continuous-squircle inner canvas, nested pastel-wash cards around crisp white or obsidian inset tiles, brushed titanium iconography, and calm compositor-driven motion.

## Visual Architecture

### Dual-Theme Surfaces

- **Light — Porcelain Mist**
  - Outer shell (`--shell`): frosted pearl-lavender (`#e8e9ee` derived from ground + accent)
  - Floating inner canvas (`--color-surface-0`): `#f7f7fa`
  - Cards & inset tiles (`--color-surface-1` / `--tile`): `#ffffff` → `#fafafc`
  - Raised chrome (`--color-surface-2`): `#eef0f5`
  - Wells & tracks (`--color-inset`): `#eceef3`
  - Ink ramp: `#1d1d22` (`fg`), `#34353d` (`fg-soft`), `#43444c` (`muted`), `#60616b` (`dim`, >= 5.29:1 AA over ground & inset)
- **Dark — Obsidian Smoked Glass**
  - Outer shell (`--shell`): velvet carbon `#0d0e11`
  - Floating inner canvas (`--color-surface-0`): `#121317`
  - Cards & inset tiles (`--color-surface-1`): `#1a1b20` → `#17181d`
  - Raised chrome (`--color-surface-2`): `#23242a`
  - Wells & tracks (`--color-inset`): `#0d0e11`
  - Ink ramp: `#f3f3f6` (`fg`), `#d9dae1` (`fg-soft`), `#c5c7d1` (`muted`), `#8e909c` (`dim`, >= 5.85:1 AA over ground & inset)

### Tactile Depth & Concentric Geometry

- **Ring, Rim & Ledge:** Every elevated surface uses a 1px top specular highlight (`--rim-hi`), a 1px perimeter hairline, and a 1px neutral bottom contact ledge (`--ledge`). Blur is reserved strictly for `--shadow-float` on true floating overlays (dialogs, popovers, sheets).
- **Nested Pastel Wash (`.envelope`, `.today-step`):** A game's identity color tints only the outer shell via `color-mix(in oklab, ...)`; inner tiles, energy steppers, and semantic `.delta` badges sit on clean `--tile` or soft pastel pill surfaces with AA/AAA text contrast.
- **Consolidated Blur Budget:** Four `backdrop-filter` declarations total across the entire app (`.glass`, `.sheet-scrim`, `.page-bar`, mobile `.app-rail`), driven by CSS custom properties with a unified coarse-pointer / reduced-transparency / Android WebView kill switch.

## Brand & Game Logos

- **Master Mark (`app/scripts/mobius.mjs`, `Logo.tsx`):** A continuous sculpted silk ribbon arching into an **M** with soft rounded crowns, pill feet, a cradled baseline valley, four subtle light-response facets, and satin obsidian-iris squircle icon tiles. Default finish is **Titanium** (`ivory`), with **Champagne Brass** (`gilded`) and seven Pro finishes.
- **Today Bento Command Deck & 2-Column Nested Pastel Grid (`DayStrip.tsx`, `StepRow.tsx`, `today-steps.css`):** Replaces the sparse 24-hour ruler with three compact Apple bento cards — a daily progress ring, only the real 2–3 upcoming checkpoint pills, and an interactive character portrait dock — above a responsive 2-column grid of soft pastel/smoked-jewel outer shells wrapping crisp `--tile` inner action tiles.
- **Game Medallions (`GameLogo.tsx`, `game-logo.css`, `game-logo-ring.ts`):** Inverted-contrast dark/light coins showcasing official circular character portraits (`app/public/game-portraits/*.webp`) framed by a glass specular rim and dual-arc orbital bezels (`RING_A` / `RING_B`), lifting smoothly on hover while staying stationary during View Transition morphs.

## Motion & Interaction

- **Closed Motion Ladder (`index.css` & `motion.ts`):** `--dur-1` (`120ms`), `--dur-2` (`180ms`), `--dur-3` (`240ms`), `--dur-4` (`320ms`), with `--ease-enter` `(0.16, 1, 0.3, 1)`, `--ease-move` `(0.22, 1, 0.36, 1)`, and `--ease-exit` `(0.4, 0, 1, 1)`.
- **Headless Selection & Roving Focus (`ui.tsx`):** `Segmented` pairs GPU-composited sliding pill thumbs with full arrow/Home/End roving keyboard navigation.
- **Respect for Motion Preferences:** Every entrance cascade, hover lift, press detent, and View Transition disables cleanly under `prefers-reduced-motion: reduce`.
