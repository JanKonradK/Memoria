# Memoria Android & Mobile UX Overhaul — Adversarial Master Plan

**Planning Panel:** Claude Opus 5.5 (`effort: xhigh`), GPT-6.2-Sol (`reasoningEffort: xhigh`), and Gemini 4 Neon (2 rounds: independent diagnosis + adversarial cross-examination with live Chromium probes and bundled-feed verification).

---

## 1. Verified Root Causes (Why Android Currently Feels Broken)

1. **Hit area and painted size are conflated (`app/src/index.css:326-334`, `app/src/components/ui.tsx:599-607`)**: Under `(pointer: coarse)`, both `--control-h` and `--control-h-sm` jump to `44px`, and `.btn-compact` forces `44×44px` painted boxes. Every icon button (`+`, edit, filter), small chip, and pill is drawn as an oversized 44px filled block holding 13px text.
2. **Broken segmented controls (`app/src/index.css:1413-1419`, `app/src/timeline.css:273-278`)**:
   - `.ui-segmented button` permits `overflow-wrap: anywhere` + `px-3.5`, breaking Backlog's 5-item rails mid-character (`Tr/e/e`, `No/te/s`, `A/ll`, `Endga/me`).
   - `.calendar-view-switch` still hardcodes `grid-template-columns: repeat(4, minmax(0, 1fr))` from when Calendar had 4 views, leaving 50% empty void beside `Timeline | Month`.
   - `.today-bar .view-switch` uses `margin-left: auto` (`app/src/components/today/today-steps.css:35-37`), stranding `Steps | Games` off-center.
3. **Unstructured wrapping page headers (`app/src/components/shell/shell.css:950-1008`)**: Page bars pile 4–6 controls into a single flex-wrap row. Measured vertical chrome before the first actionable item at `360×800`:
   - **Today · Steps:** `~207px` header + full-width stacked pinboard → first step at `~1400px` (~1.75 screens down).
   - **Calendar · Timeline:** `~330px` of stacked headers, orphan count row, stepper row, 2-line drops chip, and ruler.
   - **Backlog:** `~670px` of broken pill rows, search/filter wrap, lane headers, and a 237px first-run onboarding card.
