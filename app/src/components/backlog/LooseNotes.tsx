import { useMemo, useState } from 'react';
import type { Game, GameTree, Note } from '@memoria/shared';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { Btn } from '../ui';
import { Toolbar } from '../primitives';
import { NoteCard } from '../notes/NoteCard';
import { NotesWall as NoteColumns } from '../notes/NotesWall';

export function LooseNotes({
  games,
  roster,
  identity,
  trees,
  notes,
  scopedGame,
  now,
}: {
  games: readonly Game[];
  roster: readonly Game[];
  identity: Record<string, Partial<Game>>;
  trees: ReadonlyMap<string, GameTree>;
  notes: readonly Note[];
  scopedGame?: Game;
  now: number;
}) {
  const saveNote = useApp((store) => store.saveNote);
  const compact = useUI((ui) => ui.notesView.density === 'compact');
  const [editing, setEditing] = useState<string | null>(null);
  const tinted = useMemo(() => roster.map((game) => ({ ...game, ...(identity[game.id] ?? {}) })), [roster, identity]);
  const gameOf = (id: string | null | undefined) => (id ? tinted.find((game) => game.id === id) : undefined);
  const general = scopedGame ? [] : notes.filter((note) => !note.deleted && note.gameId == null);
  const loose = games.flatMap((game) => trees.get(game.id)?.unattachedNotes ?? []);
  const writing = editing ? notes.find((note) => note.id === editing && !note.deleted) : undefined;
  const shown = [...general, ...loose];
  if (writing && !shown.includes(writing)) shown.unshift(writing);

  return (
    <>
      <Toolbar
        label="Notes"
        trailing={
          <Btn size="sm" kind="primary" onClick={() => setEditing(saveNote({ gameId: scopedGame?.id ?? null }))}>
            New note
          </Btn>
        }
      />
      {shown.length === 0 ? (
        <p className="backlog-empty">No loose notes. Notes on a quest or event show on its row.</p>
      ) : (
        <NoteColumns
          label="Loose notes"
          min={compact ? 240 : 288}
          frozen={editing !== null}
          releaseKey={shown
            .filter((note) => note.pinned)
            .map((note) => note.id)
            .join(',')}
          items={shown.map((note) => ({
            key: note.id,
            node: (
              <NoteCard
                note={note}
                game={gameOf(note.gameId)}
                games={tinted}
                now={now}
                showGame={!scopedGame}
                compact={compact}
                editing={editing === note.id}
                onEditing={(on) => setEditing(on ? note.id : null)}
              />
            ),
          }))}
        />
      )}
    </>
  );
}
