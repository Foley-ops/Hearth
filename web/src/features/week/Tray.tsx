import { useDraggable } from '@dnd-kit/core';
import type { Student } from '../../api/types';
import { Card, studentColors } from '../../components';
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

function Item({ item, student }: { item: TrayItem; student?: Student }) {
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
    </div>
  );
}

export function Tray({ items, students }: { items: TrayItem[]; students: Student[] }) {
  return (
    <Card
      title={t('week.unscheduled')}
      actions={<span className="muted small">{t('week.items', { n: items.length })}</span>}
    >
      {items.map((i) => (
        <Item key={trayKey(i)} item={i} student={students.find((s) => s.id === i.studentId)} />
      ))}
      {items.length === 0 && (
        <p className="muted" style={{ margin: 0, fontSize: 13 }}>
          {t('week.trayEmpty')}
        </p>
      )}
    </Card>
  );
}
