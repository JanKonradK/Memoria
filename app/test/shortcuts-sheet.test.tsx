import { render, screen, within } from '@testing-library/react';
import { expect, it } from 'vitest';
import { ShortcutsSheet } from '../src/components/ShortcutsSheet';
import { ALT_PLACES } from '../src/routes';

const LABELS = { today: 'Today', backlog: 'Backlog', calendar: 'Calendar', games: 'Games', settings: 'Settings' };

function rows(title: string) {
  const section = screen.getByRole('region', { name: title });
  return within(section)
    .getAllByRole('term')
    .map((term) => ({
      does: term.textContent,
      keys: Array.from(term.nextElementSibling?.querySelectorAll('kbd') ?? [], (key) => key.textContent),
    }));
}

it('lists Alt+1–5 in the order the app answers them', () => {
  render(<ShortcutsSheet open />);
  const alt = rows('Navigation').filter((row) => row.keys[0] === 'Alt' && /^\d$/.test(row.keys[1] ?? ''));
  expect(alt).toEqual(ALT_PLACES.map((place, index) => ({ does: LABELS[place], keys: ['Alt', String(index + 1)] })));
});

it('documents Backlog search and the Calendar week keys, and never says spend', () => {
  render(<ShortcutsSheet open />);
  expect(rows('Backlog')).toEqual([{ does: 'Search', keys: ['/'] }]);
  expect(rows('Calendar').map((row) => row.keys[0])).toEqual(['[', ']', 'T']);
  expect(screen.getByText('Command palette: go anywhere, tick, add')).toBeInTheDocument();
  expect(screen.queryByText(/spend/i)).toBeNull();
});
