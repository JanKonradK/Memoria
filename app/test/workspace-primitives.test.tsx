import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Meter, Popover, Row, rowIndentPx, Section, SwatchGrid, Toolbar } from '../src/components/primitives';
import { Toast } from '../src/components/workspace/Toast';

afterEach(() => {
  vi.useRealTimers();
});

describe('Row', () => {
  it('renders a native main button without double-firing on click, and clicks outside controls activate the row', () => {
    const activate = vi.fn();
    const { container } = render(
      <Row title="Act II" meta="Chapter 3" trailing={<span>Tag</span>} onActivate={activate} />,
    );
    const outer = container.querySelector('.ws-row')!;
    expect(outer).toHaveAttribute('data-activatable', 'true');
    expect(outer).not.toHaveAttribute('role');
    const main = screen.getByRole('button', { name: /Act II/ });
    expect(main.tagName).toBe('BUTTON');
    expect(within(main).getByText('Chapter 3')).toBeInTheDocument();
    fireEvent.click(main);
    fireEvent.click(screen.getByText('Tag'));
    expect(activate).toHaveBeenCalledTimes(2);
  });

  it('answers Enter and Space when given an explicit ARIA role with onActivate', () => {
    const activate = vi.fn();
    render(<Row role="option" tabIndex={0} aria-selected="false" title="Scoped" onActivate={activate} />);
    const row = screen.getByRole('option', { name: /Scoped/ });
    fireEvent.keyDown(row, { key: 'Enter' });
    fireEvent.keyDown(row, { key: ' ' });
    fireEvent.click(row);
    expect(activate).toHaveBeenCalledTimes(3);
  });

  it('keeps leading and trailing controls sibling to the main button and leaves their presses to them', () => {
    const activate = vi.fn();
    const tick = vi.fn();
    const pin = vi.fn();
    render(
      <Row
        title="Ley Line"
        onActivate={activate}
        leading={
          <button type="button" onClick={tick}>
            Done
          </button>
        }
        trailing={
          <button type="button" onClick={pin}>
            Pin
          </button>
        }
      />,
    );
    const main = screen.getByRole('button', { name: 'Ley Line' });
    const doneButton = screen.getByRole('button', { name: 'Done' });
    const pinButton = screen.getByRole('button', { name: 'Pin' });
    expect(main.contains(doneButton)).toBe(false);
    expect(main.contains(pinButton)).toBe(false);
    fireEvent.click(doneButton);
    fireEvent.click(pinButton);
    expect(tick).toHaveBeenCalledOnce();
    expect(pin).toHaveBeenCalledOnce();
    expect(activate).not.toHaveBeenCalled();
    fireEvent.click(main);
    expect(activate).toHaveBeenCalledOnce();
  });

  it('is plain content without an action', () => {
    const { container } = render(<Row title="Note" />);
    const row = container.querySelector('.ws-row')!;
    expect(row).not.toHaveAttribute('role');
    expect(row).not.toHaveAttribute('tabindex');
  });

  it('steps in 12px a level and never past two', () => {
    expect([0, 1, 2, 3, 9].map((indent) => rowIndentPx(indent))).toEqual([0, 12, 24, 24, 24]);
    const { container } = render(<Row title="Deep" indent={4} />);
    expect((container.firstChild as HTMLElement).style.getPropertyValue('--ws-indent')).toBe('24px');
  });

  it('marks done and derived-done for its styles', () => {
    const { container } = render(<Row title="Trial" done derived="quest" density="compact" />);
    const row = container.firstChild as HTMLElement;
    expect(row).toHaveAttribute('data-done', 'true');
    expect(row).toHaveAttribute('data-derived', 'quest');
    expect(row).toHaveAttribute('data-density', 'compact');
  });
});

