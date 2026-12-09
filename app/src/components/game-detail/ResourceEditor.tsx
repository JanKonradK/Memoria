import { useCallback, useState, type ComponentProps } from 'react';
import type { Game, Resource, ResourceKind } from '@memoria/shared';
import { effectiveReserveRegenMinutes } from '@memoria/shared';
import { useApp } from '../../store';
import { intOr } from '../../util';
import { TrackingItem } from '../settings/TrackingItem';
import { Btn, ConfirmDelete, Field, NumInput, Select, TextInput } from '../ui';

const RESOURCE_KINDS: Array<{ value: ResourceKind; label: string }> = [
  { value: 'regen', label: 'Regenerates over time' },
  { value: 'weekly', label: 'Refills at weekly reset' },
  { value: 'counter', label: 'Manual count (no regen)' },
];

/**
 * A number typed as text and saved on leaving the field or Enter, so it can be
 * cleared and retyped without the saved value snapping back between keys.
 */
function DraftNumInput({
  value,
  onCommit,
  ...props
}: { value: string; onCommit: (text: string) => void } & Omit<
  ComponentProps<typeof NumInput>,
  'value' | 'onChange' | 'onBlur'
>) {
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft === null) return;
    setDraft(null);
    if (draft !== value) onCommit(draft);
  };
  return (
    <NumInput
      {...props}
      value={draft ?? value}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={commit}
      onKeyDown={(event) => {
        props.onKeyDown?.(event);
        if (event.key === 'Enter') {
          event.preventDefault();
          commit();
        }
      }}
    />
  );
}

export function ResourceEditor({ game, resources }: { game: Game; resources: Resource[] }) {
  const upsertResource = useApp((store) => store.upsertResource);
  const moveResource = useApp((store) => store.moveResource);
  const deleteResource = useApp((store) => store.deleteResource);
  const [reserveOpen, setReserveOpen] = useState<Record<string, boolean>>({});
  // The ids there were when Add resource was pressed: the one not among them is the new one,
  // which opens with its name focused, ready to be renamed.
  const [addedAfter, setAddedAfter] = useState<string[] | null>(null);
  const added = addedAfter ? resources.find((r) => !addedAfter.includes(r.id))?.id : undefined;
  const focusName = useCallback((node: HTMLInputElement | null) => {
    if (!node) return;
    node.focus();
    node.select();
  }, []);

  return (
    <div className="space-y-3">
      {resources.map((r, index) => {
        const kind = r.kind ?? 'regen';
        const showReserveFields = r.reserveCap > 0 || reserveOpen[r.id];

        return (
          <TrackingItem
            key={r.id}
            name={r.name || 'Untitled resource'}
            defaultOpen={index === 0 || r.id === added}
            summary={`${r.cap} capacity · ${kind === 'regen' ? `${r.regenMinutes} min / point` : kind === 'weekly' ? 'Weekly refill' : 'Manual counter'}`}
          >
            <div className="mb-3 flex flex-wrap items-center gap-2">
              {/* At an end a move does nothing but stays focusable, so focus is not dropped mid-reorder. */}
              <Btn
                aria-disabled={index === 0 || undefined}
                className="aria-disabled:opacity-50"
                onClick={() => {
                  if (index > 0) moveResource(r.id, -1);
                }}
                aria-label={`Move up: ${r.name}`}
              >
                ↑ Move up
              </Btn>
              <Btn
                aria-disabled={index === resources.length - 1 || undefined}
                className="aria-disabled:opacity-50"
                onClick={() => {
                  if (index < resources.length - 1) moveResource(r.id, 1);
                }}
                aria-label={`Move down: ${r.name}`}
              >
                ↓ Move down
              </Btn>
              <ConfirmDelete className="ml-auto" what={r.name} onConfirm={() => deleteResource(r.id)} />
            </div>
            <div className="flex flex-wrap items-end gap-2">
              <Field label="Name" className="min-w-32 flex-[2_1_10rem]">
                <TextInput
                  ref={r.id === added ? focusName : undefined}
                  value={r.name}
                  aria-label="Resource name"
                  onChange={(e) => upsertResource({ id: r.id, gameId: game.id, name: e.target.value })}
                />
              </Field>
              <Field label="Kind" className="min-w-52 flex-[2_1_13rem]">
                <Select
                  value={kind}
                  aria-label={`Resource kind for ${r.name}`}
                  onChange={(e) => upsertResource({ id: r.id, gameId: game.id, kind: e.target.value as ResourceKind })}
                >
                  {RESOURCE_KINDS.map((resourceKind) => (
                    <option key={resourceKind.value} value={resourceKind.value}>
                      {resourceKind.label}
                    </option>
                  ))}
                </Select>
              </Field>
              <Field label="Cap" className="w-24 shrink-0">
                <DraftNumInput
                  value={String(r.cap)}
                  onCommit={(text) => upsertResource({ id: r.id, gameId: game.id, cap: intOr(text, r.cap) })}
                />
              </Field>
              <Field label="Minutes per point" className="w-40 shrink-0">
                <DraftNumInput
                  value={String(r.regenMinutes)}
                  disabled={kind !== 'regen'}
                  onCommit={(text) =>
                    upsertResource({ id: r.id, gameId: game.id, regenMinutes: intOr(text, r.regenMinutes) })
                  }
                />
              </Field>
              {!showReserveFields && (
                <Btn className="shrink-0" onClick={() => setReserveOpen((cur) => ({ ...cur, [r.id]: true }))}>
                  Add reserve
                </Btn>
              )}
            </div>

            {showReserveFields && (
              <div className="mt-3 flex flex-wrap items-end gap-2 border-t border-line-hairline pt-2">
                <Field label="Reserve cap" className="w-28 shrink-0">
                  <DraftNumInput
                    value={String(r.reserveCap)}
                    onCommit={(text) =>
                      upsertResource({ id: r.id, gameId: game.id, reserveCap: intOr(text, r.reserveCap) })
                    }
                  />
                </Field>
                <Field label="Reserve label" className="min-w-36 flex-1">
                  <TextInput
                    value={r.reserveLabel ?? ''}
                    onChange={(e) =>
                      upsertResource({ id: r.id, gameId: game.id, reserveLabel: e.target.value || undefined })
                    }
                  />
                </Field>
                <Field label="Reserve minutes per point" className="w-52 shrink-0">
                  <DraftNumInput
                    value={r.reserveRegenMinutes == null ? '' : String(r.reserveRegenMinutes)}
                    placeholder={String(effectiveReserveRegenMinutes(r))}
                    onCommit={(text) => {
                      const value = text.trim();
                      upsertResource({
                        id: r.id,
                        gameId: game.id,
                        reserveRegenMinutes:
                          value === '' ? undefined : Math.max(1, intOr(value, effectiveReserveRegenMinutes(r))),
                      });
                    }}
                  />
                </Field>
              </div>
            )}
          </TrackingItem>
        );
      })}
      <Btn
        onClick={() => {
          setAddedAfter(resources.map((r) => r.id));
          upsertResource({ gameId: game.id, name: 'Energy' });
        }}
      >
        Add resource
      </Btn>
    </div>
  );
}
