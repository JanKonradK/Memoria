import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react';
import {
  catalogRegions,
  catalogSeries,
  catalogVersions,
  planCatchUpBeforeVersion,
  planCatchUpByGroup,
  planRequiresClosure,
  type AppAction,
  type CatalogQuest,
  type Game,
  type GameTree,
  type TreeNode,
} from '@memoria/shared';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { useMediaQuery } from '../../hooks';
import { Btn, SearchInput, Select, TextInput } from '../ui';
import { CheckIcon, Popover } from '../primitives';
import { dispatchBulk, markTrackState, moveCustom } from './actions';
import { plural } from './model';

function ActionPopover(props: {
  label: string;
  triggerLabel: ReactNode;
  triggerClassName?: string;
  align?: 'start' | 'end';
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  children: (close: () => void) => ReactNode;
}) {
  const [ownOpen, setOwnOpen] = useState(false);
  const open = props.open ?? ownOpen;
  const setOpen = props.onOpenChange ?? setOwnOpen;
  return (
    <Popover
      label={props.label}
      open={open}
      onOpenChange={setOpen}
      align={props.align}
      trigger={(tProps) => (
        <Btn size="sm" className={props.triggerClassName} {...tProps}>
          {props.triggerLabel}
        </Btn>
      )}
    >
      {props.children(() => setOpen(false))}
    </Popover>
  );
}

/** Keep a Popover open while a Select listbox inside `panel` is open. */
function useSelectInPopover(setOpen: (open: boolean) => void) {
  const [panel, setPanel] = useState<HTMLDivElement | null>(null);
  const escaping = useRef(false);
  useEffect(() => {
    if (!panel) return;
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== 'Escape' || !panel.querySelector('[aria-expanded="true"]')) return;
      escaping.current = true;
      window.setTimeout(() => {
        escaping.current = false;
      });
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [panel]);
  const onOpenChange = (next: boolean) => {
    if (!next && (escaping.current || panel?.querySelector('[aria-expanded="true"]'))) return;
    setOpen(next);
  };
  return { panelRef: setPanel, onOpenChange };
}

const renderOptions = (items: readonly string[], prefix = '') =>
  items.map((name) => (
    <option key={name} value={`${prefix}${name}`}>
      {name}
    </option>
  ));

function CatchUpStep(props: {
  id: string;
  label: string;
  value: string;
  onChange: (value: string) => void;
  count: number;
  onMark: () => void;
  children: ReactNode;
}) {
  return (
    <div className="backlog-catchup-step" role="group" aria-labelledby={props.id}>
      <label id={props.id} htmlFor={`${props.id}-select`} className="backlog-catchup-label">
        {props.label}
      </label>
      <div className="backlog-add">
        <Select
          id={`${props.id}-select`}
          aria-labelledby={props.id}
          className="backlog-select"
          value={props.value}
          onChange={(e) => props.onChange(e.target.value)}
        >
          {props.children}
        </Select>
        <span className="backlog-catchup-count numeral" aria-live="polite">
          {plural(props.count, 'unfinished quest', 'unfinished quests')}
        </span>
      </div>
      <Btn size="sm" kind="primary" disabled={!props.count} onClick={props.onMark}>
        Mark {plural(props.count, 'quest', 'quests')}
      </Btn>
    </div>
  );
}

export function CatchUp({ game, catalog }: { game: Game; catalog: readonly CatalogQuest[] }) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const { panelRef, onOpenChange } = useSelectInPopover(setOpen);
  const questMarks = useApp((store) => store.state.questMarks);
  const versions = useMemo(() => catalogVersions(catalog), [catalog]);
  const series = useMemo(() => catalogSeries(catalog), [catalog]);
  const regions = useMemo(() => catalogRegions(catalog), [catalog]);
  const [version, setVersion] = useState(() => versions.at(-1) ?? '');
  const [group, setGroup] = useState(() =>
    series[0] ? `series:${series[0]}` : regions[0] ? `region:${regions[0]}` : '',
  );
  const filter = group.startsWith('series:')
    ? { series: group.slice(7) }
    : group.startsWith('region:')
      ? { region: group.slice(7) }
      : {};
  const before = open && version ? planCatchUpBeforeVersion(catalog, questMarks, game.id, version) : null;
  const byGroup = open ? planCatchUpByGroup(catalog, questMarks, game.id, filter) : null;
  const mark = (plan: { quests: unknown[]; action: AppAction | null } | null) => {
    if (!plan?.action) return;
    dispatchBulk(plan.action, `Marked ${plural(plan.quests.length, 'quest', 'quests')} done`);
    setOpen(false);
  };
  return (
    <ActionPopover
      label={`Catch up ${game.name}`}
      triggerLabel="Catch up…"
      align="end"
      open={open}
      onOpenChange={onOpenChange}
    >
      {() => (
        <div ref={panelRef} className="backlog-catchup">
          {versions.length > 0 && (
            <CatchUpStep
              id={`${id}-version`}
              label="Everything before version"
              value={version}
              onChange={setVersion}
              count={before?.quests.length ?? 0}
              onMark={() => mark(before)}
            >
              {renderOptions(versions)}
            </CatchUpStep>
          )}
          {(series.length > 0 || regions.length > 0) && (
            <CatchUpStep
              id={`${id}-group`}
              label="By series or region"
              value={group}
              onChange={setGroup}
              count={byGroup?.quests.length ?? 0}
              onMark={() => mark(byGroup)}
            >
              {series.length > 0 && <optgroup label="Series">{renderOptions(series, 'series:')}</optgroup>}
              {regions.length > 0 && <optgroup label="Region">{renderOptions(regions, 'region:')}</optgroup>}
            </CatchUpStep>
          )}
        </div>
      )}
    </ActionPopover>
  );
}

