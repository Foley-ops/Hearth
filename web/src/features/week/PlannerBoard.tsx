import {
  DndContext,
  MouseSensor,
  pointerWithin,
  TouchSensor,
  useDraggable,
  useDroppable,
  useSensor,
  useSensors,
  type DragEndEvent,
  type DragStartEvent,
} from '@dnd-kit/core';
import { useQueryClient } from '@tanstack/react-query';
import { useState, type CSSProperties, type ReactNode } from 'react';
import { call, type ApiError } from '../../api/call';
import { useToast } from '../../components';
import { t } from '../../i18n';
import { minutesOfDay, timeRange, zoned, zonedToUtc } from '../../lib/time';
import type { Category } from '../settings/CategoriesSettings';
import { BlocksLayer, type Placement } from './Blocks';
import { ROW_H, SLOT_MIN, WeekGrid, type GridGeometry } from './WeekGrid';
import type { Conflict, Occurrence } from './types';

export type Scope = 'this' | 'following' | 'all';

export interface MoveRequest {
  occ: Occurrence;
  newStart: string;
  newDuration?: number;
}

function Cell({
  id,
  style,
  data,
}: {
  id: string;
  style: CSSProperties;
  data: { day: string; lane: number; row: number };
}) {
  const { setNodeRef } = useDroppable({ id, data });
  return <div ref={setNodeRef} style={style} data-cell={id} />;
}

function DraggableBlock({
  p,
  content,
  style,
  dragging,
  onResize,
}: {
  p: Placement;
  content: ReactNode;
  style: CSSProperties;
  dragging: boolean;
  onResize: (o: Occurrence, newDuration: number) => void;
}) {
  const [preview, setPreview] = useState<number | null>(null);
  const startResize = (e: React.MouseEvent) => {
    e.stopPropagation();
    e.preventDefault();
    const y0 = e.clientY;
    const base = p.occ.durationMin;
    const durFor = (y: number) => Math.max(SLOT_MIN, base + Math.round((y - y0) / ROW_H) * SLOT_MIN);
    const move = (ev: MouseEvent) => setPreview(durFor(ev.clientY));
    const up = (ev: MouseEvent) => {
      document.removeEventListener('mousemove', move);
      document.removeEventListener('mouseup', up);
      setPreview(null);
      const d = durFor(ev.clientY);
      if (d !== base) onResize(p.occ, d);
    };
    document.addEventListener('mousemove', move);
    document.addEventListener('mouseup', up);
  };
  const height = preview === null ? style.height : (preview / SLOT_MIN) * ROW_H - 4;
  const { setNodeRef, listeners, attributes } = useDraggable({ id: p.key, data: { placement: p } });
  return (
    <div
      ref={setNodeRef}
      {...listeners}
      {...attributes}
      role="group"
      aria-roledescription={t('week.blockRole')}
      aria-label={p.occ.title}
      className={dragging ? 'block dragging' : 'block'}
      style={{ ...style, height, pointerEvents: dragging ? 'none' : undefined }}
      data-block={p.key}
      data-col={p.col}
      data-top={p.top}
    >
      {content}
      <div className="resize-handle" aria-hidden="true" data-resize={p.key} onMouseDown={startResize} />
    </div>
  );
}

/** Pure: where a drag ends. Day comes from the cell under the pointer, time from the vertical
 * distance moved (snapped to 30-minute rows), so the grab point inside the block is kept. */
export function dropTarget(g: GridGeometry, tz: string, occ: Occurrence, overDay: string, deltaY: number): string {
  const startMin = minutesOfDay(occ.start, tz);
  const rows = Math.round(deltaY / ROW_H);
  let min = startMin + rows * SLOT_MIN;
  min = Math.max(g.dayStartMin, Math.min(min, g.dayEndMin - Math.min(occ.durationMin, g.dayEndMin - g.dayStartMin)));
  return zonedToUtc(overDay, min, tz);
}

export function PlannerBoard({
  geometry,
  tz,
  today,
  occurrences,
  categories,
  conflicts,
  rangeKey,
  requestScope,
  onCycle,
}: {
  geometry: GridGeometry;
  tz: string;
  today: string;
  occurrences: Occurrence[];
  categories: Category[];
  conflicts: Conflict[];
  /** Query key of the `schedule.listRange` cache to update optimistically. */
  rangeKey: unknown[];
  /** Ask which occurrences a recurring move applies to (null = cancel). */
  requestScope?: (occ: Occurrence) => Promise<Scope | null>;
  onCycle?: (o: Occurrence) => void;
}) {
  const qc = useQueryClient();
  const toast = useToast();
  const [dragging, setDragging] = useState<string | null>(null);
  const sensors = useSensors(
    useSensor(MouseSensor, { activationConstraint: { distance: 4 } }),
    useSensor(TouchSensor, { activationConstraint: { delay: 150, tolerance: 6 } }),
  );

  /** Move with an optimistic cache update; roll back and toast on error. */
  const commitMove = async ({ occ, newStart, newDuration }: MoveRequest) => {
    if (occ.source === 'external') return;
    let scope: Scope = 'this';
    if (occ.recurring && requestScope) {
      const s = await requestScope(occ);
      if (!s) return;
      scope = s;
    }
    const before = qc.getQueryData<Occurrence[]>(rangeKey);
    const dur = newDuration ?? occ.durationMin;
    qc.setQueryData<Occurrence[]>(rangeKey, (list) =>
      (list ?? []).map((o) =>
        o.blockId === occ.blockId && o.occurrenceStart === occ.occurrenceStart
          ? { ...o, start: newStart, durationMin: dur, end: new Date(Date.parse(newStart) + dur * 60000).toISOString() }
          : o,
      ),
    );
    try {
      await call('schedule.moveOccurrence', {
        blockId: occ.blockId,
        occurrenceStart: occ.occurrenceStart,
        newStart,
        ...(newDuration ? { newDuration } : {}),
        scope,
      });
    } catch (err) {
      qc.setQueryData(rangeKey, before);
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      await qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('schedule.') });
    }
  };

  const onDragStart = (e: DragStartEvent) => setDragging(String(e.active.id));
  const onDragEnd = (e: DragEndEvent) => {
    setDragging(null);
    const p = e.active.data.current?.placement as Placement | undefined;
    const over = e.over?.data.current as { day: string } | undefined;
    if (!p || !over) return;
    const newStart = dropTarget(geometry, tz, p.occ, over.day, e.delta.y);
    if (newStart === p.occ.start) return;
    void commitMove({ occ: p.occ, newStart });
  };

  return (
    <DndContext
      sensors={sensors}
      collisionDetection={pointerWithin}
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
      onDragCancel={() => setDragging(null)}
    >
      <WeekGrid
        geometry={geometry}
        today={today}
        renderCell={(day, lane, row, style, key) => <Cell key={key} id={key} style={style} data={{ day, lane, row }} />}
      >
        <BlocksLayer
          g={geometry}
          tz={tz}
          occurrences={occurrences}
          categories={categories}
          conflicts={conflicts}
          onCycle={onCycle}
          wrap={(p, content, style) => (
            <DraggableBlock
              key={p.key}
              p={p}
              content={content}
              style={style}
              dragging={dragging === p.key}
              onResize={(o, d) => void commitMove({ occ: o, newStart: o.start, newDuration: d })}
            />
          )}
        />
      </WeekGrid>
    </DndContext>
  );
}

export function describeSlot(o: Occurrence, tz: string): string {
  return `${zoned(o.start, tz).date} ${timeRange(o.start, o.durationMin, tz)}`;
}
