# Memoria Unified Plan: 4-Game TickTick/Notion Tree, Performance & Visual Unification

**Scope & Status:** Locked specification produced across 6 cross-checked rounds by the Opus 5.5 panel (Data/Sync, Workspace IA/UX, and Native PC/Android/Content) plus owner approvals.
**Primary Games for Tree & Achievements:** `genshin` (Genshin Impact), `hsr` (Honkai: Star Rail), `zzz` (Zenless Zone Zero), `wuwa` (Wuthering Waves).

---

## 1. Locked Product Constraints & Decisions

1. **Stack stays React 19 + TypeScript + Tauri (Rust) + Capacitor (Android Java/Kotlin):**
   - We purge our own startup gates, scrolling blurs, full-tree re-renders, full-state writes, ancient legacy compatibility code, and duplicated CSS rather than rewriting languages.
   - Pure Rust cannot replace Android's JVM (`RemoteViews`, `AlarmManager`, Play Billing, ML Kit, WebView cookie login, Keystore, Share intents); Flutter and Compose Multiplatform carry full-rewrite and Windows/sync-drift penalties.
   - Optional later optimization (only if HoYoLAB/SKPORT HTTP signing churns): share a Rust connector crate to Android via UniFFI/JNI.
2. **Pro Tier = Features + Cosmetics (`app/src/entitlements.ts`):**
   - Unified `FEATURES` table + `tierOf(id)` (`kind: 'cosmetic' | 'feature'`).
   - **Free:** Classic look, Graphite/Paper palettes, 3 accents, default icon set & logos, all Today / Backlog / Calendar / 4-game tracking / sync / reminders / codes / OCR / bulk story catch-up / 1 widget.
   - **Pro Cosmetics:** 7 additional looks, full palette families, backdrops, logo colours/shading/tiles, card themes.
   - **Pro Features:** `pro.background-schedules`, `pro.archive`, `pro.import` (UIAF/Paimon.moe), `pro.multi-account`, `pro.widgets` (>1 widget), `pro.presets` (>3 saved Backlog presets).
3. **Keep Visually & Structurally:**
   - **Frameless custom Windows title bar** (`WindowChrome.tsx`, sharing caption buttons & drag region with Quick Card; keep single-WebView2 `surface.rs`).
   - **Floating bottom dock on phones & upright tablets** (left rail on wide PC/landscape; retire the older conflicting 2026-11-20 top-on-portrait rule).
   - **8 looks, palettes, backdrops, game logos, icon sets, lazy-loaded per-game title fonts**, rebuilt as lean data/token blocks over shared primitives.
   - **Proper 60/120 fps GPU-only animations** (`transform`, `opacity`, springs via `LazyMotion` + `MotionConfig reducedMotion="user"`).
4. **Remove / Isolate:**
   - **Coin flips ONLY** (`logoFlipped`, `flipLogo`, `flippable`, `toss()`, `leaps`, flip CSS). Game logos, rings, short names, and `LOGO_FRONTS` stay intact.
   - **Blocking startup waits:** remove 1.4 s HTML intro block & 1.2 s `FONT_WAIT_MS` / `activeLookReady()` gate; Android holds native `Theme.SplashScreen` until first render; Tauri/web paints pre-paint ground straight into live Today.
   - **Eager display fonts:** keep DM Sans eager; load per-game title faces and look faces lazily on demand.
   - **Scrolling GPU stalls:** remove `backdrop-filter` from all scrolling surfaces (keep blur **only** on fixed non-scrolling chrome like the bottom dock and open modal/sheet overlays, with opaque fallbacks for `prefers-reduced-transparency` / low-memory / full-screen Android surfaces); replace dock rising shelf height animation with `translateY` + `clip-path` inside `contain: layout paint`.
   - **Ancient legacy cruft:** isolate `TechnoGG`/`Void` IDB adoption (`LEGACY_IDB_KEYS`, `RETIRED_SECRET_KEYS`, `migrateLegacyIdentity`) out of the hot `store.ts` path into a lazy `legacy-import.ts`, lazy-load `migrations.ts` when `schemaVersion < CURRENT_SCHEMA_VERSION`, and unify inconsistent Settings rows.

---

## 2. Unified Workspace IA & 4-Game TickTick/Notion Tree

### Screen Consolidation (33 Surfaces → 3 Top Places + Gear)

- **Top-level navigation:** `Today · Backlog · Calendar` + `⚙ Settings`.
  - Wide screens: left rail (`AppRail`) with 3 places + game scope list + Settings at foot.
  - Portrait phones / upright tablets: **floating bottom dock** with the 3 places, Games scope shelf trigger, and Settings.
