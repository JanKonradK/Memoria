import { act, fireEvent, render as renderPlain, screen } from '@testing-library/react';
import type { ReactElement } from 'react';
import { emptyHistory, emptyState, type EnergyProjection, type Resource } from '@memoria/shared';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ENERGY_KEYS_HINT, EnergyRow, ValueStepper } from '../src/components/EnergyRow';
import { TooltipProvider } from '../src/components/ui';
import { useApp } from '../src/store';
import { useUI } from '../src/ui-store';

const now = new Date('2026-07-19T12:00:00Z').getTime();

const resource: Resource = {
  id: 'trailblaze',
  gameId: 'hsr',
  name: 'Trailblaze Power',
  cap: 300,
  regenMinutes: 6,
  reserveCap: 2400,
  reserveLabel: 'Reserve TB Power',
  kind: 'regen',
  sort: 0,
  updatedAt: 1,
};

const projection: EnergyProjection = {
  value: 300,
  precise: 300,
  isFull: true,
  fullAt: null,
  msToFull: 0,
  overflow: 0,
  hasSnapshot: true,
  reserve: 320,
  reserveFullAt: now + (2400 - 320) * 12 * 60_000,
};

function projectionAt(value: number): EnergyProjection {
  return {
    ...projection,
    value,
    precise: value,
    isFull: value >= resource.cap,
    msToFull: value >= resource.cap ? 0 : null,
  };
}

/**
 * Radix tooltips need their provider, which the app mounts once at the root in
 * main.tsx. matchMedia below reports a mouse, so the value field's tip is live.
 */
const render = (element: ReactElement) => renderPlain(element, { wrapper: TooltipProvider });

function renderRow({
  proj = projection,
  reserve = 320,
  onCommit = vi.fn(),
}: {
  proj?: EnergyProjection;
  reserve?: number;
  onCommit?: (value: number, reserve?: number) => void;
} = {}) {
  return render(
    <EnergyRow
      res={resource}
      color="#f2a7c8"
      reserveColor="#74d8e6"
      proj={proj}
      reserve={reserve}
      now={now}
      localTz="Pacific/Kiritimati"
      onCommit={onCommit}
    />,
  );
}

/**
 * The reserve is opt-in — nothing on this row opens it but a click. Most cases
 * below are about the editor inside it, so they open it first.
 */
/** Reserves always show now; kept so each test still says it reads the reserve. */
function openReserve() {}

beforeEach(() => {
  vi.stubGlobal(
    'matchMedia',
    vi.fn().mockReturnValue({
      matches: true,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    }),
  );
  useUI.setState({ reserveOpen: {} });
});

