import { create } from 'zustand';
import { persist } from 'zustand/middleware';

import {
  DEFAULT_PALETTE,
  FAMILIES,
  findPalette,
  isPaletteId,
  PALETTE_PROPERTIES,
  paletteVars,
  surfacesOf,
} from './palettes';
import { TODAY_PACES, type NoteSort, type TodayPace, type TreeLaneId } from '@memoria/shared';
import {
  DEFAULT_LOGO_SHAPE,
  isGlyphId,
  isLogoShape,
  isLogoStyle,
  type GlyphId,
  type LogoShape,
  type LogoStyle,
} from './game-glyphs';
import { isPortraitId } from './game-portraits';
import { DEFAULT_ICON_SET, isIconSet, type IconSet } from './icon-sets';
import { applyLook, DEFAULT_DETAIL, DEFAULT_LOOK, isDetail, isLookId, type Detail, type LookId } from './looks';
import {
  applyBrand,
  DEFAULT_BACKDROP,
  DEFAULT_MARK_BACKING,
  DEFAULT_MARK_COLOUR,
  DEFAULT_MARK_SHADING,
  isBackdropId,
  isMarkBackingId,
  isMarkColourId,
  isMarkShadingId,
  pickBrand,
  type BackdropId,
  type MarkBackingId,
  type MarkColourId,
  type MarkShadingId,
} from './brand';

export const UI_STORAGE_KEY = 'memoria-ui';
/**
 * Every previous name this store has shipped under, newest first. The app has
 * been renamed twice (TechnoGG → Void → Memoria) and these are device-only
 * display preferences — losing them is not catastrophic, but a user who has set
 * a theme should not have it silently reset by a rename.
 */
const LEGACY_UI_STORAGE_KEYS = ['void-ui', 'technogg-ui'] as const;

export function migrateLegacyUiStorage(): void {
  if (typeof localStorage === 'undefined' || localStorage.getItem(UI_STORAGE_KEY) !== null) return;
  for (const legacyKey of LEGACY_UI_STORAGE_KEYS) {
    const legacyValue = localStorage.getItem(legacyKey);
    if (legacyValue === null) continue;
    try {
      localStorage.setItem(UI_STORAGE_KEY, legacyValue);
      // Only drop the source once the copy is known to have landed, so a quota
      // failure leaves a later load something to retry from.
      if (localStorage.getItem(UI_STORAGE_KEY) === legacyValue) localStorage.removeItem(legacyKey);
    } catch {
      // Keep the source intact so a later load can retry the migration.
    }
    return;
  }
}

migrateLegacyUiStorage();

/**
 * The rail's places. `home` is one game's page; `timeline` is the Calendar;
 * `backlog` every quest, event and note. `notes` is the old Notes place, kept so
 * a restored route still lands: it shows the Backlog's Notes.
 */
export type Tab = 'today' | 'backlog' | 'timeline' | 'home' | 'notes' | 'settings';
/** The Backlog's ways of seeing the same items: the tree, what ends soon, deadlines by day, achievements, loose notes. */
export type BacklogPreset = 'all' | 'ending-soon' | 'deadline' | 'achievements' | 'notes';
export const BACKLOG_PRESET_IDS: readonly BacklogPreset[] = ['all', 'ending-soon', 'deadline', 'achievements', 'notes'];
/** The game drawer's parts. */
export type DrawerSection = 'resources' | 'pulls' | 'codes';
/** A game page's own tabs. Pulls, Quests, News (Catch up) and Notes live inside each game. */
export type GameTab = 'track' | 'events' | 'codes' | 'pulls' | 'quests' | 'news' | 'notes';
export const GAME_TABS: readonly GameTab[] = ['track', 'events', 'codes', 'pulls', 'quests', 'news', 'notes'];
/** Today as one ordered list of steps across games, or as the ranked games. */
export type TodayView = 'steps' | 'games';
export const DEFAULT_TODAY_TAB_ORDER: readonly TodayView[] = ['steps', 'games'];
/** Rearrangeable & toggleable widgets on Today's pinboard. */
export type TodayWidgetId = 'pulse' | 'energy' | 'checkpoints' | 'active' | 'codes' | 'story' | 'upcoming';
/** Phone placement for Today's pinboard rail relative to the Steps list. */
export type TodayPinboardPlacement = 'above' | 'below';
export const ALL_TODAY_WIDGETS: readonly TodayWidgetId[] = [
  'pulse',
  'energy',
  'checkpoints',
  'active',
  'codes',
  'story',
  'upcoming',
];
/** Energy Radar repeats the energy steps and codes sit in the side column, so both start off; all stay in the picker. */
export const DEFAULT_TODAY_WIDGETS: readonly TodayWidgetId[] = ['pulse', 'checkpoints', 'active', 'upcoming'];
/** Rearrangeable cards in Today's Bento Command Deck. */
export type TodayDeckCardId = 'pulse' | 'checkpoints' | 'roster';
export const DEFAULT_TODAY_DECK_ORDER: readonly TodayDeckCardId[] = ['pulse', 'checkpoints', 'roster'];
/** Rearrangeable cards in Today's Coming up side column. */
export type TodaySideCardId = 'week' | 'streams' | 'starting' | 'codes';
export const DEFAULT_TODAY_SIDE_ORDER: readonly TodaySideCardId[] = ['week', 'streams', 'starting', 'codes'];
export type Theme = 'dark' | 'light';
/** What the player chose. System follows the device, which is the default. */
export type ThemePreference = Theme | 'system';

