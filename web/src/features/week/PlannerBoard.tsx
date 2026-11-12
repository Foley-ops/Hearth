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
import { clock, longDate, minutesOfDay, timeRange, zoned, zonedToUtc } from '../../lib/time';
import type { Category } from '../settings/CategoriesSettings';
import { BlocksLayer, type Placement } from './Blocks';
import { ROW_H, SLOT_MIN, TIME_COL, WeekGrid, type GridGeometry } from './WeekGrid';

/** A block picked up with the keyboard: offsets in days, 30-minute rows, and its duration. */
export interface KeyMove {
  key: string;
  days: number;
  rows: number;
  dur: number;
}
import type { TrayItem } from './Tray';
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
  keyMove,
  onKeyDown,
  lanes,
  dayCount,
}: {
  p: Placement;
  content: ReactNode;
  style: CSSProperties;
  dragging: boolean;
  onResize: (o: Occurrence, newDuration: number) => void;
  /** Pending keyboard move for this block, if it is picked up. */
  keyMove: KeyMove | null;
  onKeyDown: (e: React.KeyboardEvent, p: Placement) => void;
  lanes: number;
  dayCount: number;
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
  const dur = keyMove ? keyMove.dur : preview;
  const height = dur === null ? style.height : (dur / SLOT_MIN) * ROW_H - 4;
  const { setNodeRef, listeners, attributes } = useDraggable({ id: p.key, data: { placement: p } });
  const shifted: CSSProperties = keyMove
    ? {
        top: (style.top as number) + keyMove.rows * ROW_H,
        left: `calc(${style.left} + (100% - ${TIME_COL}px) * ${keyMove.days * lanes} / ${lanes * dayCount})`,
      }
    : {};
  return (
    <div
      ref={setNodeRef}
      {...listeners}
      {...attributes}
      role="group"
      aria-roledescription={t('week.blockRole')}
      aria-label={p.occ.title}
      className={dragging ? 'block dragging' : keyMove ? 'block picked' : 'block'}
      style={{ ...style, ...shifted, height, pointerEvents: dragging ? 'none' : undefined }}
      onKeyDown={(e) => onKeyDown(e, p)}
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
  onAdopt,
  aside,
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
  onAdopt?: (o: Occurrence) => void;
  /** Side panels rendered inside the drag context (the Unscheduled tray drags onto the grid). */
  aside?: ReactNode;
}) {
  const qc = useQueryClient();
  const toast = useToast();
  const [dragging, setDragging] = useState<string | null>(null);
  const [keyMove, setKeyMove] = useState<KeyMove | null>(null);
  const [announce, setAnnounce] = useState('');
  const lanes = Math.max(1, geometry.students.length);

  const describe = (p: Placement, m: KeyMove) => {
    const day = geometry.days[p.dayIdx + m.days];
    const startMin = minutesOfDay(p.occ.start, tz) + m.rows * SLOT_MIN;
    return t('week.kbPosition', {
      title: p.occ.title,
      day: day ? longDate(day) : '',
      time: `${clock(startMin)}–${clock(startMin + m.dur)}`,
    });
  };

  /** Enter picks up / drops; arrows move by slot or day; Shift+arrows resize; Escape cancels. */
  const onBlockKey = (e: React.KeyboardEvent, p: Placement) => {
    const picked = keyMove?.key === p.key ? keyMove : null;
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if (!picked) {
        const m = { key: p.key, days: 0, rows: 0, dur: p.occ.durationMin };
        setKeyMove(m);
        setAnnounce(t('week.kbPicked', { title: p.occ.title }) + ' ' + describe(p, m));
        return;
      }
      setKeyMove(null);
      const day = geometry.days[p.dayIdx + picked.days];
      const newStart = zonedToUtc(day, minutesOfDay(p.occ.start, tz) + picked.rows * SLOT_MIN, tz);
      setAnnounce(t('week.kbDropped', { title: p.occ.title }) + ' ' + describe(p, picked));
      if (newStart !== p.occ.start || picked.dur !== p.occ.durationMin) {
        void commitMove({
          occ: p.occ,
          newStart,
          ...(picked.dur !== p.occ.durationMin ? { newDuration: picked.dur } : {}),
        });
      }
      return;
    }
    if (!picked) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      setKeyMove(null);
      setAnnounce(t('week.kbCancelled', { title: p.occ.title }));
      return;
    }
    const startMin = minutesOfDay(p.occ.start, tz);
    let next = { ...picked };
    if (e.shiftKey && e.key === 'ArrowDown') next.dur += SLOT_MIN;
    else if (e.shiftKey && e.key === 'ArrowUp') next.dur = Math.max(SLOT_MIN, next.dur - SLOT_MIN);
    else if (e.key === 'ArrowDown') next.rows += 1;
    else if (e.key === 'ArrowUp') next.rows -= 1;
    else if (e.key === 'ArrowRight') next.days += 1;
    else if (e.key === 'ArrowLeft') next.days -= 1;
    else return;
    e.preventDefault();
    const dayIdx = p.dayIdx + next.days;
    const s = startMin + next.rows * SLOT_MIN;
    if (dayIdx < 0 || dayIdx >= geometry.days.length || s < geometry.dayStartMin || s + next.dur > geometry.dayEndMin)
      next = picked;
    setKeyMove(next);
    setAnnounce(describe(p, next));
  };
  const sensors = useSensors(
    useSensor(MouseSensor, { activationConstraint: { distance: 4 } }),
    useSensor(TouchSensor, { activationConstraint: { delay: 150, tolerance: 6 } }),
  );

  /** Put a moved occurrence back where it was (visually identical calendar). */
  const undoMove = async (occ: Occurrence, newStart: string, scope: Scope, newBlockId?: string) => {
    const delta = Date.parse(newStart) - Date.parse(occ.start);
    const shifted = new Date(Date.parse(occ.occurrenceStart) + delta).toISOString().replace(/\.\d{3}Z$/, 'Z');
    const back = { newStart: occ.start, newDuration: occ.durationMin };
    let req: Record<string, unknown>;
    if (!occ.recurring) req = { blockId: occ.blockId, occurrenceStart: newStart, scope: 'all', ...back };
    else if (scope === 'this')
      req = { blockId: occ.blockId, occurrenceStart: occ.occurrenceStart, scope: 'this', ...back };
    else if (scope === 'all') req = { blockId: occ.blockId, occurrenceStart: shifted, scope: 'all', ...back };
    else req = { blockId: newBlockId ?? occ.blockId, occurrenceStart: newStart, scope: 'all', ...back };
    try {
      await call('schedule.moveOccurrence', req);
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
    await qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('schedule.') });
  };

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
      const moved = await call<{ id: string }>('schedule.moveOccurrence', {
        blockId: occ.blockId,
        occurrenceStart: occ.occurrenceStart,
        newStart,
        ...(newDuration ? { newDuration } : {}),
        scope,
      });
      toast.show(t('week.moved', { title: occ.title }), {
        action: { label: t('common.undo'), onClick: () => void undoMove(occ, newStart, scope, moved?.id) },
      });
    } catch (err) {
      qc.setQueryData(rangeKey, before);
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      await qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('schedule.') });
    }
  };

  /** Dropping a tray item creates a block linked to it, in the item's student lane. */
  const placeTrayItem = async (item: TrayItem, day: string, row: number) => {
    const category = categories.find((c) => c.studentId === item.studentId && c.kind === 'academic');
    if (!category) return;
    try {
      await call('schedule.createBlock', {
        title: item.title,
        categoryId: category.id,
        startAt: zonedToUtc(day, geometry.dayStartMin + row * SLOT_MIN, tz),
        durationMin: item.minutes,
        studentIds: [item.studentId],
        ...(item.kind === 'lesson' ? { lessonId: item.id } : { assignmentId: item.id }),
      });
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      await qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('schedule.') });
    }
  };

  const onDragStart = (e: DragStartEvent) => setDragging(String(e.active.id));
  const onDragEnd = (e: DragEndEvent) => {
    setDragging(null);
    const tray = e.active.data.current?.tray as TrayItem | undefined;
    if (tray) {
      const cell = e.over?.data.current as { day: string; row: number } | undefined;
      if (cell) void placeTrayItem(tray, cell.day, cell.row);
      return;
    }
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
      <div className="week-layout">
        <WeekGrid
          geometry={geometry}
          today={today}
          renderCell={(day, lane, row, style, key) => (
            <Cell key={key} id={key} style={style} data={{ day, lane, row }} />
          )}
        >
          <BlocksLayer
            g={geometry}
            tz={tz}
            occurrences={occurrences}
            categories={categories}
            conflicts={conflicts}
            onCycle={onCycle}
            onAdopt={onAdopt}
            wrap={(p, content, style) => (
              <DraggableBlock
                key={p.key}
                p={p}
                content={content}
                style={style}
                dragging={dragging === p.key}
                onResize={(o, d) => void commitMove({ occ: o, newStart: o.start, newDuration: d })}
                keyMove={keyMove?.key === p.key ? keyMove : null}
                onKeyDown={onBlockKey}
                lanes={lanes}
                dayCount={geometry.days.length}
              />
            )}
          />
        </WeekGrid>
        {aside}
      </div>
      <div className="visually-hidden" role="status" aria-live="assertive">
        {announce}
      </div>
    </DndContext>
  );
}

export function describeSlot(o: Occurrence, tz: string): string {
  return `${zoned(o.start, tz).date} ${timeRange(o.start, o.durationMin, tz)}`;
}
