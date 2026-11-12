import { useDraggable } from '@dnd-kit/core';
import { useState } from 'react';
import type { Student } from '../../api/types';
import { Button, Card, Dialog, Field, SelectField, studentColors } from '../../components';
import { t } from '../../i18n';
import { dayName } from '../../lib/time';

export interface TrayItem {
  kind: 'lesson' | 'assignment';
  id: string;
  title: string;
  studentId: string;
  courseId: string;
  courseTitle: string;
  minutes: number;
  carriedFrom: string | null;
}

export const trayKey = (i: TrayItem) => `tray:${i.kind}:${i.id}`;

function Item({ item, student, onSchedule }: { item: TrayItem; student?: Student; onSchedule?: () => void }) {
  const { setNodeRef, listeners, attributes, isDragging } = useDraggable({ id: trayKey(item), data: { tray: item } });
  const c = studentColors(student?.color ?? 'blue');
  return (
    <div
      ref={setNodeRef}
      {...listeners}
      {...attributes}
      role="group"
      aria-roledescription={t('week.trayRole')}
      aria-label={item.title}
      className="tray-item"
      data-tray={item.id}
      style={{ background: c.tint, color: c.ink, opacity: isDragging ? 0.45 : 1 }}
    >
      <div className="top">
        <span>{item.title}</span>
        <span>{t('week.minutes', { n: item.minutes })}</span>
      </div>
      <span className="sub">
        {student?.displayName ?? ''}
        {item.carriedFrom ? ` · ${t('week.carriedFrom', { day: dayName(item.carriedFrom) })}` : ''}
      </span>
      {onSchedule && (
        <button
          type="button"
          className="btn btn-small tray-schedule"
          onPointerDown={(e) => e.stopPropagation()}
          onKeyDown={(e) => e.stopPropagation()}
          onClick={onSchedule}
        >
          {t('week.scheduleItem')} <span className="visually-hidden">{item.title}</span>
        </button>
      )}
    </div>
  );
}

/** Keyboard path for dragging: pick a day and a start time. */
function ScheduleDialog({
  item,
  days,
  onPlace,
  onClose,
}: {
  item: TrayItem;
  days: { value: string; label: string }[];
  onPlace: (item: TrayItem, day: string, startMin: number) => Promise<void>;
  onClose: () => void;
}) {
  const [day, setDay] = useState(days[0]?.value ?? '');
  const [time, setTime] = useState('09:00');
  return (
    <Dialog open title={t('week.scheduleTitle', { title: item.title })} onClose={onClose}>
      <form
        className="auth-form"
        onSubmit={async (e) => {
          e.preventDefault();
          const [h, m] = time.split(':').map(Number);
          await onPlace(item, day, h * 60 + m);
          onClose();
        }}
      >
        <SelectField label={t('week.day')} value={day} onChange={(e) => setDay(e.target.value)}>
          {days.map((d) => (
            <option key={d.value} value={d.value}>
              {d.label}
            </option>
          ))}
        </SelectField>
        <Field label={t('week.startTime')} type="time" value={time} onChange={(e) => setTime(e.target.value)} />
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary">
            {t('week.place')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

export function Tray({
  items,
  students,
  days = [],
  onPlace,
}: {
  items: TrayItem[];
  students: Student[];
  days?: { value: string; label: string }[];
  onPlace?: (item: TrayItem, day: string, startMin: number) => Promise<void>;
}) {
  const [placing, setPlacing] = useState<TrayItem | null>(null);
  return (
    <Card
      title={t('week.unscheduled')}
      actions={<span className="muted small">{t('week.items', { n: items.length })}</span>}
    >
      {items.map((i) => (
        <Item
          key={trayKey(i)}
          item={i}
          student={students.find((s) => s.id === i.studentId)}
          onSchedule={onPlace && days.length ? () => setPlacing(i) : undefined}
        />
      ))}
      {placing && onPlace && (
        <ScheduleDialog item={placing} days={days} onPlace={onPlace} onClose={() => setPlacing(null)} />
      )}
      {items.length === 0 && (
        <p className="muted" style={{ margin: 0, fontSize: 13 }}>
          {t('week.trayEmpty')}
        </p>
      )}
    </Card>
  );
}
