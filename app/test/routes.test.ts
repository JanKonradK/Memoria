import { describe, expect, it } from 'vitest';
import {
  ALT_PLACES,
  backlogPresetFor,
  LEGACY_ROUTES,
  routeForAltDigit,
  routeForTab,
  routeFromUrl,
  settingsSectionFrom,
  tabForRoute,
  timelineViewFor,
} from '../src/routes';
import { GAME_TABS, type Tab } from '../src/ui-store';

describe('legacy routes', () => {
  it.each([
    ['timeline', { place: 'calendar' }],
    ['home', { place: 'games' }],
    ['notes', { place: 'backlog', preset: 'notes' }],
    ['calendar/agenda', { place: 'backlog', preset: 'deadline' }],
    ['calendar/soon', { place: 'backlog', preset: 'ending-soon' }],
    ['settings/general', { place: 'settings', section: 'reminders' }],
    ['settings/updates', { place: 'settings', section: 'data' }],
    ['settings/device', { place: 'settings', section: 'sync' }],
    ['settings/activity', { place: 'settings', section: 'data' }],
  ])('%s leads where it went', (from, to) => {
    expect(LEGACY_ROUTES[from]).toEqual(to);
  });
});

describe('tabs', () => {
  it.each<Tab>(['today', 'backlog', 'home', 'timeline', 'settings'])('%s round-trips through its route', (tab) => {
    expect(tabForRoute(routeForTab(tab))).toBe(tab);
  });

  it('sends the old Notes tab to the Backlog’s Notes', () => {
    expect(routeForTab('notes')).toEqual({ place: 'backlog', preset: 'notes' });
    expect(tabForRoute(routeForTab('notes'))).toBe('backlog');
  });

  it('opens a scan over Today', () => {
    expect(tabForRoute({ place: 'scan' })).toBe('today');
  });
});

describe('Alt shortcuts', () => {
  it('follow the rail: Today, Backlog, Calendar, Games, Settings', () => {
    expect(['1', '2', '3', '4', '5'].map((digit) => routeForAltDigit(digit)?.place)).toEqual(ALT_PLACES);
    expect(ALT_PLACES).toEqual(['today', 'backlog', 'calendar', 'games', 'settings']);
  });

  it.each(['0', '6', 'x'])('ignore %s', (digit) => {
    expect(routeForAltDigit(digit)).toBeUndefined();
  });
});

describe('views and sections', () => {
  it.each(['lanes', 'month'])('keeps the %s view', (view) => {
    expect(timelineViewFor(view)).toBe(view);
  });

  it('drops an unknown view, and the views that became Backlog presets', () => {
    expect(timelineViewFor('agenda')).toBeUndefined();
    expect(timelineViewFor('soon')).toBeUndefined();
    expect(timelineViewFor('week')).toBeUndefined();
    expect(timelineViewFor(null)).toBeUndefined();
  });

  it.each([
    ['general', 'reminders'],
    ['updates', 'data'],
    ['device', 'sync'],
    ['activity', 'data'],
    ['sync', 'sync'],
    ['connections', 'connections'],
  ])('reads the %s section as %s', (from, to) => {
    expect(settingsSectionFrom(from)).toBe(to);
  });

  it('drops an unknown section', () => {
    expect(settingsSectionFrom('billing')).toBeUndefined();
    expect(settingsSectionFrom(undefined)).toBeUndefined();
  });
});

describe('links from widgets, the Quick Card and notifications', () => {
  it('opens a game, on a tab when it names one', () => {
    expect(routeFromUrl('memoria://game/abc')).toEqual({ place: 'games', gameId: 'abc' });
    expect(routeFromUrl('memoria://game/a%20b')).toEqual({ place: 'games', gameId: 'a b' });
    for (const tab of GAME_TABS) {
      expect(routeFromUrl(`memoria://game/abc/${tab}`)).toEqual({ place: 'games', gameId: 'abc', tab });
    }
    expect(routeFromUrl('memoria://game/abc/gone')).toEqual({ place: 'games', gameId: 'abc' });
  });

  it('opens the camera reader', () => {
    expect(routeFromUrl('memoria://scan')).toEqual({ place: 'scan' });
    expect(routeFromUrl('memoria://scan/')).toEqual({ place: 'scan' });
  });

  it('opens Calendar views and Settings sections, folded ones where they went', () => {
    expect(routeFromUrl('memoria://calendar/month')).toEqual({ place: 'calendar', view: 'month' });
    expect(routeFromUrl('memoria://calendar/week')).toEqual({ place: 'calendar' });
    expect(routeFromUrl('memoria://timeline')).toEqual({ place: 'calendar' });
    expect(routeFromUrl('memoria://settings/activity')).toEqual({ place: 'settings', section: 'data' });
    expect(routeFromUrl('memoria://settings/sync?from=widget')).toEqual({ place: 'settings', section: 'sync' });
  });

  it('opens Backlog views, and sends old Notes, Agenda and Soon links there', () => {
    expect(routeFromUrl('memoria://backlog')).toEqual({ place: 'backlog' });
    expect(routeFromUrl('memoria://backlog/deadline')).toEqual({ place: 'backlog', preset: 'deadline' });
    expect(routeFromUrl('memoria://backlog/achievements')).toEqual({ place: 'backlog', preset: 'achievements' });
    expect(routeFromUrl('memoria://backlog/nope')).toEqual({ place: 'backlog' });
    expect(routeFromUrl('memoria://notes')).toEqual({ place: 'backlog', preset: 'notes' });
    expect(routeFromUrl('memoria://notes/anything')).toEqual({ place: 'backlog', preset: 'notes' });
    expect(routeFromUrl('memoria://calendar/agenda')).toEqual({ place: 'backlog', preset: 'deadline' });
    expect(routeFromUrl('memoria://calendar/soon')).toEqual({ place: 'backlog', preset: 'ending-soon' });
    expect(backlogPresetFor('ending-soon')).toBe('ending-soon');
    expect(backlogPresetFor('soon')).toBeUndefined();
  });

  it('never reads a link through the prototype', () => {
    expect(routeFromUrl('memoria://constructor')).toEqual({ place: 'today' });
    expect(routeFromUrl('memoria://toString/x')).toEqual({ place: 'today' });
  });

  it('opens Today for anything else', () => {
    expect(routeFromUrl('memoria://')).toEqual({ place: 'today' });
    expect(routeFromUrl('memoria://nowhere')).toEqual({ place: 'today' });
    expect(routeFromUrl('https://example.com')).toEqual({ place: 'today' });
  });
});
