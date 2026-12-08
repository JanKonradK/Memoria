# Today: Maximum Clean

The owner's ask: one button for the Today header's controls, no boxes within boxes on the step cards, a larger portrait and game name, no "N to full" filler, and the energy shown with its reserve.

## 1. Header (phone, max-width 767px)

- One row: `Today  0/30 done` on the left. On the right, Claim all (only when a sweep can run) and one options button.
- The options button is a pill showing a sliders icon and the current view (`Steps` or `Games`).
  - When one game is in scope, its portrait replaces the icon.
  - A small accent dot shows when a filter is not on its default: a game in scope, a pace other than Full, a time budget, or Away.
  - Its accessible name includes the visible view name and every active filter.
- Pressing it opens the existing `Sheet` as a bottom sheet titled "Today options". There is a precedent: Backlog filters. The sheet holds four sections with plain labels and no boxes:
  1. **View**: the `Segmented` "Today view" (Steps | Games), which can still be reordered. Choosing a view closes the sheet, because switching views works like navigation.
  2. **Games**: `GameScopeChip`, reused as is. It is a Radix menu, which layers cleanly over the Radix dialog.
  3. **Pace, Time, Away**: `ModeOptions`, the body taken out of `ModeControl`. The desktop popover reuses the same body.
  4. **Widgets**: shown only in Steps view. A `Disclosure` that is folded by default ("Widgets 6/7") and holds `WidgetOptions`, the body taken out of `WidgetPicker`.
- Desktop and tablet keep their current bar for fast access. The only change there is that the popovers render the shared bodies.
- There is no new `backdrop-filter`: the sheet already has its own glass.

## 2. Step card

- One surface per card: a light game-tinted wash, a hairline edge and one corner radius. There is no inner tile.
  - The DOM has two parts: `.today-step-logo` (the portrait column) and `.today-step-main` (the head row, the body row and any companions). The swipe gesture already translates the direct children, so both parts slide together.
  - The body is a plain grid row (`.today-step-body`) with no box. Companion rows are split by a hairline rule.
- Portrait: 38px on a phone, 44px on desktop. Game name: 17px bold, kept on one line and never truncated (phones use the short name). The account follows after a muted `·` and is the part that truncates.
- Energy:
  - The reading is borderless at rest and set larger and bold. On hover it gets a soft fill. On focus it gets a soft fill and a 2px accent underline that replaces the ring, so focus stays clearly visible.
  - The reserve or crafted bank sits right under the reading as a text-only figure (`Reserve 0/2.4k`, `Condensed —/5`). It turns warn-coloured when full. It shows at every width.
  - The second line keeps only `Full` or `not read yet`. "N to full", "full → Reserve" and the bank note in the subtitle are removed.
  - The phone tray (±10, ±1, Spent all, Full) still opens under the row and spans the card.
- The split countdown/clock capsule stays as it is.

## 3. Tests and tools

- `e2e/support.ts` gets `todayOptions(page)`, which opens the sheet on a phone when the view switch is not already visible. `showTodayGames` uses it.
- `today.spec.ts` checks the view through that helper.
- `mobile-layout-budget` asserts a one-row Today bar: one options button, no view switch in the bar, and a 44px target.
- New unit tests:
  - Phone: one trigger, and the sheet holds the view switch.
  - Energy subtitle: no "to full".
- The density capture script opens Games through the options sheet on a phone.

## 4. Guardrails

- No edits to `looks/*.css`.
- Class names that the looks rely on are kept: `.today-step-why`, `.today-step-what`, `.today-step-bank-figure`, `.today-step-when*`.
- Coarse pointers get 44px targets.
- Token-only colours, with AA contrast in both themes.