describe('Toolbar', () => {
  it('is a labelled group with its scope, filters and tools in order', () => {
    render(
      <Toolbar
        label="Backlog tools"
        sticky
        leading={<span>All</span>}
        filters={<button type="button">Ending soon</button>}
        trailing={<button type="button">Search</button>}
      />,
    );
    const bar = screen.getByRole('group', { name: 'Backlog tools' });
    expect(bar).toHaveAttribute('data-sticky', 'true');
    expect([...bar.children].map((child) => child.className)).toEqual([
      'ws-toolbar-leading',
      'ws-toolbar-filters',
      'ws-toolbar-trailing',
    ]);
  });

  it('leaves out the slots it is not given', () => {
    render(<Toolbar label="Bare" filters={<span>Only</span>} />);
    expect(screen.getByRole('group', { name: 'Bare' }).children).toHaveLength(1);
  });
});

describe('Section', () => {
  it('names its region by its heading, with a count and an action', () => {
    render(
      <Section title="Story" count={12} action={<button type="button">Add</button>}>
        <p>Rows</p>
      </Section>,
    );
    const region = screen.getByRole('region', { name: /Story/ });
    expect(within(region).getByRole('heading', { level: 2 })).toHaveTextContent('Story12');
    expect(within(region).getByRole('button', { name: 'Add' })).toBeInTheDocument();
    expect(within(region).getByText('Rows')).toBeVisible();
  });

  it('folds under its title when collapsible, and keeps the heading', () => {
    const changed = vi.fn();
    render(
      <Section title="Endgame" collapsible defaultOpen={false} onOpenChange={changed} level={3}>
        <p>Abyss</p>
      </Section>,
    );
    const toggle = screen.getByRole('button', { name: 'Endgame' });
    expect(screen.getByRole('heading', { level: 3 })).toContainElement(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    expect(screen.getByText('Abyss')).not.toBeVisible();
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('Abyss')).toBeVisible();
    expect(changed).toHaveBeenCalledWith(true);
  });

  it('follows its owner when controlled', () => {
    const changed = vi.fn();
    render(
      <Section title="Pulls" collapsible open={false} onOpenChange={changed}>
        <p>Banners</p>
      </Section>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Pulls' }));
    expect(changed).toHaveBeenCalledWith(true);
    expect(screen.getByText('Banners')).not.toBeVisible();
  });
});

describe('Toast', () => {
  it('says its status and leaves on its own', () => {
    vi.useFakeTimers();
    const dismiss = vi.fn();
    render(
      <Toast open duration={4000} onDismiss={dismiss}>
        Act II reopened
      </Toast>,
    );
    expect(screen.getByRole('status')).toHaveTextContent('Act II reopened');
    act(() => vi.advanceTimersByTime(3999));
    expect(dismiss).not.toHaveBeenCalled();
    act(() => vi.advanceTimersByTime(1));
    expect(dismiss).toHaveBeenCalledOnce();
  });

  it('holds while pointed at or focused', () => {
    vi.useFakeTimers();
    const dismiss = vi.fn();
    render(
      <Toast open duration={1000} onDismiss={dismiss} action={{ label: 'Undo', run: vi.fn() }}>
        7 kept done
      </Toast>,
    );
    const toast = screen.getByRole('status');
    fireEvent.mouseEnter(toast);
    act(() => vi.advanceTimersByTime(5000));
    expect(dismiss).not.toHaveBeenCalled();
    fireEvent.mouseLeave(toast);
    act(() => vi.advanceTimersByTime(1000));
    expect(dismiss).toHaveBeenCalledOnce();
  });

  it('runs its action, then leaves', () => {
    const undo = vi.fn();
    const dismiss = vi.fn();
    render(
      <Toast open onDismiss={dismiss} action={{ label: 'Undo', run: undo }}>
        Marked done
      </Toast>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Undo' }));
    expect(undo).toHaveBeenCalledOnce();
    expect(dismiss).toHaveBeenCalledOnce();
  });

  it('is an alert when something failed, and absent when closed', () => {
    const { rerender } = render(
      <Toast open tone="error" onDismiss={vi.fn()}>
        Could not save
      </Toast>,
    );
    expect(screen.getByRole('alert')).toHaveAttribute('data-tone', 'error');
    rerender(
      <Toast open={false} onDismiss={vi.fn()}>
        Gone
      </Toast>,
    );
    expect(screen.queryByText('Gone')).not.toBeInTheDocument();
  });
});

describe('Meter', () => {
  it('renders an accessible meter with clamped progress and decorative fallback', () => {
    const { container, rerender } = render(<Meter value={250} max={200} color="#44aaee" label="Original Resin" />);
    const meter = screen.getByRole('meter', { name: 'Original Resin' });
    expect(meter).toHaveAttribute('aria-valuemin', '0');
    expect(meter).toHaveAttribute('aria-valuemax', '200');
    expect(meter).toHaveAttribute('aria-valuenow', '200');
    expect(meter).toHaveAttribute('data-full', 'true');
    expect((meter.firstChild as HTMLElement).style.transform).toBe('translateX(0%)');

    rerender(<Meter value={100} max={200} color="#44aaee" variant="ring" label="Resin ring" valueText="100/200" />);
    const ring = screen.getByRole('meter', { name: 'Resin ring' });
    expect(ring).toHaveAttribute('aria-valuetext', '100/200');

    rerender(<Meter value={0.5} color="#44aaee" />);
    expect(container.querySelector('.meter')).toHaveAttribute('aria-hidden', 'true');
  });
});

describe('Popover', () => {
  it('opens from its trigger, closes on Escape restoring focus, and closes on outside pointerdown', () => {
    render(
      <div>
        <Popover
          label="Quest derivation"
          trigger={(props) => (
            <button type="button" {...props}>
              Why done?
            </button>
          )}
        >
          <p>Done via Act V</p>
        </Popover>
        <button type="button">Outside</button>
      </div>,
    );
    const trigger = screen.getByRole('button', { name: 'Why done?' });
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    fireEvent.click(trigger);
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByRole('dialog', { name: 'Quest derivation' })).toHaveTextContent('Done via Act V');

    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(trigger).toHaveFocus();

    fireEvent.click(trigger);
    expect(screen.getByRole('dialog', { name: 'Quest derivation' })).toBeInTheDocument();
    fireEvent.pointerDown(screen.getByRole('button', { name: 'Outside' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});

describe('SwatchGrid', () => {
  it('renders single-choice swatches and dot items with Pro lock passthrough', () => {
    const onChange = vi.fn();
    const { rerender } = render(
      <SwatchGrid
        label="Appearance choices"
        value="classic"
        onChange={onChange}
        options={[
          { id: 'classic', label: 'Classic', blurb: 'Hairlines', preview: <span /> },
          {
            id: 'neon',
            label: 'Neon',
            preview: <span />,
            badge: <span>Pro</span>,
            itemProps: { 'data-locked': 'true', 'aria-disabled': true },
          },
        ]}
      />,
    );
    const group = screen.getByRole('radiogroup', { name: 'Appearance choices' });
    expect(group).toHaveAttribute('data-variant', 'cards');
    const neon = screen.getByRole('radio', { name: /Neon/ });
    expect(neon).toHaveAttribute('data-locked', 'true');
    fireEvent.click(neon);
    expect(onChange).toHaveBeenCalledWith('neon');

    rerender(
      <SwatchGrid
        label="Accent"
        variant="dots"
        value="blue"
        onChange={onChange}
        options={[
          { id: 'blue', ariaLabel: 'Blue', preview: <span /> },
          { id: 'rose', ariaLabel: 'Rose', preview: <span /> },
        ]}
      />,
    );
    expect(screen.getByRole('radiogroup', { name: 'Accent' })).toHaveAttribute('data-variant', 'dots');
    fireEvent.click(screen.getByRole('radio', { name: 'Rose' }));
    expect(onChange).toHaveBeenCalledWith('rose');
  });
});