describe('EnergyRow reserve controls', () => {
  it('always shows the reserve, even when the main resource is full', () => {
    // Backups and reserves are part of the reading, so they are never folded away.
    renderRow();

    expect(screen.getByRole('textbox', { name: 'Reserve TB Power for Trailblaze Power' })).toBeInTheDocument();
    expect(screen.getByLabelText('Reserve TB Power for Trailblaze Power').closest('[inert]')).toBeNull();
    expect(screen.queryByRole('button', { name: /Reserve TB Power \d+\/2400/ })).not.toBeInTheDocument();
  });

  it('shows the reserve projection', () => {
    renderRow();
    openReserve();

    expect(screen.getByRole('textbox', { name: 'Reserve TB Power for Trailblaze Power' })).toBeInTheDocument();
    expect(screen.getByText(/\+1 \/ 12m · full/)).toBeInTheDocument();
    expect(screen.queryByText(/charging/i)).not.toBeInTheDocument();
  });

  it('uses the projected reserve deadline instead of restarting from the whole-point reading', () => {
    renderRow({ proj: { ...projection, reserveFullAt: now + 35 * 60_000 } });
    openReserve();

    expect(screen.getByText(/\+1 \/ 12m · full (\w{3} )?02:35$/)).toBeInTheDocument();
  });

  it('does not mark a full weekly refill as wasted regeneration', () => {
    render(
      <EnergyRow
        res={{ ...resource, kind: 'weekly', reserveCap: 0 }}
        color="#f2a7c8"
        proj={{ ...projection, weeklyResetAt: now + 86_400_000 }}
        now={now}
        localTz="UTC"
        onCommit={vi.fn()}
      />,
    );

    expect(screen.getByText(/^refills /)).toHaveClass('text-fg-soft');
    expect(screen.getByText(/^refills /)).not.toHaveClass('text-danger-fg');
  });

  it('reads out its own resource verdict above the reserve, not below it', () => {
    // "full Sat 10:10" belongs to Trailblaze Power. Printed after the reserve
    // block it read as the reserve's own line, directly under "fills while
    // Trailblaze Power is capped".
    renderRow();
    openReserve();

    const verdict = screen.getByText('Full', { selector: 'span' });
    const summary = screen.getByText('Reserve TB Power', { selector: '[data-reserve] .energy-bank-name' });
    // DOCUMENT_POSITION_FOLLOWING: the summary comes after the verdict.
    expect(verdict.compareDocumentPosition(summary) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('commits an edited reserve value on blur', () => {
    const onCommit = vi.fn();
    renderRow({ onCommit });
    openReserve();

    const input = screen.getByRole('textbox', { name: 'Reserve TB Power for Trailblaze Power' });
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: '400' } });
    fireEvent.blur(input);

    expect(onCommit).toHaveBeenCalledWith(300, 400);
  });

  it('focuses the main input when its cap text is pressed', () => {
    renderRow();

    fireEvent.mouseDown(screen.getByText('/ 300'));

    expect(screen.getByRole('textbox', { name: 'Trailblaze Power current value' })).toHaveFocus();
  });

  it('increments reserve from its step button', () => {
    const onCommit = vi.fn();
    renderRow({ onCommit });
    openReserve();
    const reserveIncrement = screen.getByRole('button', { name: /^Increase Reserve TB Power by / });

    fireEvent.click(reserveIncrement);

    // A large reserve moves by 10.
    expect(onCommit).toHaveBeenCalledWith(300, 330);
  });

  it('steps via keyboard activation of the step button', () => {
    const onCommit = vi.fn();
    renderRow({ onCommit });
    openReserve();

    // Keyboard activation surfaces as a click with detail 0.
    fireEvent.click(screen.getByRole('button', { name: /^Decrease Reserve TB Power by / }), { detail: 0 });

    expect(onCommit).toHaveBeenCalledWith(300, 310);
  });

  it('does not commit when focus passes through without an edit', () => {
    const onCommit = vi.fn();
    renderRow({ onCommit });
    openReserve();

    const main = screen.getByRole('textbox', { name: 'Trailblaze Power current value' });
    fireEvent.focus(main);
    fireEvent.blur(main);

    const reserveInput = screen.getByRole('textbox', { name: 'Reserve TB Power for Trailblaze Power' });
    fireEvent.focus(reserveInput);
    fireEvent.blur(reserveInput);

    expect(onCommit).not.toHaveBeenCalled();
  });

  it('cancels an edited reserve value with Escape', () => {
    const onCommit = vi.fn();
    renderRow({ onCommit });
    openReserve();

    const input = screen.getByRole('textbox', { name: 'Reserve TB Power for Trailblaze Power' });
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: '400' } });
    fireEvent.keyDown(input, { key: 'Escape' });
    fireEvent.blur(input);

    expect(onCommit).not.toHaveBeenCalled();
    expect(input).toHaveValue('320');
  });

  it('cancels an edited main value with Escape', () => {
    const onCommit = vi.fn();
    renderRow({ onCommit });

    const input = screen.getByRole('textbox', { name: 'Trailblaze Power current value' });
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: '100' } });
    fireEvent.keyDown(input, { key: 'Escape' });
    fireEvent.blur(input);

    expect(onCommit).not.toHaveBeenCalled();
    expect(input).toHaveValue('300');
  });
});

