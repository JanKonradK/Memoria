import { useState } from 'react';
import { act, fireEvent, render, renderHook, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as haptics from '../src/haptics';
import { isClaimedByOther } from '../src/gestures';
import { HOLD_PROGRESS_VAR, useHoldStep, useLongPress } from '../src/hold';
import { closeContextMenu, ContextMenuHost, useContextMenu } from '../src/components/workspace/ContextMenu';
import { Popover, Tick } from '../src/components/primitives';
import { TreeList, type TreeListRow } from '../src/components/workspace/TreeList';

function touch(over: Partial<{ pointerId: number; clientX: number; clientY: number }> = {}) {
  return { pointerId: 1, pointerType: 'touch', isPrimary: true, clientX: 40, clientY: 60, ...over };
}

beforeEach(() => {
  closeContextMenu(false);
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  closeContextMenu(false);
});

describe('useHoldStep', () => {
  it('steps immediately, accelerates repeats with tick haptics, and cleans up timers', () => {
    vi.useFakeTimers();
    const buzzSpy = vi.spyOn(haptics, 'buzz').mockImplementation(() => {});
    const onStep = vi.fn();
    const { result, unmount } = renderHook(() => useHoldStep(onStep));

    act(() => result.current.start(10));
    expect(onStep).toHaveBeenCalledTimes(1);
    expect(onStep).toHaveBeenLastCalledWith(10);
    expect(result.current.holding).toBe(true);

    act(() => vi.advanceTimersByTime(280));
    expect(onStep).toHaveBeenCalledTimes(2);
    expect(buzzSpy).toHaveBeenCalledWith('tick');

    // Accelerates: 160ms, then 140ms, 120ms... down to 40ms floor.
    act(() => vi.advanceTimersByTime(160));
    expect(onStep).toHaveBeenCalledTimes(3);
    act(() => vi.advanceTimersByTime(140));
    expect(onStep).toHaveBeenCalledTimes(4);

    act(() => result.current.clear());
    expect(result.current.holding).toBe(false);
    act(() => vi.advanceTimersByTime(500));
    expect(onStep).toHaveBeenCalledTimes(4);

    // Also cleans up safely on unmount even while active.
    act(() => result.current.start(-1));
    unmount();
    act(() => vi.advanceTimersByTime(1000));
    expect(onStep).toHaveBeenCalledTimes(5);
  });
});

describe('useLongPress', () => {
  function Probe({ onLongPress, onClick }: { onLongPress: () => void; onClick?: () => void }) {
    const handlers = useLongPress({ onLongPress });
    return (
      <div data-testid="row" onClick={onClick} {...handlers}>
        <span>Body</span>
        <button type="button" data-hold-step="">
          +1
        </button>
        <input aria-label="Amount" />
      </div>
    );
  }

  it('ignores short taps, sets data-holding at 110ms, and fires after 420ms while swallowing the trailing click', () => {
    vi.useFakeTimers();
    const buzzSpy = vi.spyOn(haptics, 'buzz').mockImplementation(() => {});
    const onLongPress = vi.fn();
    const onClick = vi.fn();
    render(<Probe onLongPress={onLongPress} onClick={onClick} />);
    const row = screen.getByTestId('row');

    // Short tap (<110ms) neither shows data-holding nor triggers long-press.
    fireEvent.pointerDown(row, touch());
    expect(row).not.toHaveAttribute('data-holding');
    act(() => vi.advanceTimersByTime(90));
    expect(row).not.toHaveAttribute('data-holding');
    fireEvent.pointerUp(row, touch());
    act(() => vi.advanceTimersByTime(500));
    expect(onLongPress).not.toHaveBeenCalled();

    // Long press shows visual hold cue after 110ms, fires at 420ms, and blocks the release click.
    fireEvent.pointerDown(row, touch({ pointerId: 2 }));
    act(() => vi.advanceTimersByTime(120));
    expect(row).toHaveAttribute('data-holding');
    act(() => vi.advanceTimersByTime(310));
    expect(onLongPress).toHaveBeenCalledTimes(1);
    expect(row).not.toHaveAttribute('data-holding');
    expect(buzzSpy).toHaveBeenCalledWith('light');
    fireEvent.pointerUp(row, touch({ pointerId: 2 }));
    fireEvent.click(row);
    expect(onClick).not.toHaveBeenCalled();
  });

  it('cancels cleanly when moved more than 10px and ignores inputs and stepper buttons', () => {
    vi.useFakeTimers();
    const onLongPress = vi.fn();
    render(<Probe onLongPress={onLongPress} />);
    const row = screen.getByTestId('row');

    fireEvent.pointerDown(row, touch({ pointerId: 3, clientX: 10, clientY: 10 }));
    act(() => vi.advanceTimersByTime(150));
    expect(row).toHaveAttribute('data-holding');
    fireEvent.pointerMove(row, touch({ pointerId: 3, clientX: 25, clientY: 10 }));
    expect(row).not.toHaveAttribute('data-holding');
    act(() => vi.advanceTimersByTime(500));
    expect(onLongPress).not.toHaveBeenCalled();

    fireEvent.pointerDown(screen.getByRole('button', { name: '+1' }), touch({ pointerId: 4 }));
    act(() => vi.advanceTimersByTime(500));
    expect(onLongPress).not.toHaveBeenCalled();

    fireEvent.pointerDown(screen.getByRole('textbox', { name: 'Amount' }), touch({ pointerId: 5 }));
    act(() => vi.advanceTimersByTime(500));
    expect(onLongPress).not.toHaveBeenCalled();
  });

  it('times the hold cue from hold.ts and drops it when the press fires', () => {
    vi.useFakeTimers();
    vi.spyOn(haptics, 'buzz').mockImplementation(() => {});
    render(<Probe onLongPress={vi.fn()} />);
    const row = screen.getByTestId('row');
    fireEvent.pointerDown(row, touch({ pointerId: 6 }));
    act(() => vi.advanceTimersByTime(120));
    expect(row.style.getPropertyValue(HOLD_PROGRESS_VAR)).toBe('310ms');
    act(() => vi.advanceTimersByTime(310));
    expect(row.style.getPropertyValue(HOLD_PROGRESS_VAR)).toBe('');
  });

  it('holds the pointer from firing until the finger lifts, so no swipe takes it as the menu opens', () => {
    vi.useFakeTimers();
    vi.spyOn(haptics, 'buzz').mockImplementation(() => {});
    const view = render(<Probe onLongPress={vi.fn()} />);
    const row = screen.getByTestId('row');
    const other = Symbol('swipe');

    fireEvent.pointerDown(row, touch({ pointerId: 7 }));
    act(() => vi.advanceTimersByTime(430));
    expect(isClaimedByOther(7, other)).toBe(true);
    fireEvent.pointerUp(row, touch({ pointerId: 7 }));
    expect(isClaimedByOther(7, other)).toBe(false);

    // Never lifted (the event was lost): the fallback lets it go.
    fireEvent.pointerDown(row, touch({ pointerId: 8 }));
    act(() => vi.advanceTimersByTime(430));
    expect(isClaimedByOther(8, other)).toBe(true);
    act(() => vi.advanceTimersByTime(3000));
    expect(isClaimedByOther(8, other)).toBe(false);

    // Gone mid-hold: unmounting lets it go.
    fireEvent.pointerDown(row, touch({ pointerId: 9 }));
    act(() => vi.advanceTimersByTime(430));
    expect(isClaimedByOther(9, other)).toBe(true);
    view.unmount();
    expect(isClaimedByOther(9, other)).toBe(false);
  });
});

describe('ContextMenuHost and useContextMenu', () => {
  function Demo({ onRun }: { onRun: (action: string) => void }) {
    const menu = useContextMenu<HTMLDivElement>(() => ({
      label: 'Task actions',
      items: [
        { id: 'done', label: 'Mark done', onSelect: () => onRun('done') },
        { id: 'disabled', label: 'Locked', disabled: true, onSelect: () => onRun('locked') },
        { kind: 'separator', id: 'sep' },
        { id: 'delete', label: 'Delete', tone: 'danger', onSelect: () => onRun('delete') },
      ],
    }));
    return (
      <div>
        <div tabIndex={0} role="button" data-testid="trigger" {...menu}>
          Daily task
          <input aria-label="Inline reading" />
        </div>
        <button type="button">Outside</button>
        <ContextMenuHost />
      </div>
    );
  }

  it('opens on right-click, runs actions, and skips inputs and active text selections', () => {
    const onRun = vi.fn();
    render(<Demo onRun={onRun} />);
    const trigger = screen.getByTestId('trigger');

    // Inside input preserves native menu.
    const input = screen.getByRole('textbox', { name: 'Inline reading' });
    expect(fireEvent.contextMenu(input, { clientX: 20, clientY: 20 })).toBe(true);
    expect(screen.queryByRole('menu')).toBeNull();

    // Active non-empty selection preserves native Copy menu.
    vi.spyOn(window, 'getSelection').mockReturnValue({ toString: () => 'selected words' } as Selection);
    fireEvent.contextMenu(trigger, { clientX: 20, clientY: 20 });
    expect(screen.queryByRole('menu')).toBeNull();
    vi.restoreAllMocks();

    fireEvent.contextMenu(trigger, { clientX: 30, clientY: 40 });
    const menu = screen.getByRole('menu', { name: 'Task actions' });
    expect(within(menu).getByRole('menuitem', { name: 'Locked' })).toBeDisabled();
    fireEvent.click(within(menu).getByRole('menuitem', { name: 'Mark done' }));
    expect(onRun).toHaveBeenCalledWith('done');
    expect(screen.queryByRole('menu')).toBeNull();
  });

  it('supports Shift+F10, arrow navigation skipping disabled items, Escape focus restore, and outside click', async () => {
    const onRun = vi.fn();
    render(<Demo onRun={onRun} />);
    const trigger = screen.getByTestId('trigger');
    trigger.focus();

    fireEvent.keyDown(trigger, { key: 'F10', shiftKey: true });
    const menu = screen.getByRole('menu', { name: 'Task actions' });
    const doneItem = within(menu).getByRole('menuitem', { name: 'Mark done' });
    const deleteItem = within(menu).getByRole('menuitem', { name: 'Delete' });
    expect(doneItem).toHaveFocus();

    fireEvent.keyDown(menu, { key: 'ArrowDown' });
    expect(deleteItem).toHaveFocus();
    fireEvent.keyDown(menu, { key: 'ArrowUp' });
    expect(doneItem).toHaveFocus();
    fireEvent.keyDown(menu, { key: 'End' });
    expect(deleteItem).toHaveFocus();
    fireEvent.keyDown(menu, { key: 'Home' });
    expect(doneItem).toHaveFocus();

    fireEvent.keyDown(menu, { key: 'Escape' });
    expect(screen.queryByRole('menu')).toBeNull();
    await act(async () => {
      await new Promise((resolve) => requestAnimationFrame(resolve));
    });
    expect(trigger).toHaveFocus();

    // Outside pointerdown dismisses cleanly.
    fireEvent.contextMenu(trigger, { clientX: 30, clientY: 40 });
    expect(screen.getByRole('menu')).toBeInTheDocument();
    fireEvent.pointerDown(screen.getByRole('button', { name: 'Outside' }));
    expect(screen.queryByRole('menu')).toBeNull();
  });

  const nextFrame = () =>
    act(async () => {
      await new Promise((resolve) => requestAnimationFrame(resolve));
    });

  it('closes on Tab back to the trigger instead of tabbing on from the menu', async () => {
    render(<Demo onRun={vi.fn()} />);
    const trigger = screen.getByTestId('trigger');
    trigger.focus();
    fireEvent.keyDown(trigger, { key: 'F10', shiftKey: true });
    const menu = screen.getByRole('menu');
    // false: the default (moving focus on through the page) was prevented.
    expect(fireEvent.keyDown(menu, { key: 'Tab' })).toBe(false);
    expect(screen.queryByRole('menu')).toBeNull();
    await nextFrame();
    expect(trigger).toHaveFocus();
  });

  it('returns focus to the trigger after a keyboard choice, and follows the pointer with focus', async () => {
    const onRun = vi.fn();
    render(<Demo onRun={onRun} />);
    const trigger = screen.getByTestId('trigger');
    trigger.focus();
    fireEvent.keyDown(trigger, { key: 'F10', shiftKey: true });
    const deleteItem = screen.getByRole('menuitem', { name: 'Delete' });
    fireEvent.pointerMove(deleteItem);
    expect(deleteItem).toHaveFocus();
    fireEvent.click(screen.getByRole('menuitem', { name: 'Mark done' }));
    expect(onRun).toHaveBeenCalledWith('done');
    await nextFrame();
    expect(trigger).toHaveFocus();
  });

  it('moves focus to the row now in place, then the last row, then the list, when the trigger was deleted', async () => {
    function Row({ id, onDelete }: { id: string; onDelete: () => void }) {
      const menu = useContextMenu<HTMLLIElement>(() => ({
        label: `Row ${id}`,
        items: [{ id: 'delete', label: 'Delete', tone: 'danger', onSelect: onDelete }],
      }));
      return (
        <li role="listitem" tabIndex={0} data-testid={`row-${id}`} {...menu}>
          {id}
        </li>
      );
    }
    function Rows() {
      const [rows, setRows] = useState(['a', 'b', 'c']);
      return (
        <>
          <ul role="list" aria-label="Rows">
            {rows.map((id) => (
              <Row key={id} id={id} onDelete={() => setRows((all) => all.filter((row) => row !== id))} />
            ))}
          </ul>
          <ContextMenuHost />
        </>
      );
    }
    render(<Rows />);
    const deleteWithKeys = async (id: string) => {
      const row = screen.getByTestId(`row-${id}`);
      row.focus();
      fireEvent.keyDown(row, { key: 'ContextMenu' });
      fireEvent.click(screen.getByRole('menuitem', { name: 'Delete' }));
      await nextFrame();
    };

    await deleteWithKeys('b');
    expect(screen.queryByTestId('row-b')).toBeNull();
    expect(screen.getByTestId('row-c')).toHaveFocus();
    await deleteWithKeys('c');
    expect(screen.getByTestId('row-a')).toHaveFocus();
    await deleteWithKeys('a');
    const list = screen.getByRole('list', { name: 'Rows' });
    expect(list).toHaveFocus();
    expect(list).toHaveAttribute('tabindex', '-1');
  });

  it('wires TreeList selectedRef and right-click menu without nesting buttons inside treeitem', () => {
    const onRun = vi.fn();
    const rows: TreeListRow[] = [
      {
        ref: 'q1',
        kind: 'quest',
        title: 'Quest One',
        indent: 0,
        hasChildren: false,
        expanded: false,
        status: 'todo',
      },
    ];
    render(
      <>
        <TreeList
          label="Story"
          rows={rows}
          selectedRef="q1"
          onTick={() => {}}
          onToggleExpand={() => {}}
          onZoom={() => {}}
          getRowMenu={() => [{ id: 'open', label: 'Open details', onSelect: onRun }]}
        />
        <ContextMenuHost />
      </>,
    );
    const item = document.querySelector<HTMLElement>('[data-ref="q1"]')!;
    expect(item).toHaveAttribute('data-selected', 'true');
    expect(item.querySelector('button')).toBeNull();

    fireEvent.contextMenu(item, { clientX: 24, clientY: 24 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'Open details' }));
    expect(onRun).toHaveBeenCalledOnce();
  });
});

describe('Tick checkEnter="auto" and Popover clamp', () => {
  it('only plays check-pop when transitioning false -> true after mount', () => {
    const { container, rerender } = render(<Tick color="var(--color-ok)" checked checkEnter="auto" />);
    expect(container.querySelector('.check-pop')).toBeNull();

    rerender(<Tick color="var(--color-ok)" checked={false} checkEnter="auto" />);
    rerender(<Tick color="var(--color-ok)" checked checkEnter="auto" />);
    expect(container.querySelector('.check-pop')).not.toBeNull();
  });

  it('opens Popover and dismisses on Escape and outside pointerdown', () => {
    render(
      <div>
        <Popover
          label="Menu"
          trigger={(props) => (
            <button type="button" {...props}>
              Open
            </button>
          )}
        >
          <p>Inside</p>
        </Popover>
        <button type="button">Away</button>
      </div>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    expect(screen.getByRole('dialog', { name: 'Menu' })).toBeInTheDocument();
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    fireEvent.pointerDown(screen.getByRole('button', { name: 'Away' }));
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});