4. **Desktop encodings forced onto narrow phones**:
   - **Timeline:** In `current.json` (7–14 Dec), **83% of active events (115/139)** span both ends of a 7-day window (median duration 28.5 days). Folded `.tl-density` stripes render unreadable full-width neon barcodes; expanded bars render identical full-width grey slabs while suppressing countdowns (`Timeline.tsx:300`) and ticks (`Timeline.tsx:276`).
   - **Backlog & Quests:** `TreeList` traps mobile scrolling inside a `480px` nested viewport with fixed `44px` single-line rows choked by trailing pills and a 44px zoom arrow; `Quests.tsx` (Game → Quests tab) suffers the same filter sprawl and truncation.
   - **Bottom Dock:** `looks.css` / `glass.css` / `hud.css` / `neon.css` keep 55–86% translucency while `blur` is disabled on Android/touch, causing scrolled page text to ghost behind the dock; icon, active pill, and badge use mismatched vertical offsets (`shell.css:843-920`).
   - **CI Blind Spot:** `android-s23` in `playwright.config.ts` runs at `412×915` (not the S23 Ultra's ~`384×824` logical CSS viewport), while `mobile-320` and `mobile-390` emulate Desktop Chrome (`pointer: fine`), so no CI test caught `360px + (pointer: coarse)` failures.

---

## 2. Adversarial Clash Resolutions (What Won & Why)

| Battleground                       | Rejected Proposals                                                                                                                                    | Adopted Architecture                                                                                                                                                                                                                                                                                                                                 | Decisive Evidence                                                                                                                                                                                                                                                                         |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **1. Touch target vs visual size** | Opus R1's `36/32px` DOM boxes + `.hit::after` negative inset slop; Sol R1's `--screen-scale` compensation                                             | **Real `44×44px` `<button>` boxes** with centered **`36px` (md) / `32px` (sm/icon) decorative `::before` faces** (`isolation: isolate`, focus ring on outer 44px box)                                                                                                                                                                                | Sol R2 live Chromium probes proved `.hit::after` clips in `overflow-x: auto` rails and mis-routes edge taps by 4px overlap; real 44px boxes pass every tap probe AND keep all 7 existing `>= 44px` E2E specs green.                                                                       |
| **2. Mobile Calendar Timeline**    | Opus R1's 137px 2-column mini-Gantt (Ledger); Sol R1's pure date-grouped `MobileTimeline` (drops game lanes & ruler)                                  | **Full-width 2-line event rows inside collapsible Game Lanes** (`≤767px` only), sticky **40px week ruler** with now-notch + swipe-to-step, and a **3px x-scaled `[data-event-bar]` hairline** along each row's bottom edge                                                                                                                           | 83% of events span all 7 days — killing both a 137px mini-track (115 identical bars) and a pure date list (115 events dumped in one bucket). Game lanes + bottom x-scale hairline give full width to titles & explicit countdowns while keeping every phone Timeline E2E contract intact. |
| **3. Backlog & Quests**            | Sol R1's nested `480px` scroller + hiding Lanes in Filters; Sol/Gemini's View dropdown replacing `radiogroup`; Opus R1's double stacked scroll strips | **`Segmented layout="scroll"`** for sticky `Backlog view` (keeps 8 spec files' `radiogroup` contract), **single toolbar row** (`Search` + `Lane ▾` select + `Filters · n` Sheet), **single document-scroll windowing**, **measured 64px 2-line rows**, plus full `Quests.tsx` parity                                                                 | Eliminates nested scroll trapping on Android, kills `Tr/e/e` word breaks, avoids stacked scroll rails, fixes `Quests.tsx`, and preserves all 8 `radiogroup "Backlog view"` E2E specs.                                                                                                     |
| **4. Today Mobile Pinboard**       | Sol R1's hidden-only Pinboard Sheet (unmounts `The next 24 hours` & hides user's new widgets); Opus R1's bespoke `glance` widget renderer             | **Steps-first layout** with a compact **horizontal snap-scroll rail of the real widgets** (`max-height: 144px`, CSS container-query compact layout) above Steps (`first step ≤ 300px`), tap header → full Sheet (`useId()` IDs), `TodaySide` stays below Steps, plus phone option (`Rail above / Below steps`) & touch/keyboard reorder in `Widgets` | Preserves immediate glanceability of the user's customizable widgets AND `today.spec.ts` contracts without duplicating widget code or IDs.                                                                                                                                                |
| **5. Today Games & Game Page**     | Sol R1 killing the daily progress ring on Today Games + adding a 44px "All sections" button on Game Page                                              | Keep **40px logo + 40px ring** on Today Games with container-query `game.short` & line-2 account; keep scrollable Game Page tabs (`scrollIntoView`, tighter padding); fix HoYoLAB tick alignment via `TaskRow` `accessory` slot before the final 44px tick column                                                                                    | Preserves Memoria's signature ring design primitive (`design-system.test.ts`), keeps 13% more width for Game tabs, and aligns every Task tick vertically.                                                                                                                                 |
| **6. CI & Look Budgets**           | Per-look dock overrides in `looks/*.css`; renaming/duplicating `android-s23` tests into a brand-new project name                                      | **One opaque-dock rule in `shell.css`** (`0` lines added to `looks/*.css` budget at `1,764/1,850`, `0` new `backdrop-filter`); keep `android-s23` name (re-point to `384×824` touch) + add `phone-360` (`360×800` touch) for new TDD `mobile-layout-budget.spec.ts`                                                                                  | Keeps all 20+ `android-s23`-gated specs running, respects the tight 86-line look CSS budget, and enforces real touch/wrapping/occlusion gates via Text Range line counts & 5-point hit probes.                                                                                            |

---

## 3. Target Vertical Budgets (`360×800` Touch)

| Screen                  | Current Chrome Before First Actionable Item                  | Target Budget                                                        |
| ----------------------- | ------------------------------------------------------------ | -------------------------------------------------------------------- |
| **Today · Steps**       | ~207px bar + ~1,200px vertical pinboard (`~1400px`)          | Bar `≤ 104px` (collapses to `~48px` on scroll), first step `≤ 300px` |
| **Calendar · Timeline** | ~330px (bar + orphan count + stepper + 2-line chip + ruler)  | First event row `≤ 240px`                                            |
| **Backlog · Tree**      | ~670px (bar + broken pills + toolbar + headers + 237px card) | At least 2 full 64px Story rows cleanly visible above dock           |
| **Game Page**           | ~133px bar + 48px dead gap                                   | Bar `≤ 108px`, panel top padding `8–12px`                            |
| **Bottom Dock**         | 62px + translucent bleed + mismatched icon/pill offsets      | **56px solid on touch**, centered icon+label, 8px floating gap       |