- **Game Scope Chip & Drawer (replaces `GamePage` 7 tabs):**
  - Shared header chip (`All ▾ / Genshin / HSR / ZZZ / WuWa`) filters `Today`, `Backlog`, and `Calendar` together (`calendar.timelineHiddenGameIds` remains independent).
  - Scoped view renders a compact **Game Strip** (energy/reserve meter, reset time, Maintenance / Safe-until verdict, accounts switcher) + **3-section Game Drawer** (`Resources · Pulls · Codes & news`, `G` shortcut on desktop).
- **Calendar (4 → 2 views):** `Lanes` and `Month` only (`agenda` → Backlog `Group: Deadline`; `soon` → Backlog `Ending soon` preset). Banner bars open Drawer › Pulls in 1 tap; event bars open their Backlog tree branch.
- **Settings (8 → 6 sections via `FOLDED_SECTIONS`):** `Games · Time & reminders · Appearance · Accounts · This device & sync · Data & About` (incl. Import), rendered with one consistent `Section(title)` → trailing-control `Row` grammar (`toggle | choice | stepper | link | danger`), platform-capability gated.
- **GameEditor (7 → 4 tabs):** `Game · Resets & resources · Tasks · Reminders` (`events` added inline with `+` in Backlog).
- **Zero broken routes:** `LEGACY_ROUTES` + tests remap legacy `Tab`, `GameTab`, `agenda`/`soon`, `Alt+1..5`, widget intents, Quick Card, and notification deep links.

### Four Content Lanes per Game (TickTick/Notion Tree)

1. **Story (`lane:story`):** Permanent deep chains from quest catalogs (`series → act → part` + ZZZ permanent backlogs `Agent Trust` / `Hollow Deep Dive`).
   - **Today cap:** Pulls **at most 1 next unlocked leaf per `requires`-chained Story line** (`Archon`, `Trailblaze`, `Phaethon`, `Rover`). Unchained quest pools (ZZZ 60 Agent Trust, 50 Hollow Deep Dive, WuWa Companion Stories, Genshin world-quest regions) never enter Today unless pinned or linked to an active feed deadline (e.g., `genshin:21970`).
2. **This patch (`lane:events`):** Shallow timed events (`flagship:true` main event → `parent` sub-events + `Freebies` with Character Trials).
   - **Passive bonuses (`passive:true`, e.g. Ley Line Overflow):** **Not** tree rows and no checkboxes; displayed in an `"Active now"` info strip at the top of _This patch_ and as modifier chips (`2× drops`) on Today/Calendar. A row with a claimable reward or deadline is never `passive`.
3. **Endgame (`lane:endgame`):** Flat recurring lane (Abyss, Theater, Stygian; MoC, PF, AS, Anomaly; Shiyu, Deadly Assault; ToA, WhiWa, Endstate Matrix), 1 current-cycle leaf each anchored by `family`.
4. **Miliastra (`lane:miliastra`, Genshin only):** Hidden until the player has a Miliastra mark or turns it on in Games settings.

- **Outside the Tree:** **Banners** live in Calendar + Drawer › Pulls; **Codes** live in Today's 48h strip + Drawer › Codes & news; **News** lives in Drawer › Codes & news (Backlog keeps a `"New this patch"` node preset). Attached **Notes** live inline on their parent node; unattached notes sit in a `Notes` root (`Note:wall` preset). Orphaned user sub-tasks after parent archive land in collapsed `Loose ends`.

### Tree Interaction, Rollups & Achievements

- **Mobile 360px ergonomics:** 12 px indent **capped at 2 levels (24 px)** + Notion-style **zoom-in breadcrumb** + virtualized flat `VisibleRow[]` list; wide screens use a 2-pane layout (tree left, generalized `EventPeek` detail right).
- **Tick & Fan-Out:**
  - Ticking a parent writes **1 covering mark** (O(1) on wire); unticking restores each child's preserved mark.
  - Unticking a child under a covered parent performs an **instant fan-out + Undo toast** (`"Act II reopened · 7 kept done · Undo"`) as one `track.markMany` op, showing an inline confirm **only** when `N − 1 > 50` (max 200 siblings).