export function StoryStartCard({ game, catalog }: { game: Game; catalog: readonly CatalogQuest[] }) {
  const id = useId();
  const phone = useMediaQuery('(max-width: 767px)');
  const acts = useMemo(() => catalog.filter((q) => q.kind === 'main'), [catalog]);
  const [picked, setPicked] = useState(() => acts[0]?.id ?? '');
  if (phone) return null;
  const markUpTo = () => {
    if (!picked) return;
    const plan = planRequiresClosure(catalog, useApp.getState().state.questMarks, game.id, picked, {
      includeSelf: true,
    });
    dispatchBulk(plan.action, `Marked ${plural(plan.missing.length, 'act', 'acts')} done`);
  };
  return (
    <section className="backlog-start" aria-labelledby={`${id}-title`} data-story-start={game.id}>
      <p id={`${id}-title`} className="backlog-start-title">
        Where are you in {game.name}?
      </p>
      {acts.length > 0 && (
        <div className="backlog-add backlog-start-pick">
          <label id={`${id}-act-label`} htmlFor={`${id}-act`} className="backlog-catchup-label">
            Last finished act
          </label>
          <Select
            id={`${id}-act`}
            aria-labelledby={`${id}-act-label`}
            className="backlog-select"
            value={picked}
            onChange={(e) => setPicked(e.target.value)}
          >
            {acts.map((q) => (
              <option key={q.id} value={q.id}>
                {q.series && q.series !== q.title ? `${q.series} · ${q.title}` : q.title}
              </option>
            ))}
          </Select>
          <Btn size="sm" kind="primary" disabled={!picked} onClick={markUpTo}>
            Mark up to here
          </Btn>
        </div>
      )}
      <div className="backlog-peek-actions">
        <Btn size="sm" onClick={() => useUI.getState().openSettings('data')}>
          Import achievements
        </Btn>
        <Btn size="sm" onClick={() => useUI.getState().dismissStoryCatchUp(game.id)}>
          Skip
        </Btn>
      </div>
    </section>
  );
}

export function DerivedVia(props: { gameId?: string; node: TreeNode; via: TreeNode; onJump?: (ref: string) => void }) {
  const { gameId, node, via, onJump } = props;
  return (
    <ActionPopover
      label={`Done via ${via.title}`}
      triggerClassName="backlog-via"
      triggerLabel={
        <>
          <span className="ws-tree-derived" aria-hidden>
            <CheckIcon />
          </span>
          Done via {via.title}
        </>
      }
    >
      {(close) => (
        <div className="backlog-add backlog-add-column">
          <Btn
            size="sm"
            onClick={() => {
              close();
              onJump?.(via.ref);
            }}
          >
            Open {via.title}
          </Btn>
          <Btn
            size="sm"
            onClick={() => {
              close();
              if (gameId) markTrackState(gameId, node.ref, node.title, 'partial');
            }}
          >
            Mark partial
          </Btn>
          <Btn
            size="sm"
            onClick={() => {
              close();
              if (gameId) markTrackState(gameId, node.ref, node.title, 'skipped');
            }}
          >
            Skip
          </Btn>
        </div>
      )}
    </ActionPopover>
  );
}

export function QuickAdd(props: {
  label: string;
  buttonLabel: string;
  placeholder: string;
  onAdd: (title: string) => void;
}) {
  const [title, setTitle] = useState('');
  return (
    <ActionPopover label={props.label} triggerLabel={props.buttonLabel} align="end">
      {(close) => (
        <form
          className="backlog-add"
          onSubmit={(e) => {
            e.preventDefault();
            const text = title.trim();
            if (!text) return;
            props.onAdd(text);
            setTitle('');
            close();
          }}
        >
          <TextInput
            autoFocus
            className="backlog-add-input"
            aria-label={props.placeholder}
            placeholder={props.placeholder}
            value={title}
            maxLength={200}
            onChange={(e) => setTitle(e.target.value)}
          />
          <Btn size="sm" kind="primary" type="submit" disabled={!title.trim()}>
            Add
          </Btn>
        </form>
      )}
    </ActionPopover>
  );
}

export function MoveUnder({ tree, node }: { tree: GameTree; node: TreeNode }) {
  const [query, setQuery] = useState('');
  const needle = query.trim().toLowerCase();
  const options = useMemo(() => {
    if (!needle) return [];
    const inside = new Set<string>();
    const mark = (item: TreeNode) => {
      inside.add(item.ref);
      item.children.forEach(mark);
    };
    mark(node);
    return [...tree.nodesByRef.values()]
      .filter(
        (item) =>
          item.kind !== 'lane' &&
          item.kind !== 'part' &&
          !inside.has(item.ref) &&
          item.title.toLowerCase().includes(needle),
      )
      .slice(0, 8);
  }, [needle, node, tree]);
  return (
    <ActionPopover label={`Move ${node.title} under`} triggerLabel="Move under…">
      {(close) => (
        <div className="backlog-add backlog-add-column">
          <SearchInput
            autoFocus
            containerClassName="backlog-add-input"
            aria-label="Find a parent"
            placeholder="Find a parent"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          {options.length > 0 && (
            <ul className="backlog-add-options" aria-label="Parents">
              {options.map((item) => (
                <li key={item.ref}>
                  <Btn
                    kind="quiet"
                    size="sm"
                    className="backlog-add-option"
                    onClick={() => {
                      moveCustom([node.ref], item, `Moved under ${item.title}`);
                      close();
                    }}
                  >
                    {item.title}
                  </Btn>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </ActionPopover>
  );
}