---

## 4. Phased Implementation & Exact File Map

### Phase 0 — TDD Mobile Guardrails (Red First)

- **`app/playwright.config.ts`**: Update `android-s23` viewport/screen to `384×824` touch (matching S23 Ultra logical CSS size); add `phone-360` (`360×800`, `hasTouch: true`, `isMobile: true`) scoped via `testMatch` to `mobile-layout-budget.spec.ts`.
- **`app/e2e/support.ts`**: Add `expectTouchTarget(locator)` verifying `boundingBox >= 44×44` AND 5-point `elementFromPoint` hit-testing (center + 4 corners inset 3px).
- **`app/e2e/mobile-layout-budget.spec.ts`** _(new)_: Assert header heights (`≤ 104px + safe-top`), first Today step `≤ 300px`, first Timeline row `≤ 240px`, 2 Backlog rows above dock, single-line segmented labels (via `Range.getClientRects()` distinct Y positions), opaque dock (`alpha === 1`), zero nested `.ws-tree-viewport` scroller on phones, zero horizontal overflow, and zero intersecting header/toolbar hit boxes.

### Phase 1 — Shared Control System & Segmented Fix

- **`app/src/index.css`**:
  - Under `(pointer: coarse)`: keep real `44px` hit box (`--hit: 44px`), separate visual face tokens (`--control-face: 36px`, `--control-face-sm: 32px`).
  - Delete `.btn-compact { min-width: 44px; min-height: 44px }` visual inflation and delete `.ui-segmented button { white-space: normal; overflow-wrap: anywhere }`.
  - Paint button/chip faces on `::before` (`inset: 4px 0` / `6px`, `pointer-events: none`) inside `isolation: isolate` with focus rings on the real 44px outer button. Icon buttons default to ghost faces (showing surface on hover/press/active).
- **`app/src/components/ui.tsx`**:
  - Update `btnClass()` for inset visual faces and clean `md`/`sm`/`icon` hierarchy on touch.
  - Add `layout?: 'fit' | 'fill' | 'scroll'` to `Segmented`: enforce `white-space: nowrap`, `fill` = equal `flex: 1 1 0` columns, `scroll` = horizontal scroll rail with `.game-tabs` scroll-linked fade mask and `scrollIntoView({ inline: 'nearest' })` on selection change.
- **`app/src/components/workspace/workspace.css`**: Fix `.ws-active-chip` (`b { flex: none; white-space: nowrap }`, detail single-line ellipsis) so `2× drops` never wraps into a 2-line blob; shrink `.ws-scope` painted face to `32px` inside `44px` height.

### Phase 2 — Bottom Dock Alignment & Solid Touch Surface

- **`app/src/components/shell/shell.css`** (0 lines added to `looks/*.css`!):
  - One opaque rule for touch/Android: `background: linear-gradient(var(--dock-fill), var(--dock-fill)), var(--color-surface-1)` under `(pointer: coarse)` and `[data-native='android']`.
  - Set `--dock-tabs-h: 56px`, `--dock-gap: 8px`; vertically center every tab (`justify-content: center; padding-top: 0; gap: 3px`); center a `52×28px` active pill strictly behind the icon slot with label directly beneath on one shared baseline.
  - Anchor `.rail-badge` (`18px`, `99+` safe) and `.rail-dot` to the pill's top-end corner with a 2px ring in `--dock-fill-solid`.
  - Single unified `--dock-h` clearance calculation covering dock + open Games shelf + safe area for frame bottom padding, `scroll-padding-bottom`, and toasts.

### Phase 3 — Two-Row Collapsing `PageBar`

