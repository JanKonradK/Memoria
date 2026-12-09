import { lazy, Suspense, useEffect, useRef, useState } from 'react';
import { useApp } from '../../store';
import { Sheet } from '../Sheet';
import { Segmented } from '../ui';

export type DrawerSection = 'resources' | 'pulls' | 'codes';

export const DRAWER_SECTIONS: ReadonlyArray<{ value: DrawerSection; label: string }> = [
  { value: 'resources', label: 'Resources' },
  { value: 'pulls', label: 'Pulls' },
  { value: 'codes', label: 'Codes & news' },
];

// Each part loads when it is first opened, so the drawer costs nothing until then.
const DrawerResources = lazy(() => import('./DrawerResources').then((module) => ({ default: module.DrawerResources })));
const GamePulls = lazy(() => import('../game-tabs/GamePulls').then((module) => ({ default: module.GamePulls })));
const GameCodes = lazy(() => import('../GameCodes').then((module) => ({ default: module.GameCodes })));
const GameNews = lazy(() => import('../game-tabs/GameNews').then((module) => ({ default: module.GameNews })));

/**
 * Everything about one game that is not a step: its resources, its pulls,
 * its codes and news. A side panel on a wide screen, a sheet on a phone.
 */
export function GameDrawer({
  gameId,
  open,
  onClose,
  now,
  section: chosen,
  onSectionChange,
}: {
  gameId: string | null;
  open: boolean;
  onClose: () => void;
  now: number;
  /** Controlled part; leave out to let the drawer keep its own. */
  section?: DrawerSection;
  onSectionChange?: (section: DrawerSection) => void;
}) {
  const game = useApp((store) =>
    gameId ? store.state.games.find((item) => item.id === gameId && !item.deleted) : undefined,
  );
  const [ownSection, setOwnSection] = useState<DrawerSection>('resources');
  const section = chosen ?? ownSection;
  const choose = (next: DrawerSection) => {
    if (chosen === undefined) setOwnSection(next);
    onSectionChange?.(next);
  };
  if (!game) return null;
  return (
    <Sheet open={open} onClose={onClose} title={game.name} wide>
      <div className="ws-drawer-tabs">
        <Segmented ariaLabel={`${game.name} drawer`} options={[...DRAWER_SECTIONS]} value={section} onChange={choose} />
      </div>
      {/* Holds the panel's room while a part's chunk loads, so the sheet does not jump shut and open again. */}
      <Suspense fallback={<div className="min-h-48" aria-busy="true" />}>
        <div key={section} className="ws-drawer-panel" data-drawer-section={section}>
          {section === 'resources' && <DrawerResources game={game} now={now} />}
          {section === 'pulls' && <GamePulls game={game} />}
          {section === 'codes' && (
            <>
              <GameCodes game={game} now={now} />
              <GameNews game={game} now={now} />
            </>
          )}
        </div>
      </Suspense>
    </Sheet>
  );
}

const typing = (target: EventTarget | null) =>
  target instanceof HTMLElement &&
  (target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName) || target.closest('[role="textbox"]'));

/**
 * `G` opens the drawer of the game in scope. Never while typing, with a
 * modifier, on a repeat, or over an open dialog.
 */
export function useDrawerShortcut(onOpen: () => void, enabled = true): void {
  const latest = useRef(onOpen);
  useEffect(() => {
    latest.current = onOpen;
  });
  useEffect(() => {
    if (!enabled) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() !== 'g' || event.repeat || event.defaultPrevented) return;
      if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      if (typing(event.target)) return;
      if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      event.preventDefault();
      latest.current();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [enabled]);
}