- **Derived-Done UX:** Quests completing linked events (`genshin:21970`) or `grant:'auto'` achievements compute read-time `derived: 'quest'` (never written to storage, preventing cross-device bounce). Rows render a hollow `✓` + link glyph (`via Act V`) with an inline popover: `Done via Act V · [Open Act V] [Mark partial] [Skip]`.
- **Achievements (`~3,600` across the 4 games):**
  - Toggle: **`🏆 Missable (default) / All / Only / Off`**.
  - Tree displays **linked achievements only** (`conf: 'data' | 'curated'`; fuzzy `'name'` hints stay build-time only). Tier A `grant:'action'` missables **always** render an inline `★ missable` pill on unfinished quest parts (even when `Off`) + `★` prefix on Today.
  - `index.json` carries `tierAFrom` (`Genshin 7.3`, `HSR 4.8`, `ZZZ 3.4`, `WuWa 3.9`): unreviewed older quests honestly show `"Missables not reviewed"`.
  - Full ~3,600 catalog lives in the lazy-loaded **`🏆 Achievements` Backlog preset** (`Group: Category`, no `"Unsorted 🏆"` root).
  - Bulk catch-up: `requires` closure (`"Mark 23 earlier acts done?"`), numeric `"Everything before Version X.Y"` (writes 1 quest-level mark per quest), series/region select, and strict UIAF / Paimon.moe / generic JSON & CSV importers (`gacha-map.ts` discipline: report unknown IDs, never guess; batch-offer `"Mark N implied quests done"` with Undo).

---

## 3. Data, Sync, Actions & Feed Contracts

### A. Shared Action Registry & Provenance (`shared/src/actions.ts`, Stage 0)

- Pure `(state, action, ctx) → { state, changedCollections, undoAction? }` handlers powering `store.ts`, QuickJS `core.rs` `Job::Apply`, Android `pendingActions` queue, Command Palette (`M2-03`), toasts, tray, widgets, and Wrap-up.
- **Absolute-state actions only** (never `"toggle"` / `"next"`), making cross-device replay idempotent.
- **Provenance:** `via: 'ui' | 'action' | 'widget' | 'ocr' | 'connector' | 'import' | 'bulk' | 'infer'`, enabling `"· from Pixel 2m"` sync hints, bulk-tick streak filtering, and OCR trust gates.
- **`eventStatus(state, event)`:** Unified reader checking `ev:<sourceKey>` / `ev:id:<id>` marks (respecting tombstones) with legacy fallback on `event.done`/`partsDone`, migrating all ~20 direct `.done` UI read sites before Schema 14.

### B. Feed v2 Optional Fields (`shared/src/event-feed.ts`, Stage 0)

Backward-compatible on `version: 2` (stripped by older apps; **excluded from `seedHash` `fingerprint()`** and not copied onto `GameEvent` rows):

- `PublicFeedEventSchema` additions: `parent`, `family` (`^[a-z0-9]+:[a-z0-9-]{1,80}$`), `flagship: true`, `passive: true`, `quest: { id, part? }`.
- `RemoteEventFeedSchema` addition: top-level `renamed?: Record<string, string>` (applied at read time).
- `superRefine` invariants: `parent` resolves in same game; no self-parent or cycles; `flagship` has no `parent`; `passive` cannot be a `parent` and carries no claimable `reward`; no `renamed` chains.
- **Build-time Link Index (`~2–3 KB gz / game`):** `{"v":1,"r":"<rev>","q":{"<questId>":[totalAch,tierA]},"f":{"<family>":[total,tierA]},"e":{"<sourceKey>":"<quest|part>"}}`; if loaded feed `revision !== r`, rebuild `e` in memory (<1 ms).

### C. Schema 14 (Stage 1, Single Bump)

