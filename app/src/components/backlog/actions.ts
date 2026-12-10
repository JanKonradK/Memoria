import type { AppAction, TreeNode } from '@memoria/shared';
import { useApp } from '../../store';
import { withUndo } from '../../codes';
import { useUI } from '../../ui-store';

export function dispatchBulk(action: AppAction | null, text: string): void {
  if (!action) return;
  const undo = useApp.getState().dispatchAction(action, { via: 'bulk' });
  if (undo) useUI.getState().showUndo(text, () => useApp.getState().dispatchAction(undo, { via: 'bulk' }));
}

export function markTrackState(gameId: string, ref: string, title: string, state: 'partial' | 'skipped'): void {
  const undo = useApp.getState().dispatchAction({ kind: 'track.mark', gameId, ref, state });
  if (undo) {
    useUI
      .getState()
      .showUndo(`${title} ${state === 'partial' ? 'marked partial' : 'skipped'}`, () =>
        useApp.getState().dispatchAction(undo),
      );
  }
}

export function addCustomNode(
  gameId: string,
  title: string,
  parent?: TreeNode,
  nodeKind: 'task' | 'group' = 'task',
): string {
  return withUndo(`Added ${title}`, () =>
    useApp.getState().saveCustomQuest({
      gameId,
      title,
      kind: 'side',
      ...(nodeKind === 'group' ? { nodeKind } : {}),
      ...(parent ? { parentRef: parent.ref, parentTitle: parent.title } : {}),
    }),
  );
}

export function addAttachedNote(gameId: string, title: string, node: TreeNode): string {
  return withUndo('Added note', () => useApp.getState().saveNote({ gameId, title, body: '', attachRef: node.ref }));
}

export function moveCustom(refs: readonly string[], parent: TreeNode | null, text: string): void {
  const ids = new Set(refs.filter((ref) => ref.startsWith('my:')).map((ref) => ref.slice(3)));
  if (!ids.size) return;
  withUndo(text, () =>
    useApp.getState().mutate((state) => ({
      ...state,
      customQuests: state.customQuests.map((quest) => {
        if (!ids.has(quest.id) || quest.deleted) return quest;
        const next = { ...quest, updatedAt: Date.now() };
        delete next.parentRef;
        delete next.parentTitle;
        return parent ? { ...next, parentRef: parent.ref, parentTitle: parent.title } : next;
      }),
    })),
  );
}

export const moveToStory = (refs: readonly string[]) =>
  moveCustom(refs, null, refs.length === 1 ? 'Moved to Story' : `Moved ${refs.length} to Story`);

export const deleteCustomNode = (questId: string, title: string) =>
  withUndo(`Deleted ${title}`, () => useApp.getState().deleteCustomQuest(questId));

export const openEventSheet = (gameId: string, eventId?: string) =>
  useUI.getState().openSheet({ kind: 'event', gameId, ...(eventId ? { eventId } : {}) });