- **`app/src/components/shell/PageBar.tsx`** & **`app/src/components/shell/shell.css`**:
  - Add `PageBarViews` (`div.page-bar-views`) slot.
  - On `≤767px`: CSS Grid `grid-template-columns: minmax(0, 1fr) auto; grid-template-areas: 'title end' 'views views'; row-gap: 6px; padding: max(8px, env(safe-area-inset-top)) var(--page-gutter) 8px;`.
  - Generalize `--game-id-h` scroll-collapse: measure Row 1 (`--bar-title-h`) and set `top: calc(var(--nav-h) - var(--bar-title-h))` on phones so the title row scrolls away while the view switch stays pinned (`--app-bar-h` stays accurate automatically).
  - Remove off-center `margin-left: auto` and 3-line title stack from `app/src/components/today/today-steps.css:30-37`.

### Phase 4 — Phone Calendar Timeline & Month Polish

- **`app/src/components/Timeline.tsx`**, **`app/src/components/CalendarToolbar.tsx`**, **`app/src/components/TimelineTools.tsx`**, **`app/src/timeline.css`**:
  - Replace Calendar's dead 4-column `.calendar-view-switch` grid with `Segmented layout="fill"` (`Timeline | Month` in 2 equal columns) inside `PageBarViews`; remove dead `.calendar-view-short/long`.
  - Consolidate phone header: Row 1 = `Calendar` + scope + Filter icon + `+` icon; Row 2 = `[Timeline | Month]`; compact `.timeline-caption` (event count + date range + `Today` + eye toggle on 1 tidy strip).
  - New phone Timeline renderer gated at `(max-width: 767px)` (768–1023 keeps current compact Gantt):
    - Sticky 40px week ruler (`‹` + 7 day ticks with today badge & now-notch inside the strip + `›`; horizontal week swipe scoped to the strip).
    - Collapsible **Game Lanes** (`#timeline-game-{id} h2 button`, `.tl-head-button[aria-expanded]`); delete `.tl-density` neon stripes on phones and show **2 soonest-ending open peek rows** + `"Show N more"` when folded.
    - Full-width 2-line event rows (`min-height: 56px`): `[44px in-place tick] [2-line title + EventTags] [right-aligned tabular countdown, always visible]`, line 2 = explicit `Ends Sun 13 · 02:59` / `Ends overnight · 02:59` / `Predicted`. Sorted soonest-ending first; done rows stay in place until leaving Calendar.
    - Slim **3px `[data-event-bar]` hairline** along the foot of each row on the ruler's x-scale (doubles as row divider, carries `data-cut-end` ▸ cap, `data-pinned` gold rim, maintenance hatch, livestream ◆).
    - Recurring non-overlapping cycles share one `.tl-row` ("next run Thu 10") while preserving each `[data-event-id]` node.
- **`app/src/components/calendar/MonthBoard.tsx`** & **`app/src/components/calendar/calendar.css`**:
  - Single 44px Month nav row (`December 2026` + real 44px `‹ › Today` ghost buttons, hide `Today` when already on current month), 1-line summary below, move maintenance hatch off day digits (corner indicator so `15`/`21`/`22` read crisply).

### Phase 5 — Backlog & Game Quests Overhaul

- **`app/src/components/Backlog.tsx`**, **`app/src/components/backlog.css`**:
  - Row 1: `Backlog` + scope chip (scrolls away).
  - Row 2 (sticky): `Segmented layout="scroll"` for `BACKLOG_PRESETS` (keeps `radiogroup "Backlog view"` intact across 8 E2E specs!).
  - Row 3 (Tree view only): `[Search (flex: 1)] [Lane ▾ native select] [Filters · n (44px button → Filters Sheet with Hide done, New this patch, Trophy mode)]`.
  - First-run `StoryStartCard` on phones: collapse from 237px form to one 52px `"Set story progress"` banner opening the existing `Sheet` (unselected default + live affected count before bulk commit).
- **`app/src/components/workspace/TreeList.tsx`**, **`app/src/components/workspace/workspace.css`**:
  - Replace `480px` nested scroll viewport on phones with a **single document-scroll windowing coordinator** (rAF-batched geometry reads, `--app-bar-h` + dock awareness, mount target row before focusing on deep-link/jump). Desktop keeps inner scroller.
  - Measured phone row height (`64px` at default text, re-measured on font-size change): leading `44px` tick, `8px`/level indent cap, **2-line quest title**, 1 consolidated metadata line (`0/38 · ends 2d · Needs X · ★ missable`), trailing `44px ›` detail/zoom affordance. Branch tap expands (or zooms at depth cap); leaf tap opens detail sheet. Sticky `40px` breadcrumb back row when zoomed.
