import {
  BACKLOG_PRESET_IDS,
  FOLDED_SECTIONS,
  TIMELINE_VIEWS,
  GAME_TABS,
  settingsSectionFor,
  type GameTab,
  type LegacySettingsSection,
  type BacklogPreset,
  type SettingsSection,
  type Tab,
  type TimelineView,
} from './ui-store';

/**
 * Where the app can be sent, by a place rather than by the tab that shows it,
 * so a rename of a tab or a fold of a section changes this table and not every
 * caller: shortcuts, widgets, notification taps and old links all resolve here.
 */
export type Place = 'today' | 'backlog' | 'calendar' | 'games' | 'settings';

export type Route =
  | { place: 'today' }
  | { place: 'backlog'; preset?: BacklogPreset; gameId?: string }
  | { place: 'calendar'; view?: TimelineView }
  | { place: 'games'; gameId?: string; tab?: GameTab }
  | { place: 'settings'; section?: SettingsSection }
  | { place: 'scan' };

const SETTINGS_SECTIONS: readonly SettingsSection[] = [
  'games',
  'reminders',
  'appearance',
  'connections',
  'sync',
  'data',
];

/** Alt+1..5, in the side rail's order; they never move with the layout. */
export const ALT_PLACES: readonly Place[] = ['today', 'backlog', 'calendar', 'games', 'settings'];

/** Names that were routes once, and where each now leads. */
export const LEGACY_ROUTES: Readonly<Record<string, Route>> = {
  timeline: { place: 'calendar' },
  home: { place: 'games' },
  // Notes, the Calendar's Agenda and its Ending soon became Backlog views.
  notes: { place: 'backlog', preset: 'notes' },
  'calendar/agenda': { place: 'backlog', preset: 'deadline' },
  'calendar/soon': { place: 'backlog', preset: 'ending-soon' },
  ...Object.fromEntries(
    Object.entries(FOLDED_SECTIONS).map(([from, to]) => [`settings/${from}`, { place: 'settings', section: to }]),
  ),
};

/** The tab that shows a route. */
export function tabForRoute(route: Route): Tab {
  switch (route.place) {
    case 'calendar':
      return 'timeline';
    case 'games':
      return 'home';
    case 'scan':
      return 'today';
    default:
      return route.place;
  }
}

/** A tab as a route. */
export function routeForTab(tab: Tab): Route {
  if (tab === 'timeline') return { place: 'calendar' };
  if (tab === 'home') return { place: 'games' };
  if (tab === 'notes') return { place: 'backlog', preset: 'notes' };
  return { place: tab };
}

/** Alt+<digit>, or undefined when the digit names no place. */
export function routeForAltDigit(digit: string): Route | undefined {
  const place = ALT_PLACES[Number(digit) - 1];
  return place ? { place } : undefined;
}

export function backlogPresetFor(preset: string | null | undefined): BacklogPreset | undefined {
  return BACKLOG_PRESET_IDS.find((known) => known === preset);
}

export function timelineViewFor(view: string | null | undefined): TimelineView | undefined {
  return TIMELINE_VIEWS.find((known) => known === view);
}

/** A section as written in an old link or a stored preference: current, folded, or unknown. */
export function settingsSectionFrom(section: string | null | undefined): SettingsSection | undefined {
  if (!section) return undefined;
  if (section in FOLDED_SECTIONS) return settingsSectionFor(section as LegacySettingsSection);
  return SETTINGS_SECTIONS.find((known) => known === section);
}

export function gameTabFor(tab: string | null | undefined): GameTab | undefined {
  return GAME_TABS.find((known) => known === tab);
}

/**
 * A `memoria://` link, from a widget, the Quick Card or a notification tap.
 * `game/<id>[/<tab>]`, `backlog[/<preset>]`, `calendar[/<view>]`,
 * `settings[/<section>]`, `today`, `scan`, and the old `notes`; an unknown part
 * is dropped and an unknown link opens Today.
 */
export function routeFromUrl(url: string): Route {
  const match = /^memoria:\/\/([^?#]*)/.exec(url);
  if (!match) return { place: 'today' };
  const parts = match[1]!.split('/').filter(Boolean).map(decodeURIComponent);
  const [head, first, second] = parts;
  const legacyRoute = (key: string) => (Object.hasOwn(LEGACY_ROUTES, key) ? LEGACY_ROUTES[key] : undefined);
  const legacy = head && ((first && legacyRoute(`${head}/${first}`)) || legacyRoute(head));
  if (legacy) return legacy;
  switch (head) {
    case 'scan':
      return { place: 'scan' };
    case 'backlog': {
      const preset = backlogPresetFor(first);
      return preset ? { place: 'backlog', preset } : { place: 'backlog' };
    }
    case 'game':
    case 'games': {
      if (!first) return { place: 'games' };
      const tab = gameTabFor(second);
      return tab ? { place: 'games', gameId: first, tab } : { place: 'games', gameId: first };
    }
    case 'calendar': {
      const view = timelineViewFor(first);
      return view ? { place: 'calendar', view } : { place: 'calendar' };
    }
    case 'settings': {
      const section = settingsSectionFrom(first);
      return section ? { place: 'settings', section } : { place: 'settings' };
    }
    default:
      return { place: 'today' };
  }
}
