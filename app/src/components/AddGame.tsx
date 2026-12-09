import { useEffect, useRef, useState, type FormEvent } from 'react';
import type { Game, GamePreset } from '@memoria/shared';
import { PRESETS, presetForGame } from '@memoria/shared';
import { resolveGameIdentityColors } from '../game-color';
import { useApp } from '../store';
import { useUI } from '../ui-store';
import '../surfaces.css';
import { gameServers, type ServerPick } from '../server-choice';
import { intOr } from '../util';
import { GameLogo } from './GameLogo';
import { ServerSelect } from './ServerSelect';
import { Sheet } from './Sheet';
import { Btn, Field, NumInput, SectionTitle, TextInput } from './ui';

/** A field that takes typing; a step on a mouse and keyboard starts in its first one. */
const TEXT_FIELD = 'input:not([type="hidden"], [type="checkbox"], [type="radio"], [type="range"]), textarea';
const finePointer = () => typeof window.matchMedia === 'function' && window.matchMedia('(pointer: fine)').matches;

export function AddGameSheet({ open }: { open: boolean }) {
  const games = useApp((s) => s.state.games);
  const addGameFromPreset = useApp((s) => s.addGameFromPreset);
  const addBlankGame = useApp((s) => s.addBlankGame);
  const setEnergy = useApp((s) => s.setEnergy);
  const closeSheet = useUI((s) => s.closeSheet);
  const openSheet = useUI((s) => s.openSheet);

  const [picked, setPicked] = useState<GamePreset | null>(null);
  const [sourceGame, setSourceGame] = useState<Game | null>(null);
  const [sourcePreset, setSourcePreset] = useState<GamePreset | null>(null);
  const [server, setServer] = useState<ServerPick | null>(null);
  const [caps, setCaps] = useState<Record<number, string>>({});
  const [customName, setCustomName] = useState('');
  const [accountLabel, setAccountLabel] = useState('');
  const [short, setShort] = useState('');
  const [energy, setEnergyInput] = useState('');

  // Moving between the picker and a form removes the button that was pressed.
  // Forward lands on the form's first field (with a keyboard) or the step; Back
  // lands on the row that was opened.
  const stepRef = useRef<HTMLDivElement>(null);
  const stepMoved = useRef(false);
  const returnTo = useRef<{ attr: 'preset' | 'game'; value: string } | null>(null);
  const stepKey = sourceGame ? `account:${sourceGame.id}` : picked ? `preset:${picked.key}` : 'pick';
  useEffect(() => {
    if (!stepMoved.current) return;
    stepMoved.current = false;
    const root = stepRef.current;
    if (!root) return;
    const back = returnTo.current;
    returnTo.current = null;
    if (back) {
      const row = [...root.querySelectorAll<HTMLElement>(`[data-${back.attr}]`)].find(
        (node) => node.dataset[back.attr] === back.value,
      );
      if (row) return row.focus();
    }
    const field = finePointer() ? root.querySelector<HTMLElement>(TEXT_FIELD) : null;
    (field ?? root).focus({ preventScroll: !field });
  }, [stepKey]);
  const goBack = (to: { attr: 'preset' | 'game'; value: string }) => {
    stepMoved.current = true;
    returnTo.current = to;
  };

  /** Clears every field, so one game's choices never carry into the next. */
  const resetForm = () => {
    setServer(null);
    setCaps({});
    setAccountLabel('');
    setShort('');
    setEnergyInput('');
  };
  /** A game with one server needs no choice: it is picked for the player. */
  const onlyServer = (game: { name: string; short: string; presetKey?: string }): ServerPick | null => {
    const servers = gameServers(game);
    return servers.length === 1 ? { server: servers[0]!.id, tz: servers[0]!.tz } : null;
  };
  // Only what the player typed or changed is worth asking about; opening a
  // game to look at it is not.
  const dirty = Boolean(
    accountLabel.trim() ||
    energy.trim() ||
    Object.keys(caps).length > 0 ||
    customName.trim() ||
    (sourceGame && short.trim() && short.trim() !== sourceGame.short),
  );
  const submit = (commit: () => void) => (event: FormEvent) => {
    event.preventDefault();
    commit();
  };

  const identityColors = resolveGameIdentityColors(games.filter((game) => !game.deleted));
  const trackedPresetGames = games.flatMap((game) => {
    if (game.deleted) return [];
    const preset = presetForGame(game);
    return preset ? [{ game, preset }] : [];
  });
  const sourceEnergyResource = sourcePreset?.resources.find((resource) => resource.regenMinutes > 0);
  const pickedEnergyResource = picked?.resources.find((resource) => resource.regenMinutes > 0);

  const applyEnergy = (gameId: string) => {
    const entered = energy.trim();
    if (entered === '') return;
    const resource = useApp
      .getState()
      .state.resources.find((item) => item.gameId === gameId && !item.deleted && item.regenMinutes > 0);
    if (resource) setEnergy(resource.id, Math.min(resource.cap, Math.max(0, intOr(entered, 0))));
  };

  const close = () => {
    // The keyed sheet unmounts after its exit. Keep its current form visible
    // until then instead of flashing the preset picker during the exit.
    closeSheet();
  };

  const confirm = () => {
    if (!picked || !server) return;
    const capOverrides: Record<number, number> = {};
    for (const [i, v] of Object.entries(caps)) {
      const n = intOr(v, 0);
      if (n > 0) capOverrides[Number(i)] = n;
    }
    const gameId = addGameFromPreset(picked, {
      ...server,
      capOverrides,
      accountLabel: accountLabel.trim() || undefined,
    });
    applyEnergy(gameId);
    close();
  };

  const confirmAccount = () => {
    if (!sourceGame || !sourcePreset || !server) return;
    const gameId = addGameFromPreset(sourcePreset, {
      ...server,
      accountLabel: accountLabel.trim() || undefined,
      short: short.trim() || sourceGame.short,
      name: sourceGame.name,
    });
    applyEnergy(gameId);
    close();
  };

  const createCustom = () => {
    const id = addBlankGame(customName.trim() || 'New game');
    openSheet({ kind: 'game', gameId: id });
  };

  return (
    <Sheet
      open={open}
      onClose={close}
      wide
      dirty={dirty}
      title={sourceGame ? `Add ${sourceGame.name} account` : picked ? `Add ${picked.name}` : 'Add a game'}
    >
      <div key={stepKey} ref={stepRef} tabIndex={-1} className="row-arrive outline-none">
        {!picked && !sourceGame ? (
          <>
            {trackedPresetGames.length > 0 && (
              <>
                <SectionTitle>Add another account</SectionTitle>
                <div className="surface-list">
                  {trackedPresetGames.map(({ game, preset }) => {
                    const colors = identityColors[game.id] ?? game;
                    return (
                      <button
                        key={game.id}
                        type="button"
                        data-game={game.id}
                        onClick={() => {
                          stepMoved.current = true;
                          resetForm();
                          setSourceGame(game);
                          setSourcePreset(preset);
                          setServer(onlyServer(game));
                          setShort(game.short);
                        }}
                        className="surface-row flex min-h-11 w-full items-center gap-3 text-left"
                      >
                        <GameLogo game={{ ...game, ...colors }} size={48} className="shrink-0" />
                        <span className="min-w-0 flex-1">
                          <span className="block truncate text-body font-bold text-fg-soft">{game.name}</span>
                          {game.accountLabel && (
                            <span className="aside block truncate text-meta text-muted">{game.accountLabel}</span>
                          )}
                        </span>
                      </button>
                    );
                  })}
                </div>
                <SectionTitle>Add a new game</SectionTitle>
              </>
            )}
            <div className="surface-list sm:grid-cols-2 lg:grid-cols-3">
              {PRESETS.map((p) => (
                <button
                  key={p.key}
                  type="button"
                  data-preset={p.key}
                  onClick={() => {
                    stepMoved.current = true;
                    resetForm();
                    setPicked(p);
                    setServer(onlyServer({ ...p, presetKey: p.key }));
                  }}
                  className="surface-row flex min-h-11 w-full items-center gap-3 text-left"
                >
                  <GameLogo game={{ ...p, presetKey: p.key }} size={48} className="shrink-0" />
                  <span className="min-w-0 flex-1">
                    <span className="block text-body font-bold text-fg-soft">{p.name}</span>
                    <span className="aside block text-label text-muted">
                      {p.resources.map((r) => r.name).join(' + ')}
                    </span>
                  </span>
                </button>
              ))}
            </div>
            <form onSubmit={submit(createCustom)} aria-label="Custom game name" className="mt-5 flex gap-2">
              <TextInput
                aria-label="Name"
                placeholder="Custom game name…"
                value={customName}
                onChange={(e) => setCustomName(e.target.value)}
              />
              <Btn type="submit" className="shrink-0">
                Add custom game
              </Btn>
            </form>
          </>
        ) : sourceGame && sourcePreset ? (
          <form onSubmit={submit(confirmAccount)}>
            <div className="space-y-3">
              <Field label="Nickname">
                <TextInput
                  placeholder="e.g. Alt NA"
                  value={accountLabel}
                  onChange={(event) => setAccountLabel(event.target.value)}
                />
              </Field>
              <Field label="Short name">
                <TextInput maxLength={4} value={short} onChange={(event) => setShort(event.target.value)} />
              </Field>
              <Field label="Server">
                <ServerSelect game={sourceGame} value={server} onChange={setServer} />
              </Field>
              {sourceEnergyResource && (
                <Field label={`Current ${sourceEnergyResource.name}`}>
                  <NumInput min={0} value={energy} onChange={(event) => setEnergyInput(event.target.value)} />
                </Field>
              )}
            </div>
            <div className="mt-5 flex gap-2">
              <Btn
                onClick={() => {
                  goBack({ attr: 'game', value: sourceGame.id });
                  resetForm();
                  setSourceGame(null);
                  setSourcePreset(null);
                }}
              >
                ← Back
              </Btn>
              <Btn kind="primary" type="submit" disabled={!server}>
                Add account
              </Btn>
            </div>
          </form>
        ) : picked ? (
          <form onSubmit={submit(confirm)}>
            {picked.notes && (
              <p className="surface-notice surface-notice-warn mb-4 text-meta text-warn-fg">{picked.notes}</p>
            )}
            <div className="space-y-3">
              <Field label="Nickname (optional)">
                <TextInput
                  placeholder="Your in-game name, or e.g. Main EU"
                  value={accountLabel}
                  onChange={(event) => setAccountLabel(event.target.value)}
                />
              </Field>
              <Field label="Server">
                <ServerSelect game={{ ...picked, presetKey: picked.key }} value={server} onChange={setServer} />
              </Field>
              {picked.resources.map((r, i) => (
                <Field key={r.name} label={`${r.name} cap${r.promptCap ? ' (yours!)' : ''}`}>
                  <NumInput
                    value={caps[i] ?? String(r.cap)}
                    onChange={(e) => setCaps((c) => ({ ...c, [i]: e.target.value }))}
                  />
                </Field>
              ))}
              {pickedEnergyResource && (
                <Field label={`Current ${pickedEnergyResource.name} (optional)`}>
                  <NumInput min={0} value={energy} onChange={(event) => setEnergyInput(event.target.value)} />
                </Field>
              )}
              <p className="text-label text-dim">
                Daily reset {String(picked.dailyResetHour).padStart(2, '0')}:00 server time
              </p>
            </div>
            <div className="mt-5 flex gap-2">
              <Btn
                onClick={() => {
                  goBack({ attr: 'preset', value: picked.key });
                  resetForm();
                  setPicked(null);
                }}
              >
                ← Back
              </Btn>
              <Btn kind="primary" type="submit" disabled={!server}>
                Add {picked.short}
              </Btn>
            </div>
          </form>
        ) : null}
      </div>
    </Sheet>
  );
}
