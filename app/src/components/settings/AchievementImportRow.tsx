import { useMemo, useState } from 'react';
import {
  detectAndParseAchievementImport,
  isAchievementGame,
  planAchievementImport,
  type AchievementImportPlan,
  type Game,
} from '@memoria/shared';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { STORE_PRO_BADGE, STORE_PRO_HINT, isLockedByStorePreview, tierOf } from '../../entitlements';
import { loadAchievementCatalog } from '../../data/achievement-catalogs';
import { loadQuestCatalog } from '../../data/quest-catalogs';
import { Btn, FileButton, Select } from '../ui';
import { Pill } from '../primitives';
import { gameAccountTag, rosterGames } from '../roster';
import { SettingRow } from './SettingRow';

const FORMAT_NAMES: Record<AchievementImportPlan['sourceFormat'], string> = {
  uiaf: 'UIAF',
  'paimon-moe': 'Paimon.moe',
  stardb: 'StarDB',
  'pom-moe': 'Pom.moe',
  'wuwa-tracker': 'WuWa Tracker',
  'generic-json': 'JSON',
  csv: 'CSV',
};

/** Files past this size are not achievement exports; reading one would only stall the page. */
const MAX_FILE_BYTES = 5 * 1024 * 1024;

const plural = (count: number, one: string, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

/**
 * Settings › Data & About › Import achievements: a UIAF, Paimon.moe, StarDB,
 * Pom.moe, WuWa Tracker, JSON or CSV export, checked id by id against the game's catalog. Nothing changes
 * until Apply; unknown ids are listed, never applied; quests the imported
 * achievements imply are offered separately, each step with Undo.
 */
export function AchievementImportRow() {
  const games = useApp((store) => store.state.games);
  const previewStoreLocks = useUI((store) => store.previewStoreLocks);
  const locked = isLockedByStorePreview(tierOf('pro.import'), previewStoreLocks);
  const roster = useMemo(() => rosterGames(games), [games]);
  const accounts = useMemo(() => roster.filter((game) => isAchievementGame(game.presetKey)), [roster]);
  const [chosen, setChosen] = useState('');
  const game: Game | undefined = accounts.find((item) => item.id === chosen) ?? accounts[0];
  const [plan, setPlan] = useState<AchievementImportPlan | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [showUnknown, setShowUnknown] = useState(false);
  const [applied, setApplied] = useState(false);
  const [inferred, setInferred] = useState(false);

  const reset = () => {
    setPlan(null);
    setError('');
    setShowUnknown(false);
    setApplied(false);
    setInferred(false);
  };

  const readFile = async (file: File | undefined) => {
    if (!file || !game || !isAchievementGame(game.presetKey)) return;
    reset();
    if (file.size > MAX_FILE_BYTES) {
      setError('This file is too large to be an achievement export.');
      return;
    }
    setBusy(true);
    try {
      const parsed = detectAndParseAchievementImport(await file.text(), game.presetKey);
      const [catalog, quests] = await Promise.all([
        loadAchievementCatalog(game.presetKey),
        loadQuestCatalog(game.presetKey),
      ]);
      if (catalog.error || !catalog.achievements.length)
        throw new Error(catalog.error || 'No achievement list for this game.');
      setPlan(planAchievementImport(game.id, catalog, quests.quests, useApp.getState().state, parsed));
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : 'This file could not be read.');
    } finally {
      setBusy(false);
    }
  };

  const apply = () => {
    if (!plan?.action || !game) return;
    const undo = useApp.getState().dispatchAction(plan.action, { via: 'import', provider: plan.sourceFormat });
    setApplied(true);
    if (undo)
      useUI.getState().showUndo(`${plural(plan.newlyDone.length, 'achievement')} imported`, () => {
        useApp.getState().dispatchAction(undo);
        setApplied(false);
      });
  };

  const markImplied = () => {
    if (!plan?.impliedQuestsAction) return;
    const undo = useApp.getState().dispatchAction(plan.impliedQuestsAction, { via: 'infer' });
    setInferred(true);
    if (undo)
      useUI.getState().showUndo(`${plural(plan.impliedQuests.length, 'quest')} marked done`, () => {
        useApp.getState().dispatchAction(undo);
        setInferred(false);
      });
  };

  const impliedBy = plan?.impliedQuests.reduce((sum, quest) => sum + quest.achievementIds.length, 0) ?? 0;

  return (
    <SettingRow
      label={<>Import achievements {locked && <Pill variant="muted">{STORE_PRO_BADGE}</Pill>}</>}
      hint={
        locked
          ? STORE_PRO_HINT
          : accounts.length
            ? 'UIAF, Paimon.moe, StarDB, Pom.moe, WuWa Tracker, or a JSON or CSV list of achievement ids. Ids are matched exactly; unknown ones are listed, never guessed.'
            : 'Track Genshin Impact, Honkai: Star Rail, Zenless Zone Zero or Wuthering Waves to import achievements.'
      }
      kind="link"
      control="below"
    >
      {!locked && accounts.length > 0 && (
        <div className="flex min-w-0 flex-col gap-2">
          <div className="flex flex-wrap items-center gap-2">
            {accounts.length > 1 && (
              <Select
                aria-label="Account to import into"
                value={game?.id ?? ''}
                onChange={(event) => {
                  setChosen(event.target.value);
                  reset();
                }}
                className="min-w-48"
              >
                {accounts.map((item) => {
                  const tag = gameAccountTag(item, roster);
                  return (
                    <option key={item.id} value={item.id}>
                      {tag ? `${item.name} · ${tag}` : item.name}
                    </option>
                  );
                })}
              </Select>
            )}
            <FileButton
              accept=".json,.csv,application/json,text/csv"
              onFile={(file) => void readFile(file)}
              disabled={busy}
            >
              {busy ? 'Reading…' : 'Choose file…'}
            </FileButton>
          </div>
          {error && (
            <p role="alert" className="text-meta text-warn-fg">
              {error}
            </p>
          )}
          {plan && (
            <div className="flex min-w-0 flex-col gap-2" aria-live="polite">
              <p className="text-meta text-fg-soft">
                {FORMAT_NAMES[plan.sourceFormat]} · {plan.newlyDone.length} new · {plan.alreadyDone.length} already done
                · {plural(plan.unknownIds.length, 'unknown ID')}
              </p>
              {plan.matchedIds.length === 0 && plan.unknownIds.length > 0 && (
                <p className="text-meta text-warn-fg">
                  None of these ids are {game?.name} achievements. Is this the right game?
                </p>
              )}
              {plan.unknownIds.length > 0 && (
                <div className="flex min-w-0 flex-col gap-1">
                  <Btn
                    size="sm"
                    kind="quiet"
                    aria-expanded={showUnknown}
                    onClick={() => setShowUnknown((open) => !open)}
                  >
                    {showUnknown ? 'Hide unknown IDs' : 'Show unknown IDs'}
                  </Btn>
                  {showUnknown && (
                    <p className="numeral text-meta text-muted [overflow-wrap:anywhere]">
                      {plan.unknownIds.join(', ')}
                    </p>
                  )}
                </div>
              )}
              <div className="flex flex-wrap items-center gap-2">
                <Btn size="sm" kind="primary" disabled={!plan.action || applied} onClick={apply}>
                  {applied
                    ? 'Applied'
                    : plan.action
                      ? `Apply ${plural(plan.newlyDone.length, 'achievement')}`
                      : 'Nothing new'}
                </Btn>
              </div>
              {(applied || !plan.action) && plan.impliedQuests.length > 0 && (
                <div className="flex flex-wrap items-center gap-2">
                  <p className="text-meta text-fg-soft">
                    {impliedBy === 1 ? '1 imported achievement implies' : `${impliedBy} imported achievements imply`}{' '}
                    {plural(plan.impliedQuests.length, 'quest')} done
                  </p>
                  <Btn size="sm" disabled={inferred} onClick={markImplied}>
                    {inferred ? 'Marked' : `Mark ${plural(plan.impliedQuests.length, 'quest')}`}
                  </Btn>
                </div>
              )}
            </div>
          )}
        </div>
      )}
    </SettingRow>
  );
}