- Deterministic `event.done` / `partsDone` → `ev:` mark migration (copying event row's `hlc` & `updatedAt` so every device emits byte-identical marks).
- **`AchievementLedger`** (1 row per account in `RECORD_COLLECTIONS`): `e: Record<achId, [0 | 1 | 2 | 3, wall, counter, device]>` (~45 B/entry; `0` = permanent per-key tombstone; merged key-by-key on HLC; gated on TS/QuickJS/Android commutativity, associativity, idempotence property tests).
- `CustomQuest.parentRef`, `nodeKind`, `parentTitle`; `Note.attachRef`; `questMarks` cap raised `40k → 80k`; explicit `accountOf` + stable `presetId`.

---

## 4. Performance & Size Budget Targets

| Layer / Metric          | Stage 0 Baseline                         | Final Target                                                               | Mechanism                                                                                                                       |
| ----------------------- | ---------------------------------------- | -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| **Tick re-renders**     | Root `useNow(30_000)`                    | **Leaf `<Countdown>` only** (≥100× fewer)                                  | Module minute-aligned `useSyncExternalStore` + `visibilitychange`; 1 s only on visible second timers                            |
| **IndexedDB writes**    | Full state + `normalizeState` per 120 ms | **Dirty collection(s) only** (100–1,000× smaller)                          | Atomic `setMany` txn (`s:events`, `s:questMarks`, …); validate at load/import/sync boundaries                                   |
| **Cold start / resume** | +1.4 s intro + 1.2 s font/look wait      | **400–600 ms PC · 0.8–1.2 s Android · <50 ms tray**                        | Non-blocking splash, lazy title/look fonts, native Android `Theme.SplashScreen`, snapshot-first paint                           |
| **Scrolling & motion**  | 28 `backdrop-filter` + height anim       | **60/120 fps GPU-only**                                                    | Blur on fixed non-scrolling chrome only; `translateY` + `clip-path` dock shelf; `LazyMotion`; virtualized Tree (`~30` DOM rows) |
| **Feed & bundles**      | 167 KB `current.json` · 1.07 MB raw JS   | **≤40 KB `current.json` · ≤180 KB gz initial JS**                          | Archive ended events; split `store.ts` (2,031 → ~300) + lazy Drawer/Calendar/Settings/catalogs                                  |
| **Looks & CSS**         | 11,471 lines CSS (32 files)              | **~3,000–4,500 lines CSS** _(looks ~350 + `palettes` ~150 + `SwatchGrid`)_ | 8 shared primitives + `color-mix(in oklch)` tokens; keep all 8 looks/palettes/backdrops/logos/fonts/icons                       |
| **Android widgets**     | ~1,170 lines (448-line hand XML)         | **~550 lines**                                                             | `widget_cell.xml` (~60 lines) loop + size-aware single-game layout + shared binder                                              |

---

## 5. Staged Execution Roadmap

- **Stage 0 — Foundations & Perf Surgery (no sync schema bump, no top-level IA switch):**
  - _Wave 1 (now):_ Baseline measurement harness (`scripts/measure-baseline.mjs`), non-blocking `splash.ts`, lazy per-game title fonts (`main.tsx`/`fonts.ts`), coin-flip removal only (`GameLogo.tsx`/`ui-store.ts`), unified `FEATURES` Pro table (`entitlements.ts`), GPU-safe `backdrop-filter` & `translateY`/`clip-path` dock shelf (`index.css`/`shell.css`/`looks/`), Feed v2 schema (`event-feed.ts`), `shared/src/actions.ts` + `eventStatus()`, and 2 null-version WuWa quest fixes.
  - _Wave 2:_ Minute-aligned clock (`App.tsx` root `useNow` removal → leaf `<Countdown>`), `store.ts` slimming onto `actions.ts` + lazy `legacy-import.ts` (`TechnoGG`/`Void` extraction) + dirty-slice `setMany` IndexedDB + lazy `migrations.ts`, `eventStatus()` rollout across all ~20 event read sites, `current.json` archive + Feed v2 backfill on `genshin`/`hsr`/`zzz`/`wuwa` + link index generator, QuickJS `Job::Apply` in `core.rs`, Android `pendingActions` queue + `widget_cell.xml` loop, and `LEGACY_ROUTES` + Settings 8→6 (`FOLDED_SECTIONS`).
- **Stage 1 — Schema 14 + 8 Primitives + 3-Place Tree IA:** Schema 14 deterministic migration + `AchievementLedger` + `tree.ts`; ship shared primitives (`Shell`, `Row`, `Pill`, `Toolbar`, `Sheet`, `Toast`) keeping frameless Windows chrome & portrait floating bottom dock; switch to `Today · Backlog (Story / This patch / Endgame) · Calendar + ⚙`, Game Scope chip & Drawer; Today 1-per-`requires`-chain cap; Android native `Theme.SplashScreen`.
- **Stage 2 — Tree Authoring, QoL Core & Tier B Achievements:** `Meter`, `Popover`, token-only look CSS + `color-mix` `palettes.ts` + `SwatchGrid`, unified trailing-control Settings grammar; inline `+`, `requires` locks, `related` aliases, Loose ends, `"Active now"` strip, Command Palette (`M2-03`), unified `Balanced ▾ · Away…`, Wrap-up card + 2-button exit toast, Next-N budget, Maintenance/Safe-until, one-tap Sweep; Tier B achievement catalogs (Genshin first + UIAF/Paimon.moe importers, then HSR/ZZZ/WuWa + generic JSON/CSV).
- **Stage 3 — Tier A Missables, Polish & CI Gates:** Curated Tier A `★` missables from `tierAFrom` onward, hollow-`✓` `"via"` popover, bulk catch-up & first-run Story card, opt-in Miliastra lane, per-site HSR/ZZZ/WuWa importers, Playwright 50 ms frame/layout trace gate & bundle/CSS CI budgets.