/** The device's own light or dark setting. */
export function systemTheme(): Theme {
  try {
    return window.matchMedia?.('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  } catch {
    return 'dark';
  }
}
export const resolveTheme = (preference: ThemePreference): Theme =>
  preference === 'system' ? systemTheme() : preference;
/** The Calendar's ways of seeing the same events: time bars, or a month grid. */
export type TimelineView = 'lanes' | 'month';
export const TIMELINE_VIEWS: readonly TimelineView[] = ['lanes', 'month'];
/** Views the Calendar once had, now Backlog presets: Agenda is By deadline, Soon is Ending soon. */
export type LegacyTimelineView = 'agenda' | 'soon';
/** How much time the Calendar's timeline spans: a week, four weeks, or a season (nine weeks). */
export type TimelineRange = 'week' | 'month' | 'season';
/** Whether the Calendar timeline groups rows by game or mixes all games ending soonest first. */
export type TimelineGrouping = 'game' | 'ending';

/**
 * The theme is a token re-point on the root element — see index.css. Nothing
 * below the token layer knows a theme exists, so this is the only place in the
 * app that touches the DOM for it.
 */
/**
 * The page ground per theme. Must match --color-surface-0 in index.css, the
 * literals in index.html's pre-paint script, and THEME_GROUND re-exported from
 * theme.ts — design-tokens.test.ts asserts all four agree.
 *
 * It lives here rather than in theme.ts because theme.ts imports this store for
 * its hooks, and a colour constant is not worth an import cycle.
 */
export const THEME_GROUND: Record<Theme, string> = { dark: '#121317', light: '#f7f7fa' };

/** What the pre-paint script in index.html reads: the properties for each theme, so a reload paints the chosen palette first. */
export const PAINT_STORAGE_KEY = 'memoria-paint';

/** The accent chosen for a palette family, or null for that family's default. */
export function accentFor(accents: Partial<Record<string, string>>, palette: string): string | null {
  return accents[findPalette(palette).family.id] ?? null;
}

export function applyTheme(theme: Theme, palette: string = DEFAULT_PALETTE, accent: string | null = null): void {
  if (typeof document === 'undefined') return;
  const root = document.documentElement;
  root.dataset.theme = theme;
  for (const property of PALETTE_PROPERTIES) root.style.removeProperty(property);
  for (const [property, value] of Object.entries(paletteVars(palette, theme, accent))) {
    root.style.setProperty(property, value);
  }
  // The pre-paint script in index.html sets this too, but only on load. Without
  // it here, switching theme leaves the mobile browser chrome and installed PWA
  // system UI the old colour until the next reload.
  const ground = surfacesOf(palette, theme).ground;
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', ground);
  try {
    const paint = (forTheme: Theme) => ({
      ground: surfacesOf(palette, forTheme).ground,
      vars: paletteVars(palette, forTheme, accent),
    });
    localStorage.setItem(PAINT_STORAGE_KEY, JSON.stringify({ dark: paint('dark'), light: paint('light') }));
  } catch {
    // Without storage the palette still applies; a reload just paints Memoria first.
  }
}

export type GameEditorSection = 'game' | 'resets' | 'resources' | 'spend' | 'tasks' | 'reminders' | 'events';

/**
 * Settings' six sections, in menu order. The keys outlive their labels:
 * `reminders` reads "Time & reminders", `connections` "Accounts", `sync`
 * "This device & sync", `data` "Data & About".
 */
export type SettingsSection = 'games' | 'reminders' | 'appearance' | 'connections' | 'sync' | 'data';

/**
 * Sections that were folded into others, and where each now lives: General's
 * timezone went to Time & reminders, This PC to This device & sync, and
 * Updates and Activity to Data & About.
 */
export const FOLDED_SECTIONS = {
  general: 'reminders',
  updates: 'data',
  device: 'sync',
  activity: 'data',
} as const satisfies Record<string, SettingsSection>;
export type LegacySettingsSection = keyof typeof FOLDED_SECTIONS;

/** A section as asked for, by a current key or a folded one, as it is now shown. */
export function settingsSectionFor(section: SettingsSection | LegacySettingsSection): SettingsSection {
  return section in FOLDED_SECTIONS ? FOLDED_SECTIONS[section as LegacySettingsSection] : (section as SettingsSection);
}

export type SheetRoute =
  | { kind: 'game'; gameId: string; section?: GameEditorSection }
  | { kind: 'addGame' }
  | { kind: 'event'; gameId?: string; eventId?: string }
  /** The quick view of an existing event; its editor is the `event` route. */
  | { kind: 'eventPeek'; eventId: string }
  | { kind: 'reminder' }
  /** The guide: what each part of the app is, shown in miniature. */
  | { kind: 'guide' }
  /** Every keyboard shortcut, opened with `?` or from Settings. */
  | { kind: 'shortcuts' }
  /** What a game added since the player last caught up. */
  | null;

interface UIStore {
  tab: Tab;
  sheet: SheetRoute;
  reserveOpen: Record<string, boolean>;
  theme: Theme;
  focusedGameId: string | null;
  /** The tab open on a game's page. Session only; opening another game keeps it. */
  gameTab: GameTab;
  /** Which way the game's page moved last, for its entrance: a swipe can say, else the tab order does. */
  gameTabDirection: 1 | -1;
  setGameTab(tab: GameTab, direction?: 1 | -1): void;
  /** The open game's tabs, in order, as its page shows them. The swipe steps through these. */
  gameTabs: readonly GameTab[];
  setGameTabs(tabs: readonly GameTab[]): void;
  /** Steps or Games on Today. Remembered on this device. */
  todayView: TodayView;
  setTodayView(view: TodayView): void;
  /** User-arranged order of Today's top view tabs. Remembered on this device. */
  todayTabOrder: readonly TodayView[];
  setTodayTabOrder(order: readonly TodayView[]): void;
  /** Ordered list of pinned widgets shown on Today's pinboard. Remembered on this device. */
  todayWidgets: readonly TodayWidgetId[];
  setTodayWidgets(widgets: readonly TodayWidgetId[]): void;
  toggleTodayWidget(id: TodayWidgetId): void;
  resetTodayWidgets(): void;
  /** Where the compact pinboard rail sits on phones: above Steps (default) or below Steps. */
  todayPinboardPlacement: TodayPinboardPlacement;
  setTodayPinboardPlacement(placement: TodayPinboardPlacement): void;
  /** User-arranged order of Today's Bento Command Deck cards. Remembered on this device. */
  todayDeckOrder: readonly TodayDeckCardId[];
  setTodayDeckOrder(order: readonly TodayDeckCardId[]): void;
  /** User-arranged order of Today's side-column cards. Remembered on this device. */
  todaySideOrder: readonly TodaySideCardId[];
  setTodaySideOrder(order: readonly TodaySideCardId[]): void;
  /** How much of Today to show. Full (the default) is the whole plan. Remembered on this device. */
  todayPace: TodayPace;
  setTodayPace(pace: TodayPace): void;
  /** The game Focus narrows Today to. Remembered on this device. */
  todayFocusGameId: string | null;
  setTodayFocusGameId(gameId: string | null): void;
  /** Next-N: only what fits in this many minutes; null shows every step. Remembered on this device. */
  todayBudgetMinutes: 5 | 15 | 30 | null;
  setTodayBudgetMinutes(minutes: 5 | 15 | 30 | null): void;
  /** Away until this moment (epoch ms); null when home. Remembered on this device. */
  awayUntil: number | null;
  awayStartedAt: number | null;
  setAway(until: number | null, startedAt?: number): void;
  /** The command palette. Session only. */
  paletteOpen: boolean;
  setPaletteOpen(open: boolean): void;
  /** Session-only route controls survive navigation, without entering backups. */
  timelineView: TimelineView | null;
  timelineShowFinished: boolean;
  /** Games the Calendar hides, by id. Its own filter: opening a game never sets it. Session only. */
  timelineHiddenGameIds: string[];
  toggleTimelineGame(gameId: string): void;
  /** Null follows the window: a week on a phone, four weeks wider. Session only. */
  timelineRange: TimelineRange | null;
  setTimelineRange(range: TimelineRange): void;
  /** Group timeline lanes by game (default) or flatten all games ending soonest first. Remembered on this device. */
  timelineGrouping: TimelineGrouping;
  setTimelineGrouping(grouping: TimelineGrouping): void;
  /** An old Agenda or Soon view opens its Backlog preset instead. */
  setTimelineView(view: TimelineView | LegacyTimelineView): void;
  setTimelineShowFinished(show: boolean): void;
  /** Set when first-run setup finishes: only a new install sees the hints. */
  setFocusedGameId(gameId: string | null): void;
  /** The last game whose page was open, for Alt+4 (Games) from another place. Session only. */
  lastGameId: string | null;
  setTab(tab: Tab): void;
  /**
   * The game Today, Backlog and Calendar show, or null for every game. One
   * choice shared by the three, so moving between them keeps it. Session only.
   */
  scopedGameId: string | null;
  setScopedGameId(gameId: string | null): void;
  /** The Backlog's view. Session only. */
  backlogPreset: BacklogPreset;
  setBacklogPreset(preset: BacklogPreset): void;
  /** The Backlog tree's open branches, zoom and filters, kept across leaving and coming back. Session only. */
  backlogView: BacklogView;
  /** Merges a patch, or one computed from the current view (for updates that build on it). */
  setBacklogView(patch: Partial<BacklogView> | ((current: BacklogView) => Partial<BacklogView>)): void;
  /** A row the Backlog opens on, expanded and selected, then clears. Session only. */
  backlogFocusRef: string | null;
  setBacklogFocusRef(ref: string | null): void;
  /** Opens the Backlog; a preset, game scope or row to focus is applied when given. */
  openBacklog(opts?: { preset?: BacklogPreset; gameId?: string | null; focusRef?: string | null }): void;
  /** The one game drawer, whichever page opened it. Session only. */
  drawerOpen: boolean;
  drawerGameId: string | null;
  drawerSection: DrawerSection;
  openDrawer(gameId: string, section?: DrawerSection): void;
  setDrawerSection(section: DrawerSection): void;
  closeDrawer(): void;
  /** The Settings pane shown beside its menu on wide windows. Session only. */
  settingsSection: SettingsSection;
  /**
   * A section was asked for by name (Device sync from a sync warning, say).
   * On a narrow screen Settings opens on its menu unless one was.
   */
  settingsPicked: boolean;
  /** Back to the menu on a narrow screen. */
  closeSettingsSection(): void;
  /** Also takes a folded section's old key, and opens where it went. */
  openSettings(section: SettingsSection | LegacySettingsSection): void;
  openSheet(sheet: NonNullable<SheetRoute>): void;
  closeSheet(): void;
  setReserveOpen(id: string, open: boolean | undefined): void;
  setTheme(theme: Theme): void;
  /** A once-a-year choice, made in Settings. */
  themePreference: ThemePreference;
  setThemePreference(preference: ThemePreference): void;
  toggleTheme(): void;
  /** A palette flavour id from palettes.ts. */
  palette: string;
  /** The accent chosen per palette family; a missing family uses its default. */
  accents: Partial<Record<string, string>>;
  setPalette(palette: string): void;
  setAccent(accent: string): void;
  /** The app's form (looks.ts). Remembered on this device. */
  look: LookId;
  setLook(look: LookId): void;
  /** Elaborate shows the words; Minimal only the facts and controls. Remembered on this device. */
  detail: Detail;
  setDetail(detail: Detail): void;
  /** The mark's metal, its lighting, its tile, and the app's backdrop (brand.ts). Remembered on this device. */
  markColour: MarkColourId;
  setMarkColour(colour: MarkColourId): void;
  markShading: MarkShadingId;
  setMarkShading(shading: MarkShadingId): void;
  markBacking: MarkBackingId;
  setMarkBacking(backing: MarkBackingId): void;
  backdrop: BackdropId;
  setBackdrop(backdrop: BackdropId): void;
  /**
   * Shows which options the Microsoft Store and Google Play Pro tier would
   * hold (entitlements.ts). Off by default, and off nothing is locked.
   */
  previewStoreLocks: boolean;
  setPreviewStoreLocks(on: boolean): void;
  /** Vibration on touch: swipes, scrubs and ticks. Remembered on this device. */
  vibration: boolean;
  setVibration(on: boolean): void;
  /** Genshin's Miliastra lane in the Backlog before anything there is ticked. Remembered on this device. */
  showMiliastra: boolean;
  setShowMiliastra(show: boolean): void;
  /** Games (by id) whose first-run "Where are you?" Story card was skipped. Remembered on this device. */
  storyCatchUpDismissed: Record<string, boolean>;
  dismissStoryCatchUp(gameId: string): void;
  /**
   * The dock's game shelf, on a tall screen: a moment's overlay that only Games
   * opens. Any route change, a picked game included, closes it. Session only.
   */
  shelfOpen: boolean;
  setShelfOpen(open: boolean): void;
  /** The side rail's game list, on a wide screen. Open unless folded away. Remembered on this device. */
  railGamesOpen: boolean;
  setRailGamesOpen(open: boolean): void;
  /** The places' icon set (nav-icons.tsx). Remembered on this device. */
  iconSet: IconSet;
  setIconSet(set: IconSet): void;
  /** How game icons are drawn unless a game has its own choice. Remembered on this device. */
  logoStyle: LogoStyle;
  setLogoStyle(style: LogoStyle): void;
  /** Silhouette of game icons (squircle, circle, or soft square). Remembered on this device. */
  logoShape: LogoShape;
  setLogoShape(shape: LogoShape): void;
  /** Soft breathing pulse on each game icon's dual-colour border. Remembered on this device. */
  logoPulse: boolean;
  setLogoPulse(on: boolean): void;
  /** A game's own icon choice, by logoKey: a style, and the symbol when it is Symbol. */
  gameIcons: Record<string, GameIconChoice>;
  setGameIcon(key: string, choice: GameIconChoice | null): void;
  /** How the Notes page lays notes out. Remembered on this device. */
  notesView: NotesView;
  setNotesView(patch: Partial<NotesView>): void;
  /** A short notice with an Undo, over the dock. Session only. */
  undoNotice: UndoNotice | null;
  showUndo(text: string, undo: () => void): void;
  /** Hold the Undo while it is pointed at or focused; resuming gives back what it had left. */
  pauseUndo(): void;
  resumeUndo(): void;
  dismissUndo(): void;
}

export type BacklogLaneFilter = TreeLaneId | 'all';
export type BacklogAchMode = 'missable' | 'all' | 'only' | 'off';
export interface BacklogView {
  /** Open branches per game id, by node ref. */
  expanded: Record<string, ReadonlySet<string>>;
  /** The branch each game's tree is zoomed into, or null for its whole tree. */
  zoom: Record<string, string | null>;
  lane: BacklogLaneFilter;
  hideDone: boolean;
  newOnly: boolean;
  achMode: BacklogAchMode;
}
export const DEFAULT_BACKLOG_VIEW: BacklogView = {
  expanded: {},
  zoom: {},
  lane: 'all',
  hideDone: false,
  newOnly: false,
  achMode: 'missable',
};

export interface NotesView {
  /** Each game's notes under its name, or one wall of every note. */
  group: 'game' | 'wall';
  sort: NoteSort;
  /** Compact clips each note to a few lines until it is opened. */
  density: 'comfortable' | 'compact';
  /** All notes, general ones (no game), or one game's. */
  filter: string;
}
export const DEFAULT_NOTES_VIEW: NotesView = { group: 'game', sort: 'manual', density: 'comfortable', filter: 'all' };

export interface GameIconChoice {
  style?: LogoStyle;
  glyph?: GlyphId;
  portrait?: string;
}

export interface UndoNotice {
  id: number;
  text: string;
  undo: () => void;
}
let undoTimer: ReturnType<typeof setTimeout> | undefined;
let undoSeq = 0;
/** When the latest Undo leaves; while it is held, how long it had left (0 when not held). */
let undoEnds = 0;
let undoLeft = 0;

/** A timer for the latest Undo only: a stale one finds a newer notice, or none, and leaves it. */
function armUndo(ms: number) {
  const id = undoSeq;
  clearTimeout(undoTimer);
  undoEnds = Date.now() + ms;
  undoTimer = setTimeout(() => {
    if (useUI.getState().undoNotice?.id === id) useUI.setState({ undoNotice: null });
  }, ms);
}

export const useUI = create<UIStore>()(
  persist(
    (set, get) => ({
      tab: 'today',
      sheet: null,
      reserveOpen: {},
      theme: resolveTheme('system'),
      focusedGameId: null,
      gameTab: 'track',
      gameTabDirection: 1,
      setGameTab: (gameTab, direction) =>
        set((current) => ({
          gameTab,
          gameTabDirection: direction ?? (GAME_TABS.indexOf(gameTab) >= GAME_TABS.indexOf(current.gameTab) ? 1 : -1),
        })),
      gameTabs: GAME_TABS,
      setGameTabs: (gameTabs) => set({ gameTabs }),
      todayView: 'steps',
      setTodayView: (todayView) => set({ todayView }),
      todayTabOrder: DEFAULT_TODAY_TAB_ORDER,
      setTodayTabOrder: (todayTabOrder) =>
        set({ todayTabOrder: readPermutation(todayTabOrder, DEFAULT_TODAY_TAB_ORDER) }),
      todayWidgets: DEFAULT_TODAY_WIDGETS,
      setTodayWidgets: (todayWidgets) => set({ todayWidgets: readSubset(todayWidgets, ALL_TODAY_WIDGETS) }),
      toggleTodayWidget: (id) =>
        set((state) => {
          const has = state.todayWidgets.includes(id);
          if (has) return { todayWidgets: state.todayWidgets.filter((item) => item !== id) };
          return { todayWidgets: [...state.todayWidgets, id] };
        }),
      resetTodayWidgets: () => set({ todayWidgets: DEFAULT_TODAY_WIDGETS }),
      todayPinboardPlacement: 'above',
      setTodayPinboardPlacement: (todayPinboardPlacement) => set({ todayPinboardPlacement }),
      todayDeckOrder: DEFAULT_TODAY_DECK_ORDER,
      setTodayDeckOrder: (todayDeckOrder) =>
        set({ todayDeckOrder: readPermutation(todayDeckOrder, DEFAULT_TODAY_DECK_ORDER) }),
      todaySideOrder: DEFAULT_TODAY_SIDE_ORDER,
      setTodaySideOrder: (todaySideOrder) =>
        set({ todaySideOrder: readPermutation(todaySideOrder, DEFAULT_TODAY_SIDE_ORDER) }),
      todayPace: 'full',
      setTodayPace: (todayPace) => set({ todayPace }),
      todayFocusGameId: null,
      setTodayFocusGameId: (todayFocusGameId) => set({ todayFocusGameId }),
      todayBudgetMinutes: null,
      setTodayBudgetMinutes: (todayBudgetMinutes) => set({ todayBudgetMinutes }),
      awayUntil: null,
      awayStartedAt: null,
      setAway: (until, startedAt = Date.now()) =>
        set(until == null ? { awayUntil: null, awayStartedAt: null } : { awayUntil: until, awayStartedAt: startedAt }),
      paletteOpen: false,
      setPaletteOpen: (paletteOpen) => set({ paletteOpen }),
      timelineView: null,
      timelineShowFinished: false,
      timelineHiddenGameIds: [],
      toggleTimelineGame: (gameId) =>
        set((state) => ({
          timelineHiddenGameIds: state.timelineHiddenGameIds.includes(gameId)
            ? state.timelineHiddenGameIds.filter((id) => id !== gameId)
            : [...state.timelineHiddenGameIds, gameId],
        })),
      timelineRange: null,
      setTimelineRange: (timelineRange) => set({ timelineRange }),
      timelineGrouping: 'game',
      setTimelineGrouping: (timelineGrouping) => set({ timelineGrouping }),
      setTimelineView: (view) => {
        if (view === 'agenda' || view === 'soon')
          get().openBacklog({ preset: view === 'agenda' ? 'deadline' : 'ending-soon' });
        else set({ timelineView: view });
      },
      setTimelineShowFinished: (timelineShowFinished) => set({ timelineShowFinished }),
      setFocusedGameId: (focusedGameId) =>
        set(focusedGameId ? { focusedGameId, lastGameId: focusedGameId } : { focusedGameId }),
      lastGameId: null,
      setTab: (tab) =>
        // Notes is the Backlog's Notes now; asking for the old place opens it there.
        // Leaving a game's page stops it being open (lastGameId still remembers it).
        tab === 'notes'
          ? set({ tab: 'backlog', backlogPreset: 'notes', shelfOpen: false, focusedGameId: null })
          : set({
              tab,
              shelfOpen: false,
              ...(tab === 'home' ? {} : { focusedGameId: null }),
              ...(tab === 'settings' ? { settingsPicked: false } : {}),
            }),
      scopedGameId: null,
      setScopedGameId: (scopedGameId) => set({ scopedGameId }),
      backlogPreset: 'all',
      setBacklogPreset: (backlogPreset) => set({ backlogPreset }),
      backlogView: DEFAULT_BACKLOG_VIEW,
      setBacklogView: (patch) =>
        set((state) => ({
          backlogView: { ...state.backlogView, ...(typeof patch === 'function' ? patch(state.backlogView) : patch) },
        })),
      backlogFocusRef: null,
      setBacklogFocusRef: (backlogFocusRef) => set({ backlogFocusRef }),
      openBacklog: (opts = {}) =>
        set({
          tab: 'backlog',
          shelfOpen: false,
          focusedGameId: null,
          ...(opts.preset ? { backlogPreset: opts.preset } : {}),
          ...(opts.gameId !== undefined ? { scopedGameId: opts.gameId } : {}),
          ...(opts.focusRef !== undefined ? { backlogFocusRef: opts.focusRef } : {}),
        }),
      drawerOpen: false,
      drawerGameId: null,
      drawerSection: 'resources',
      openDrawer: (drawerGameId, drawerSection = 'resources') => set({ drawerOpen: true, drawerGameId, drawerSection }),
      setDrawerSection: (drawerSection) => set({ drawerSection }),
      closeDrawer: () => set({ drawerOpen: false }),
      settingsSection: 'games',
      settingsPicked: false,
      openSettings: (section) =>
        set({
          tab: 'settings',
          settingsSection: settingsSectionFor(section),
          settingsPicked: true,
          shelfOpen: false,
          focusedGameId: null,
        }),
      closeSettingsSection: () => set({ settingsPicked: false }),
      openSheet: (sheet) => set({ sheet }),
      closeSheet: () => set({ sheet: null }),
      setReserveOpen: (id, open) =>
        set((state) => {
          const reserveOpen = { ...state.reserveOpen };
          if (open === undefined) delete reserveOpen[id];
          else reserveOpen[id] = open;
          return { reserveOpen };
        }),
      setTheme: (theme) => {
        applyTheme(theme, get().palette, accentFor(get().accents, get().palette));
        set({ theme, themePreference: theme });
      },
      themePreference: 'system',
      setThemePreference: (themePreference) => {
        const theme = resolveTheme(themePreference);
        applyTheme(theme, get().palette, accentFor(get().accents, get().palette));
        set({ theme, themePreference });
      },
      palette: DEFAULT_PALETTE,
      accents: {},
      setPalette: (palette) => {
        applyTheme(get().theme, palette, accentFor(get().accents, palette));
        set({ palette });
      },
      setAccent: (accent) => {
        const { palette, theme } = get();
        const accents = { ...get().accents, [findPalette(palette).family.id]: accent };
        applyTheme(theme, palette, accent);
        set({ accents });
      },
      look: DEFAULT_LOOK,
      setLook: (look) => {
        applyLook(look, get().detail, true);
        set({ look });
      },
      detail: DEFAULT_DETAIL,
      setDetail: (detail) => {
        applyLook(get().look, detail);
        set({ detail });
      },
      markColour: DEFAULT_MARK_COLOUR,
      setMarkColour: (markColour) => {
        set({ markColour });
        applyBrand(pickBrand(get()));
      },
      markShading: DEFAULT_MARK_SHADING,
      setMarkShading: (markShading) => {
        set({ markShading });
        applyBrand(pickBrand(get()));
      },
      markBacking: DEFAULT_MARK_BACKING,
      setMarkBacking: (markBacking) => {
        set({ markBacking });
        applyBrand(pickBrand(get()));
      },
      backdrop: DEFAULT_BACKDROP,
      setBackdrop: (backdrop) => {
        set({ backdrop });
        applyBrand(pickBrand(get()));
      },
      previewStoreLocks: false,
      setPreviewStoreLocks: (previewStoreLocks) => set({ previewStoreLocks }),
      vibration: true,
      setVibration: (vibration) => set({ vibration }),
      showMiliastra: false,
      setShowMiliastra: (showMiliastra) => set({ showMiliastra }),
      storyCatchUpDismissed: {},
      dismissStoryCatchUp: (gameId) =>
        set((state) => ({ storyCatchUpDismissed: { ...state.storyCatchUpDismissed, [gameId]: true } })),
      shelfOpen: false,
      setShelfOpen: (shelfOpen) => set({ shelfOpen }),
      railGamesOpen: true,
      setRailGamesOpen: (railGamesOpen) => set({ railGamesOpen }),
      iconSet: DEFAULT_ICON_SET,
      setIconSet: (iconSet) => set({ iconSet }),
      logoStyle: 'coin',
      setLogoStyle: (logoStyle) => set({ logoStyle }),
      logoShape: DEFAULT_LOGO_SHAPE,
      setLogoShape: (logoShape) => set({ logoShape }),
      logoPulse: true,
      setLogoPulse: (logoPulse) => set({ logoPulse }),
      gameIcons: {},
      setGameIcon: (key, choice) => {
        const next = { ...get().gameIcons };
        if (choice && (choice.style || choice.glyph || choice.portrait)) next[key] = choice;
        else delete next[key];
        set({ gameIcons: next });
      },
      notesView: DEFAULT_NOTES_VIEW,
      setNotesView: (patch) => set({ notesView: { ...get().notesView, ...patch } }),
      undoNotice: null,
      showUndo: (text, undo) => {
        undoLeft = 0;
        set({ undoNotice: { id: ++undoSeq, text, undo } });
        armUndo(7000);
      },
      pauseUndo: () => {
        if (undoLeft || !get().undoNotice) return;
        clearTimeout(undoTimer);
        undoLeft = Math.max(1, undoEnds - Date.now());
      },
      // Let go, it gets back what it had left, never less than a moment to reach it.
      resumeUndo: () => {
        if (undoLeft) armUndo(Math.max(undoLeft, 2500));
        undoLeft = 0;
      },
      dismissUndo: () => {
        clearTimeout(undoTimer);
        set({ undoNotice: null });
      },
      toggleTheme: () => get().setTheme(get().theme === 'dark' ? 'light' : 'dark'),
    }),
    {
      // Device-only display preferences are intentionally shared by every identity in this browser.
      name: UI_STORAGE_KEY,
      // The reserve disclosure is now opt-in rather than self-opening, which
      // only works if the opt-in survives a reload — otherwise every visit
      // re-hides a counter the user just said they wanted to watch.
      partialize: (state) => ({
        theme: state.theme,
        themePreference: state.themePreference,
        palette: state.palette,
        accents: state.accents,
        reserveOpen: state.reserveOpen,
        todayView: state.todayView,
        todayTabOrder: state.todayTabOrder,
        todayWidgets: state.todayWidgets,
        todayPinboardPlacement: state.todayPinboardPlacement,
        timelineGrouping: state.timelineGrouping,
        todayDeckOrder: state.todayDeckOrder,
        todaySideOrder: state.todaySideOrder,
        todayPace: state.todayPace,
        todayFocusGameId: state.todayFocusGameId,
        todayBudgetMinutes: state.todayBudgetMinutes,
        awayUntil: state.awayUntil,
        awayStartedAt: state.awayStartedAt,
        look: state.look,
        detail: state.detail,
        markColour: state.markColour,
        markShading: state.markShading,
        markBacking: state.markBacking,
        backdrop: state.backdrop,
        previewStoreLocks: state.previewStoreLocks,
        vibration: state.vibration,
        showMiliastra: state.showMiliastra,
        storyCatchUpDismissed: state.storyCatchUpDismissed,
        railGamesOpen: state.railGamesOpen,
        notesView: state.notesView,
        iconSet: state.iconSet,
        logoStyle: state.logoStyle,
        logoShape: state.logoShape,
        logoPulse: state.logoPulse,
        gameIcons: state.gameIcons,
      }),
      merge: (persisted, current) => {
        // Rebuilt from a whitelist rather than spread over the defaults. This
        // store has retired several knobs (text size, focus columns, the Cards
        // layout, the Tonight position, the timeline view and range), and a
        // spread carries every one of them forward as inert junk on the devices
        // that still have them persisted. Only what is named here survives a
        // reload.
        const stored = (persisted ?? {}) as Partial<UIStore>;
        const reserveOpen =
          stored.reserveOpen && typeof stored.reserveOpen === 'object'
            ? Object.fromEntries(Object.entries(stored.reserveOpen).filter(([, open]) => typeof open === 'boolean'))
            : current.reserveOpen;
        // A theme saved before the preference existed was a choice; keep it.
        const themePreference: ThemePreference =
          stored.themePreference === 'system' || stored.themePreference === 'dark' || stored.themePreference === 'light'
            ? stored.themePreference
            : stored.theme === 'dark' || stored.theme === 'light'
              ? stored.theme
              : 'system';
        return {
          ...current,
          themePreference,
          theme: resolveTheme(themePreference),
          palette: isPaletteId(stored.palette) ? stored.palette : DEFAULT_PALETTE,
          accents:
            stored.accents && typeof stored.accents === 'object'
              ? Object.fromEntries(
                  Object.entries(stored.accents).filter(
                    ([family, accent]) => typeof accent === 'string' && FAMILIES.some((known) => known.id === family),
                  ),
                )
              : {},
          reserveOpen,
          todayView: stored.todayView === 'games' ? 'games' : 'steps',
          todayTabOrder: readPermutation(stored.todayTabOrder, DEFAULT_TODAY_TAB_ORDER),
          todayWidgets: Array.isArray(stored.todayWidgets)
            ? readSubset(stored.todayWidgets, ALL_TODAY_WIDGETS)
            : DEFAULT_TODAY_WIDGETS,
          todayPinboardPlacement: stored.todayPinboardPlacement === 'below' ? 'below' : 'above',
          timelineGrouping: stored.timelineGrouping === 'ending' ? 'ending' : 'game',
          todayDeckOrder: readPermutation(stored.todayDeckOrder, DEFAULT_TODAY_DECK_ORDER),
          todaySideOrder: readPermutation(stored.todaySideOrder, DEFAULT_TODAY_SIDE_ORDER),
          todayPace: TODAY_PACES.includes(stored.todayPace as TodayPace) ? stored.todayPace! : 'full',
          todayFocusGameId:
            typeof stored.todayFocusGameId === 'string' && stored.todayFocusGameId.length <= 160
              ? stored.todayFocusGameId
              : null,
          todayBudgetMinutes:
            stored.todayBudgetMinutes === 5 || stored.todayBudgetMinutes === 15 || stored.todayBudgetMinutes === 30
              ? stored.todayBudgetMinutes
              : null,
          ...readAway(stored.awayUntil, stored.awayStartedAt),
          look: isLookId(stored.look) ? stored.look : DEFAULT_LOOK,
          detail: isDetail(stored.detail) ? stored.detail : DEFAULT_DETAIL,
          markColour: isMarkColourId(stored.markColour) ? stored.markColour : DEFAULT_MARK_COLOUR,
          markShading: isMarkShadingId(stored.markShading) ? stored.markShading : DEFAULT_MARK_SHADING,
          markBacking: isMarkBackingId(stored.markBacking) ? stored.markBacking : DEFAULT_MARK_BACKING,
          backdrop: isBackdropId(stored.backdrop) ? stored.backdrop : DEFAULT_BACKDROP,
          previewStoreLocks: stored.previewStoreLocks === true,
          railGamesOpen: stored.railGamesOpen !== false,
          vibration: stored.vibration !== false,
          showMiliastra: stored.showMiliastra === true,
          storyCatchUpDismissed: readDismissed(stored.storyCatchUpDismissed),
          notesView: readNotesView(stored.notesView),
          iconSet: isIconSet(stored.iconSet) ? stored.iconSet : DEFAULT_ICON_SET,
          logoStyle: isLogoStyle(stored.logoStyle) ? stored.logoStyle : 'coin',
          logoShape: isLogoShape(stored.logoShape) ? stored.logoShape : DEFAULT_LOGO_SHAPE,
          logoPulse: stored.logoPulse !== false,
          gameIcons: readGameIcons(stored.gameIcons),
        };
      },
    },
  ),
);

/** A stored Away window: two finite moments, the end after the start, or none. */
function readAway(until: unknown, startedAt: unknown): { awayUntil: number | null; awayStartedAt: number | null } {
  if (typeof until !== 'number' || !Number.isFinite(until) || until <= 0)
    return { awayUntil: null, awayStartedAt: null };
  const start = typeof startedAt === 'number' && Number.isFinite(startedAt) && startedAt < until ? startedAt : null;
  return { awayUntil: until, awayStartedAt: start };
}

/** A stored Notes layout, each field checked, so an old or odd value falls back to the default. */
function readNotesView(raw: unknown): NotesView {
  const stored = (raw && typeof raw === 'object' ? raw : {}) as Partial<NotesView>;
  return {
    group: stored.group === 'wall' ? 'wall' : 'game',
    sort: stored.sort === 'edited' || stored.sort === 'title' ? stored.sort : 'manual',
    density: stored.density === 'compact' ? 'compact' : 'comfortable',
    filter: typeof stored.filter === 'string' && stored.filter ? stored.filter : 'all',
  };
}

/** Stored dismissals of the first-run Story card: game ids (bounded) set to true; anything else is dropped. */
function readDismissed(raw: unknown): Record<string, boolean> {
  if (!raw || typeof raw !== 'object') return {};
  return Object.fromEntries(
    Object.entries(raw as Record<string, unknown>).filter(([id, value]) => value === true && id.length <= 160),
  ) as Record<string, boolean>;
}

/** Validates a stored ordered subset of known ids (empty allowed when user unpins everything). */
function readSubset<T extends string>(raw: unknown, allowed: readonly T[]): readonly T[] {
  if (!Array.isArray(raw)) return allowed;
  const known = new Set<string>(allowed);
  const seen = new Set<T>();
  const out: T[] = [];
  for (const item of raw) {
    if (typeof item === 'string' && known.has(item) && !seen.has(item as T)) {
      seen.add(item as T);
      out.push(item as T);
    }
  }
  return out;
}

/** Validates a stored permutation of known ids, appending any missing defaults cleanly. */
function readPermutation<T extends string>(raw: unknown, defaults: readonly T[]): readonly T[] {
  if (!Array.isArray(raw)) return defaults;
  const known = new Set<string>(defaults);
  const seen = new Set<T>();
  const out: T[] = [];
  for (const item of raw) {
    if (typeof item === 'string' && known.has(item) && !seen.has(item as T)) {
      seen.add(item as T);
      out.push(item as T);
    }
  }
  for (const item of defaults) if (!seen.has(item)) out.push(item);
  return out;
}

/** Stored game icon choices, each checked; anything unknown is dropped. */
function readGameIcons(raw: unknown): Record<string, GameIconChoice> {
  if (!raw || typeof raw !== 'object') return {};
  const out: Record<string, GameIconChoice> = {};
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    if (!value || typeof value !== 'object') continue;
    const { style, glyph, portrait } = value as GameIconChoice;
    const choice: GameIconChoice = {
      ...(isLogoStyle(style) ? { style } : {}),
      ...(isGlyphId(glyph) ? { glyph } : {}),
      ...(isPortraitId(key, portrait) ? { portrait } : {}),
    };
    if (choice.style || choice.glyph || choice.portrait) out[key] = choice;
  }
  return out;
}
