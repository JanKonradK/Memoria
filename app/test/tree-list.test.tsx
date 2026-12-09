import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { TreeList, treeWindow, type TreeListRow } from '../src/components/workspace/TreeList';

function makeRow(index: number, overrides: Partial<TreeListRow> = {}): TreeListRow {
  return {
    ref: `row-${index}`,
    kind: 'quest',
    title: `Node ${index}`,
    indent: 0,
    hasChildren: false,
    expanded: false,
    status: 'todo',
    ...overrides,
  };
}

describe('TreeList', () => {
  it('bounds mounted DOM rows via virtualization and shifts the window on scroll', async () => {
    expect(treeWindow(0, 0, 480)).toEqual({ start: 0, end: 0 });

    const rows = Array.from({ length: 300 }, (_, index) => makeRow(index));
    render(
      <TreeList
        label="Backlog"
        rows={rows}
        rowHeight={44}
        overscan={5}
        viewportHeight={440}
        onTick={vi.fn()}
        onToggleExpand={vi.fn()}
        onZoom={vi.fn()}
      />,
    );

    const tree = screen.getByRole('tree', { name: 'Backlog' });
    const initialItems = within(tree).getAllByRole('treeitem');
    expect(initialItems.length).toBeLessThanOrEqual(25);
    expect(within(tree).getByRole('treeitem', { name: /Node 0/ })).toBeInTheDocument();
    expect(within(tree).queryByRole('treeitem', { name: /^Node 100$/ })).not.toBeInTheDocument();

    fireEvent.scroll(tree, { target: { scrollTop: 4400 } });
    // The window follows on the next frame, read once per frame.
    await waitFor(() => expect(within(tree).getByRole('treeitem', { name: /Node 100/ })).toBeInTheDocument());
    const scrolledItems = within(tree).getAllByRole('treeitem');
    // The window, plus the row holding the Tab stop (the first, until another is chosen).
    expect(scrolledItems.length).toBeLessThanOrEqual(26);
    expect(within(tree).queryByRole('treeitem', { name: /^Node 1$/ })).not.toBeInTheDocument();
  });

  it('keeps the focused row mounted as the one Tab stop when it scrolls out of the window', async () => {
    const rows = Array.from({ length: 300 }, (_, index) => makeRow(index));
    render(
      <TreeList
        label="Backlog"
        rows={rows}
        rowHeight={44}
        overscan={5}
        viewportHeight={440}
        onTick={vi.fn()}
        onToggleExpand={vi.fn()}
        onZoom={vi.fn()}
      />,
    );
    const tree = screen.getByRole('tree', { name: 'Backlog' });
    fireEvent.keyDown(tree, { key: 'ArrowDown' });
    fireEvent.keyDown(tree, { key: 'ArrowDown' });
    const active = within(tree).getByRole('treeitem', { name: /^Node 2$/ });
    expect(active).toHaveFocus();

    fireEvent.scroll(tree, { target: { scrollTop: 4400 } });
    await waitFor(() => expect(within(tree).getByRole('treeitem', { name: /^Node 100$/ })).toBeInTheDocument());
    // Still in the page, first in index order, and still the only tabbable row.
    const items = within(tree).getAllByRole('treeitem');
    expect(items[0]).toHaveAccessibleName(/^Node 2$/);
    expect(items[0]).toHaveFocus();
    expect(items.filter((item) => item.getAttribute('tabindex') === '0')).toEqual([items[0]]);
  });

  it('climbs out of a zoom with ArrowLeft at the top level and hands focus to the branch it left', () => {
    const onZoom = vi.fn();
    const rows = [makeRow(0, { title: 'Act one' }), makeRow(1, { title: 'Act two' })];
    const crumbs = [
      { ref: null, label: 'All story' },
      { ref: 'ser:archon', label: 'Archon Quest' },
      { ref: 'ch-1', label: 'Chapter I' },
    ];
    const { rerender } = render(
      <TreeList
        label="Story"
        rows={rows}
        breadcrumbs={crumbs}
        onTick={vi.fn()}
        onToggleExpand={vi.fn()}
        onZoom={onZoom}
      />,
    );
    const tree = screen.getByRole('tree', { name: 'Story' });
    fireEvent.keyDown(tree, { key: 'ArrowLeft' });
    expect(onZoom).toHaveBeenCalledWith('ser:archon', 'ch-1');

    // The view that replaced it receives the branch as focusRef and focuses it.
    const handled = vi.fn();
    rerender(
      <TreeList
        label="Story"
        rows={[makeRow(0, { ref: 'ch-0', title: 'Chapter 0' }), makeRow(1, { ref: 'ch-1', title: 'Chapter I' })]}
        breadcrumbs={crumbs.slice(0, 2)}
        focusRef="ch-1"
        onFocusHandled={handled}
        onTick={vi.fn()}
        onToggleExpand={vi.fn()}
        onZoom={onZoom}
      />,
    );
    const chapter = screen.getByRole('treeitem', { name: /Chapter I$/ });
    expect(chapter).toHaveFocus();
    expect(chapter).toHaveAttribute('tabindex', '0');
    expect(handled).toHaveBeenCalledTimes(1);
  });

  it('does not climb at the top of an unzoomed tree', () => {
    const onZoom = vi.fn();
    render(
      <TreeList
        label="Story"
        rows={[makeRow(0)]}
        breadcrumbs={[{ ref: null, label: 'All story' }]}
        onTick={vi.fn()}
        onToggleExpand={vi.fn()}
        onZoom={onZoom}
      />,
    );
    fireEvent.keyDown(screen.getByRole('tree', { name: 'Story' }), { key: 'ArrowLeft' });
    expect(onZoom).not.toHaveBeenCalled();
  });

  it('caps indentation at 2 levels and supports zoom controls and breadcrumbs', () => {
    const onZoom = vi.fn();
    const rows = [
      makeRow(0, { title: 'Root', indent: 0, hasChildren: true, expanded: true }),
      makeRow(1, { title: 'Branch', indent: 1, hasChildren: true, expanded: true }),
      makeRow(2, { title: 'Subgroup', indent: 2, hasChildren: true, expanded: true }),
      makeRow(3, { title: 'Deep leaf', indent: 4 }),
    ];

    render(
      <TreeList
        label="Story"
        rows={rows}
        breadcrumbs={[
          { ref: null, label: 'All story' },
          { ref: 'ser:archon', label: 'Archon Quest' },
          { ref: 'row-2', label: 'Subgroup' },
        ]}
        onTick={vi.fn()}
        onToggleExpand={vi.fn()}
        onZoom={onZoom}
      />,
    );

    const deep = screen.getByRole('treeitem', { name: /Deep leaf/ });
    expect(deep.style.getPropertyValue('--ws-indent')).toBe('24px');

    fireEvent.click(document.querySelector('[data-zoom="row-1"]')!);
    expect(onZoom).toHaveBeenCalledWith('row-1');

    const nav = screen.getByRole('navigation', { name: 'Breadcrumb' });
    const current = within(nav).getByText('Subgroup');
    expect(current).toHaveAttribute('aria-current', 'location');

    fireEvent.click(within(nav).getByRole('button', { name: 'Archon Quest' }));
    expect(onZoom).toHaveBeenCalledWith('ser:archon');
    fireEvent.click(within(nav).getByRole('button', { name: 'All story' }));
    expect(onZoom).toHaveBeenCalledWith(null);
  });

  it('supports roving tabindex, arrow navigation, Space ticks and Enter opens', () => {
    const onTick = vi.fn();
    const onToggleExpand = vi.fn();
    const onZoom = vi.fn();
    const onOpen = vi.fn();
    const rows = [
      makeRow(0, { title: 'Parent collapsed', indent: 0, hasChildren: true, expanded: false }),
      makeRow(1, { title: 'Expanded branch', indent: 0, hasChildren: true, expanded: true }),
      makeRow(2, { title: 'Deep parent', indent: 2, hasChildren: true, expanded: true }),
      makeRow(3, { title: 'Last leaf', indent: 2 }),
    ];

    render(
      <TreeList
        label="Quests"
        rows={rows}
        onTick={onTick}
        onToggleExpand={onToggleExpand}
        onZoom={onZoom}
        onOpen={onOpen}
      />,
    );

    const tree = screen.getByRole('tree', { name: 'Quests' });
    const item = (title: string) => screen.getByRole('treeitem', { name: new RegExp(title) });

    item('Parent collapsed').focus();
    expect(item('Parent collapsed')).toHaveAttribute('tabindex', '0');

    // Collapsed parent: ArrowRight expands
    fireEvent.keyDown(tree, { key: 'ArrowRight' });
    expect(onToggleExpand).toHaveBeenCalledWith(rows[0]);

    // Move to index 1 (expanded branch at indent 0), ArrowLeft collapses
    fireEvent.keyDown(tree, { key: 'ArrowDown' });
    expect(item('Expanded branch')).toHaveFocus();
    expect(item('Expanded branch')).toHaveAttribute('tabindex', '0');
    expect(item('Parent collapsed')).toHaveAttribute('tabindex', '-1');
    fireEvent.keyDown(tree, { key: 'ArrowLeft' });
    expect(onToggleExpand).toHaveBeenCalledWith(rows[1]);

    // Move to deep parent at indent 2: ArrowRight zooms
    fireEvent.keyDown(tree, { key: 'ArrowDown' });
    expect(item('Deep parent')).toHaveFocus();
    fireEvent.keyDown(tree, { key: 'ArrowRight' });
    expect(onZoom).toHaveBeenCalledWith('row-2');

    // End / Space / Enter
    fireEvent.keyDown(tree, { key: 'End' });
    expect(item('Last leaf')).toHaveFocus();
    fireEvent.keyDown(tree, { key: ' ' });
    expect(onTick).toHaveBeenCalledWith(rows[3]);
    fireEvent.keyDown(tree, { key: 'Enter' });
    expect(onOpen).toHaveBeenCalledWith(rows[3]);

    // ArrowLeft from nested leaf climbs to first earlier row with lower indent (row-1)
    fireEvent.keyDown(tree, { key: 'ArrowLeft' });
    expect(item('Expanded branch')).toHaveFocus();

    // Up / Home
    fireEvent.keyDown(tree, { key: 'ArrowUp' });
    expect(item('Parent collapsed')).toHaveFocus();
    fireEvent.keyDown(tree, { key: 'End' });
    fireEvent.keyDown(tree, { key: 'Home' });
    expect(item('Parent collapsed')).toHaveFocus();
  });

  it('renders passive bonuses without checkboxes and derived-done hollow ticks', () => {
    render(
      <TreeList
        label="This patch"
        activeNow={[{ id: 'p1', label: 'Ley Line Overflow', detail: '2× drops' }]}
        rows={[makeRow(0, { title: 'Hour of Ruin reward', status: 'done', derived: 'quest' })]}
        onTick={vi.fn()}
        onToggleExpand={vi.fn()}
        onZoom={vi.fn()}
      />,
    );

    const active = screen.getByRole('list', { name: 'Active now' });
    expect(active).toHaveTextContent('Ley Line Overflow');
    expect(active).toHaveTextContent('2× drops');
    expect(within(active).queryByRole('checkbox')).not.toBeInTheDocument();
    expect(within(active).queryByRole('button')).not.toBeInTheDocument();

    const row = screen.getByRole('treeitem', { name: /Hour of Ruin reward, done by a quest/ });
    expect(row).toHaveAttribute('data-derived', 'quest');
    expect(row).toHaveAttribute('aria-checked', 'true');
    const tick = row.querySelector('[data-derived-tick]');
    expect(tick).toHaveTextContent('✓');
  });
});
