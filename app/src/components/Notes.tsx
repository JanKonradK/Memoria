import { useMemo, useState } from 'react';
import { sortNotes, type Game, type Note, type NoteSort } from '@memoria/shared';
import { useNow } from '../hooks';
import { useApp } from '../store';
import { useUI } from '../ui-store';
import { NoteCard } from './notes/NoteCard';
import { NotesWall } from './notes/NotesWall';
import { useIdentityColors } from './roster';
import '../notes.css';

function useGames(): Game[] {
  const all = useApp((s) => s.state.games);
  const identity = useIdentityColors(all);
  return useMemo(
    () =>
      all
        .filter((game) => !game.deleted)
        .sort((a, b) => a.sort - b.sort)
        .map((game) => ({ ...game, ...(identity[game.id] ?? {}) })),
    [all, identity],
  );
}

const releaseKeyOf = (notes: readonly Note[], sort: NoteSort) =>
  `${sort}|${notes
    .filter((note) => note.pinned)
    .map((note) => note.id)
    .join(',')}`;

/** A game's own Notes tab: its notes, written and kept the same way. */
export function GameNotes({ game }: { game: Game }) {
  const now = useNow(60_000);
  const games = useGames();
  const rawNotes = useApp((s) => s.state.notes);
  const saveNote = useApp((s) => s.saveNote);
  const sort = useUI((s) => s.notesView.sort);
  const compact = useUI((s) => s.notesView.density === 'compact');
  const [editing, setEditing] = useState<string | null>(null);
  const newNote = () => setEditing(saveNote({ gameId: game.id }));
  const notes = useMemo(
    () =>
      sortNotes(
        rawNotes.filter((note) => !note.deleted && note.gameId === game.id),
        sort,
      ),
    [rawNotes, game.id, sort],
  );
  const shown = games.find((item) => item.id === game.id) ?? game;
  return (
    <section className="game-notes-tab" aria-label={`${game.name} notes`}>
      <div className="game-notes-bar">
        <button type="button" className="notes-new" onClick={newNote}>
          <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" aria-hidden>
            <path d="M10 4.5v11M4.5 10h11" strokeWidth="1.8" strokeLinecap="round" />
          </svg>
          <span>New note</span>
        </button>
      </div>
      {notes.length === 0 ? (
        <button type="button" className="notes-group-empty game-notes-empty" onClick={newNote}>
          Write the first note for {game.name}
        </button>
      ) : (
        <NotesWall
          label={`${game.name} notes`}
          min={compact ? 240 : 300}
          frozen={editing !== null}
          releaseKey={releaseKeyOf(notes, sort)}
          items={notes.map((note) => ({
            key: note.id,
            node: (
              <NoteCard
                note={note}
                game={shown}
                games={games}
                now={now}
                showGame={false}
                compact={compact}
                editing={editing === note.id}
                onEditing={(on) => setEditing(on ? note.id : null)}
              />
            ),
          }))}
        />
      )}
    </section>
  );
}