describe('EnergyRow keyboard shortcuts', () => {
  it.each([
    ['a', -10],
    ['A', -10],
    ['s', -1],
    ['S', -1],
    ['d', 1],
    ['D', 1],
    ['f', 10],
    ['F', 10],
  ])('applies the %s shortcut as a delta of %i', (key, delta) => {
    const onCommit = vi.fn();
    renderRow({ proj: projectionAt(100), onCommit });
    const input = screen.getByRole('textbox', { name: 'Trailblaze Power current value' });

    fireEvent.focus(input);
    fireEvent.keyDown(input, { key });

    expect(onCommit).toHaveBeenCalledWith(100 + delta, 320);
  });

  it('prevents a shortcut character from being inserted', () => {
    const onCommit = vi.fn();
    renderRow({ proj: projectionAt(100), onCommit });
    const input = screen.getByRole('textbox', { name: 'Trailblaze Power current value' });

    fireEvent.focus(input);
    const wasNotCancelled = fireEvent.keyDown(input, { key: 'f' });

    expect(wasNotCancelled).toBe(false);
    expect(input).toHaveValue('100');
    expect(onCommit).toHaveBeenCalledWith(110, 320);
  });

  it.each([
    [5, 'a', 0],
    [295, 'f', 300],
  ])('clamps a shortcut step from %i with %s to %i', (value, key, expected) => {
    const onCommit = vi.fn();
    renderRow({ proj: projectionAt(value), onCommit });
    const input = screen.getByRole('textbox', { name: 'Trailblaze Power current value' });

    fireEvent.focus(input);
    fireEvent.keyDown(input, { key });

    expect(onCommit).toHaveBeenCalledWith(expected, 320);
  });

  it.each(['ctrlKey', 'altKey', 'metaKey'] as const)('ignores %s-modified step shortcuts', (modifier) => {
    const onCommit = vi.fn();
    renderRow({ proj: projectionAt(100), onCommit });
    const input = screen.getByRole('textbox', { name: 'Trailblaze Power current value' });

    fireEvent.focus(input);
    const wasNotCancelled = fireEvent.keyDown(input, { key: 'f', [modifier]: true });

    expect(wasNotCancelled).toBe(true);
    expect(onCommit).not.toHaveBeenCalled();
  });

  it('commits a typed draft and blurs on Enter', () => {
    const onCommit = vi.fn();
    renderRow({ proj: projectionAt(100), onCommit });
    const input = screen.getByRole('textbox', { name: 'Trailblaze Power current value' });

    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: '123' } });
    fireEvent.keyDown(input, { key: 'Enter' });

    expect(onCommit).toHaveBeenCalledOnce();
    expect(onCommit).toHaveBeenCalledWith(123, 320);
    expect(input).not.toHaveFocus();
  });

  it('uses a typed draft as the base for a shortcut step', () => {
    const onCommit = vi.fn();
    renderRow({ proj: projectionAt(100), onCommit });
    const input = screen.getByRole('textbox', { name: 'Trailblaze Power current value' });

    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: '120' } });
    fireEvent.keyDown(input, { key: 'f' });

    expect(onCommit).toHaveBeenCalledWith(130, 320);
  });

  it('handles each browser auto-repeat event exactly once', () => {
    const onCommit = vi.fn();
    renderRow({ proj: projectionAt(100), onCommit });
    const input = screen.getByRole('textbox', { name: 'Trailblaze Power current value' });

    fireEvent.focus(input);
    fireEvent.keyDown(input, { key: 'f', repeat: true });

    expect(onCommit).toHaveBeenCalledOnce();
    expect(onCommit).toHaveBeenCalledWith(110, 320);
  });

  it('applies the same shortcuts to the reserve editor', () => {
    const onCommit = vi.fn();
    renderRow({ onCommit });
    openReserve();
    const input = screen.getByRole('textbox', { name: 'Reserve TB Power for Trailblaze Power' });

    expect(input).toHaveAttribute('aria-keyshortcuts', 'a s d f Enter Escape');
    fireEvent.focus(input);
    fireEvent.keyDown(input, { key: 'a' });

    expect(onCommit).toHaveBeenCalledWith(300, 310);
  });

  it('exposes the shortcuts on the main editor', () => {
    renderRow();

    expect(screen.getByRole('textbox', { name: 'Trailblaze Power current value' })).toHaveAttribute(
      'aria-keyshortcuts',
      'a s d f Enter Escape',
    );
  });
});

describe('EnergyRow crafted bank', () => {
  const resin: Resource = {
    id: 'resin',
    gameId: 'genshin',
    name: 'Original Resin',
    cap: 200,
    regenMinutes: 8,
    reserveCap: 0,
    kind: 'regen',
    sort: 0,
    updatedAt: 1,
  };
  const condensed: Resource = {
    ...resin,
    id: 'condensed',
    name: 'Condensed Resin',
    cap: 5,
    regenMinutes: 0,
    kind: 'counter',
  };

  function renderPair(value: number | null, onCounter = vi.fn()) {
    render(
      <EnergyRow
        res={resin}
        color="#f2c879"
        proj={{ ...projection, value: 137, precise: 137, isFull: false, reserve: null, reserveFullAt: null }}
        now={now}
        localTz="UTC"
        onCommit={vi.fn()}
        counter={{ res: condensed, value, onCommit: onCounter }}
      />,
    );
    return onCounter;
  }

  it('shows the counter as the bar’s second row', () => {
    renderPair(3);
    const field = screen.getByRole('textbox', { name: 'Condensed Resin for Original Resin' });
    expect(field).toHaveValue('3');
  });

  it('steps and commits the counter, never the bar', () => {
    const onCounter = renderPair(3);
    fireEvent.click(screen.getByRole('button', { name: /Increase Condensed Resin/ }));
    expect(onCounter).toHaveBeenCalledWith(4);
  });

  it('says Max once the counter is full', () => {
    renderPair(5);
    expect(screen.getByText('Max')).toBeInTheDocument();
  });
});

