import type { ReactNode } from 'react';
import { moveItem } from '../../util';
import { useContextMenu } from '../workspace/ContextMenu';

export type MoveMenuProps = ReturnType<typeof useContextMenu<HTMLElement>>;

/**
 * Move up / Move down for a card that is otherwise only dragged: the context
 * menu (right-click, Shift+F10, a long press) reorders it by touch or keyboard.
 * It steps past cards that are saved in the order but not on screen.
 */
export function MoveMenu<Id extends string>({
  id,
  label,
  order,
  shown,
  onOrder,
  children,
}: {
  id: Id;
  label: string;
  /** The saved order, hidden cards included. */
  order: readonly Id[];
  /** The cards on screen, in order. */
  shown: readonly Id[];
  onOrder: (next: Id[]) => void;
  children: (menu: MoveMenuProps) => ReactNode;
}) {
  const at = shown.indexOf(id);
  const moveTo = (neighbour: Id | undefined) => {
    if (neighbour === undefined) return;
    const next = moveItem(order, id, neighbour);
    if (next) onOrder(next);
  };
  const menu = useContextMenu<HTMLElement>(() => ({
    label,
    items: [
      { id: 'up', label: 'Move up', disabled: at <= 0, onSelect: () => moveTo(shown[at - 1]) },
      {
        id: 'down',
        label: 'Move down',
        disabled: at < 0 || at >= shown.length - 1,
        onSelect: () => moveTo(shown[at + 1]),
      },
    ],
  }));
  return <>{children(menu)}</>;
}
