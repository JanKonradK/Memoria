import { useState, type RefObject } from 'react';
import { useUI } from '../../ui-store';
import { Btn, SearchInput, Segmented, Select } from '../ui';
import { Toolbar } from '../primitives';
import { Sheet } from '../Sheet';
import { plural, type LaneFilter, type TreeAchMode } from './model';

export interface ClosureOffer {
  gameId: string;
  questId: string;
  title: string;
  missing: { id: string; title: string; version: string | null }[];
}

export function BacklogFilters({
  phone,
  hasGenshin,
  searchRef,
  query,
  onQueryChange,
}: {
  phone: boolean;
  hasGenshin: boolean;
  searchRef: RefObject<HTMLInputElement | null>;
  query: string;
  onQueryChange: (value: string) => void;
}) {
  const { lane, hideDone, newOnly, achMode } = useUI((ui) => ui.backlogView);
  const setView = useUI((ui) => ui.setBacklogView);
  const setMiliastra = useUI((ui) => ui.setShowMiliastra);
  const [filtersOpen, setFiltersOpen] = useState(false);

  const laneOptions: { value: LaneFilter; label: string }[] = [
    { value: 'all', label: 'All' },
    { value: 'story', label: 'Story' },
    { value: 'events', label: 'This patch' },
    { value: 'endgame', label: 'Endgame' },
    ...(hasGenshin ? [{ value: 'miliastra' as const, label: 'Miliastra' }] : []),
  ];
  const chooseLane = (next: LaneFilter) => {
    setView({ lane: next });
    if (next === 'miliastra') setMiliastra(true);
  };
  const activeFilterCount =
    Number(hideDone) + Number(newOnly) + Number(achMode !== 'missable') + Number(lane !== 'all');

  const searchInput = (containerClassName: string, placeholder: string, shortcut?: string) => (
    <SearchInput
      ref={searchRef}
      containerClassName={containerClassName}
      placeholder={placeholder}
      aria-label="Search the backlog"
      aria-keyshortcuts={shortcut}
      value={query}
      onChange={(e) => onQueryChange(e.target.value)}
    />
  );

  const achSelect = (className?: string) => (
    <Select
      aria-label="Tree achievements"
      className={className}
      value={achMode}
      onChange={(e) => setView({ achMode: e.target.value as TreeAchMode })}
    >
      <option value="missable">Missable</option>
      <option value="all">All</option>
      <option value="only">Only</option>
      <option value="off">Off</option>
    </Select>
  );

  const filterToggles = (
    <>
      <Btn
        kind="quiet"
        size="md"
        className="backlog-filter"
        aria-pressed={hideDone}
        onClick={() => setView((c) => ({ hideDone: !c.hideDone }))}
      >
        Hide done
      </Btn>
      <Btn
        kind="quiet"
        size="md"
        className="backlog-filter"
        aria-pressed={newOnly}
        onClick={() => setView((c) => ({ newOnly: !c.newOnly }))}
      >
        New this patch
      </Btn>
    </>
  );

  if (phone) {
    return (
      <div className="backlog-phone-tools" role="region" aria-label="Backlog filters">
        {searchInput('backlog-phone-search', 'Search backlog')}
        <Btn
          size="sm"
          className="backlog-phone-filter-btn"
          aria-expanded={filtersOpen}
          onClick={() => setFiltersOpen(true)}
        >
          Filters{activeFilterCount > 0 ? ` · ${activeFilterCount}` : ''}
        </Btn>
        <Sheet open={filtersOpen} onClose={() => setFiltersOpen(false)} title="Backlog filters">
          <div className="backlog-filter-sheet">
            <div className="backlog-catchup-step">
              <span className="backlog-catchup-label" aria-hidden>
                Lane
              </span>
              <Select aria-label="Lanes" value={lane} onChange={(e) => chooseLane(e.target.value as LaneFilter)}>
                {laneOptions.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </Select>
            </div>
            <div className="backlog-filter-toggles">{filterToggles}</div>
            <div className="backlog-catchup-step">
              <span className="backlog-catchup-label" aria-hidden>
                Achievements
              </span>
              {achSelect()}
            </div>
          </div>
        </Sheet>
      </div>
    );
  }

  return (
    <Toolbar
      label="Backlog filters"
      sticky
      className="backlog-toolbar"
      filters={<Segmented ariaLabel="Lanes" options={laneOptions} value={lane} onChange={chooseLane} />}
      trailing={
        <>
          {searchInput('backlog-search', 'Search the backlog', '/')}
          {filterToggles}
          {achSelect('backlog-ach-select')}
        </>
      }
    />
  );
}

export function ClosureBanner({
  closure,
  onMark,
  onDismiss,
}: {
  closure: ClosureOffer;
  onMark: () => void;
  onDismiss: () => void;
}) {
  const [shown, setShown] = useState(false);
  return (
    <section className="backlog-prompt" aria-label="Earlier acts" data-closure={closure.questId}>
      <p>
        {closure.title} comes after {plural(closure.missing.length, 'act', 'acts')} not marked done.
      </p>
      <div className="backlog-peek-actions">
        <Btn size="sm" aria-expanded={shown} onClick={() => setShown((v) => !v)}>
          {shown ? 'Hide' : 'Show'}
        </Btn>
        <Btn size="sm" kind="primary" onClick={onMark}>
          Mark {plural(closure.missing.length, 'earlier act', 'earlier acts')}
        </Btn>
        <Btn size="sm" onClick={onDismiss}>
          Not now
        </Btn>
      </div>
      {shown && (
        <ul className="backlog-prompt-list" aria-label="Earlier acts not marked done">
          {closure.missing.map((quest) => (
            <li key={quest.id}>
              {quest.title}
              {quest.version && <span className="numeral"> · v{quest.version}</span>}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