describe('EnergyRow quick readings and hints', () => {
  beforeEach(() => {
    useUI.setState({ undoNotice: null });
    useApp.setState({
      state: { ...emptyState(), resources: [resource] },
      history: emptyHistory('test-device'),
      loaded: true,
    });
  });

  it('names the A/S/D/F keys on the value field', async () => {
    renderRow();
    const field = screen.getByRole('textbox', { name: 'Trailblaze Power current value' });
    expect(field).toHaveAttribute('aria-description', 'Type a value, or use A (−10), S (−1), D (+1), F (+10)');
    // A keyboard user reaching the field sees the same hint a mouse user hovers for.
    act(() => field.focus());
    expect(await screen.findByRole('tooltip')).toHaveTextContent(ENERGY_KEYS_HINT);
  });

  it('shows Spent all and Full as plain buttons, and offers Undo for each', () => {
    const onCommit = vi.fn((value: number) => useApp.getState().setEnergy(resource.id, value));
    renderRow({ proj: projectionAt(100), onCommit });

    fireEvent.click(screen.getByRole('button', { name: 'Spent all Trailblaze Power' }));
    expect(onCommit).toHaveBeenLastCalledWith(0, 320);
    expect(useUI.getState().undoNotice?.text).toBe('Trailblaze Power set to 0');

    fireEvent.click(screen.getByRole('button', { name: 'Trailblaze Power full' }));
    expect(onCommit).toHaveBeenLastCalledWith(300, 320);
    expect(useUI.getState().undoNotice?.text).toBe('Trailblaze Power set to full');

    const latest = () =>
      useApp
        .getState()
        .state.snapshots.filter((snap) => snap.resourceId === resource.id && !snap.deleted)
        .at(-1);
    expect(latest()?.value).toBe(300);
    useUI.getState().undoNotice!.undo();
    expect(latest()?.value).toBe(0);
  });

  it('keeps Full in place but hidden once full, handing its focus to Spent all', () => {
    const onCommit = vi.fn((value: number) => useApp.getState().setEnergy(resource.id, value));
    const { rerender } = render(
      <EnergyRow
        res={resource}
        color="#f2a7c8"
        proj={projectionAt(100)}
        reserve={320}
        now={now}
        localTz="UTC"
        onCommit={onCommit}
      />,
    );
    const full = screen.getByRole('button', { name: 'Trailblaze Power full' });
    act(() => full.focus());
    fireEvent.click(full);
    expect(onCommit).toHaveBeenLastCalledWith(300, 320);
    expect(screen.getByRole('button', { name: 'Spent all Trailblaze Power' })).toHaveFocus();

    rerender(
      <EnergyRow
        res={resource}
        color="#f2a7c8"
        proj={projectionAt(300)}
        reserve={320}
        now={now}
        localTz="UTC"
        onCommit={onCommit}
      />,
    );
    expect(screen.queryByRole('button', { name: 'Trailblaze Power full' })).toBeNull();
    // Still in the line, so nothing beside it moves.
    expect(full).toBeInTheDocument();
    expect(full).toHaveAttribute('aria-hidden', 'true');
    expect(full).toHaveAttribute('tabindex', '-1');
  });

  it('offers no Undo when a quick reading changed nothing', () => {
    renderRow({ proj: projectionAt(100), onCommit: vi.fn() });
    fireEvent.click(screen.getByRole('button', { name: 'Spent all Trailblaze Power' }));
    expect(useUI.getState().undoNotice).toBeNull();
  });
});

describe('ValueStepper Enter in a list', () => {
  function Stepper({ onCommit, onCommitNext }: { onCommit: () => void; onCommitNext?: (reverse: boolean) => void }) {
    return (
      <ValueStepper
        value="50"
        cap={100}
        color="#fff"
        label="Energy"
        ariaLabel="Energy value"
        valueClassName=""
        onStep={vi.fn()}
        onBeginEdit={vi.fn()}
        onDraft={vi.fn()}
        onEndEdit={vi.fn()}
        onCommit={onCommit}
        onCommitNext={onCommitNext}
        onCancel={vi.fn()}
      />
    );
  }

  it('commits and hands focus on instead of dropping it', () => {
    const onCommit = vi.fn();
    const onCommitNext = vi.fn();
    render(<Stepper onCommit={onCommit} onCommitNext={onCommitNext} />);
    const input = screen.getByRole('textbox', { name: 'Energy value' });
    input.focus();
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(onCommit).toHaveBeenCalledOnce();
    expect(onCommitNext).toHaveBeenLastCalledWith(false);
    expect(input).toHaveFocus();
    fireEvent.keyDown(input, { key: 'Enter', shiftKey: true });
    expect(onCommitNext).toHaveBeenLastCalledWith(true);
  });

  it('still commits and blurs without a next field', () => {
    const onCommit = vi.fn();
    render(<Stepper onCommit={onCommit} />);
    const input = screen.getByRole('textbox', { name: 'Energy value' });
    input.focus();
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(onCommit).toHaveBeenCalledOnce();
    expect(input).not.toHaveFocus();
  });
});