- **`app/src/components/Quests.tsx`**, **`app/src/quests.css`**:
  - Phone toolbar: Search + `Filters · n` Sheet (preserving `Kind` & `Progress` aria-labels) + `44px +` ghost icon (`aria-label="Add a quest line"`).
  - Two-line quest/part titles, aligned trailing tick column, `44px` hit box / `32px` face for `.quests-person` chips.

### Phase 6 — Today & Game Page Polish

- **`app/src/components/Today.tsx`**, **`app/src/components/today/TodaySteps.tsx`**, **`app/src/components/today/DayStrip.tsx`**, **`app/src/components/today/WidgetPicker.tsx`**, **`app/src/components/today/today-steps.css`**, **`app/src/today.css`**, **`app/src/ui-store.ts`**:
  - Today header: Row 1 = `Today · 0/30` + scope + `Widgets`/`Sweep` ghost buttons; Row 2 = `[Steps | Games]` (`Segmented layout="fill"`) + `Full ▾` mode chip.
  - Phone Pinboard: `.today-pinboard` becomes a **horizontal snap-scroll rail of the real widgets** (`flex: 0 0 min(72vw, 264px); max-height: 144px;`) via CSS container queries so the first step lands `≤ 300px`. Tap any widget header to inspect full-height in a `Sheet`. Replace hardcoded `id="today-strip-heading"` with `useId()`. Add phone preference (`Pinboard: Rail above steps / Below steps`) and touch/keyboard reorder controls in `WidgetPicker`. Fix Energy Radar 2-col grid threshold (`minmax(min(100%, 140px), 1fr)`).
  - Today Games row: 40px logo + 40px daily ring, container-query `game.short` below `26rem`, account moved to line 2, right-aligned `min-width: 6ch` countdown.
- **`app/src/components/GamePage.tsx`**, **`app/src/components/GameCard.tsx`**, **`app/src/components/EnergyRow.tsx`**, **`app/src/components/game-tabs/game-tabs.css`**:
  - Vertically center 44px-hit/32px-face ghost Edit/Launch buttons on the identity row; `game.short` fallback `<380px`; reduce `.game-tab-panel` top padding to `8–12px`.
  - Keep scrollable 7-tab strip with `10–12px` tab padding and `scrollIntoView({ inline: 'nearest' })` on every change.
  - Add `accessory` slot before Tick in `TaskRow` so `LinkedTaskRow` (HoYoLAB Claim/Open/Retry) aligns every tick into one vertical right column.
  - Hide redundant `Full` quick-set chip when already full; lay out quick-spend chips in a clean 2-col CSS grid (`repeat(auto-fill, minmax(9.5rem, 1fr))`) scoped to Track.

### Phase 7 — Verification & Native Android Check

- Update `app/e2e/perf-gate.spec.ts` (scroll `window` on phones and assert real scroll displacement + newly mounted row IDs) and un-skip phone tick test in `app/e2e/timeline-regressions.spec.ts`.
- Run `npm run format && npm run check` (verify look CSS budget `≤ 1,850`, `backdrop-filter` stays at 4, PWA startup gzip within budget, 0 lint warnings).
- Run full Playwright suite across all projects (`android-s23`, `phone-360`, `mobile-320`, `mobile-390`, `tablet-768`, `landscape-667`, `desktop`, `desktop-16x9`, `wide-short`) + visual capture audit across Light & Dark and all 8 looks.

---

## 5. Two Quick Decisions to Confirm Before Implementation

1. **Today Pinboard on phones**: Keep the **compact horizontal swipe rail of real widgets above Steps** (default, first step `≤ 300px`, with a toggle to move it below Steps), or put the Pinboard **below Steps by default** (first step `≤ 180px`)?
2. **Phone Timeline recurring cycles**: Pack non-overlapping cycles into **one shared row** (`"next run Thu 10"`, keeping the existing desktop+phone cycle-packing E2E assertion), or render **one row per instance** on phones?
