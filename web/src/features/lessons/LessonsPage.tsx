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
} from '@dnd-kit/core';
import { useState } from 'react';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Card, SelectField, studentColors } from '../../components';
import { CollegePrepBadge } from '../../components/CollegePrepBadge';
import { CountsTowardChips, linksOf, useCourseLinks, type CourseLink } from '../../components/CountsToward';
import { t } from '../../i18n';
import type { Board, Course, LessonView } from '../gradebook/types';
import './lessons.css';

type Column = 'planned' | 'in_progress' | 'done';
const COLUMNS: { status: Column; key: keyof Board; label: string }[] = [
  { status: 'planned', key: 'todo', label: 'To do' },
  { status: 'in_progress', key: 'inProgress', label: 'In progress' },
  { status: 'done', key: 'done', label: 'Done' },
];

function LessonCard({
  lesson,
  onMove,
  tint,
  prep,
  toward,
}: {
  lesson: LessonView;
  onMove: (l: LessonView, s: Column) => void;
  tint: string;
  prep: boolean;
  /** The course's "Counts toward" links for this child (guardians only). */
  toward: CourseLink[];
}) {
  const { setNodeRef, listeners, attributes, isDragging } = useDraggable({ id: lesson.id, data: { lesson } });
  const others = COLUMNS.filter((c) => c.status !== lesson.status);
  return (
    <div
      ref={setNodeRef}
      {...listeners}
      {...attributes}
      role="group"
      aria-roledescription={t('lessons.cardRole')}
      aria-label={lesson.title}
      className="lesson-card"
      style={{ opacity: isDragging ? 0.45 : 1, background: tint }}
      data-lesson={lesson.id}
    >
      <span className="title">{lesson.title}</span>
      <span className="muted small">
        {lesson.courseTitle} <CollegePrepBadge show={prep} /> <CountsTowardChips links={toward} /> · {lesson.unitTitle}
      </span>
      <div className="row">
        {others.map((c) => (
          <Button
            key={c.status}
            size="small"
            onPointerDown={(e) => e.stopPropagation()}
            onMouseDown={(e) => e.stopPropagation()}
            onClick={() => onMove(lesson, c.status)}
            aria-label={t('lessons.moveTo', { title: lesson.title, column: c.label })}
          >
            {t('lessons.moveShort', { column: c.label })}
          </Button>
        ))}
      </div>
    </div>
  );
}

function ColumnView({
  col,
  items,
  onMove,
  tint,
  prep,
  towardOf,
}: {
  col: (typeof COLUMNS)[number];
  items: LessonView[];
  onMove: (l: LessonView, s: Column) => void;
  tint: string;
  /** Ids of the college-prep courses. */
  prep: Set<string>;
  /** A course's "Counts toward" links for this child. */
  towardOf: (courseId: string) => CourseLink[];
}) {
  const { setNodeRef, isOver } = useDroppable({ id: col.status, data: { status: col.status } });
  return (
    <section
      ref={setNodeRef}
      aria-label={col.label}
      className={isOver ? 'lesson-col over' : 'lesson-col'}
      data-col={col.status}
    >
      <h2>
        {col.label} <span className="muted">· {items.length}</span>
      </h2>
      {items.map((l) => (
        <LessonCard
          key={l.id}
          lesson={l}
          onMove={onMove}
          tint={tint}
          prep={prep.has(l.courseId)}
          toward={towardOf(l.courseId)}
        />
      ))}
    </section>
  );
}

export function LessonsPage() {
  const students = useCommand<Student[]>('student.list', {});
  const [picked, setPicked] = useState<string | null>(null);
  const [courseId, setCourseId] = useState('');
  const student = (students.data ?? []).find((s) => s.id === picked) ?? students.data?.[0];
  const courses = useCommand<Course[]>('course.list', { studentId: student?.id }, { enabled: !!student });
  const board = useCommand<Board>(
    'lesson.board',
    { studentId: student?.id, courseId: courseId || null },
    { enabled: !!student },
  );
  const setStatus = useMutationCommand('lesson.setStatus', ['lesson.', 'today.']);
  const sensors = useSensors(
    useSensor(MouseSensor, { activationConstraint: { distance: 4 } }),
    useSensor(TouchSensor, { activationConstraint: { delay: 150, tolerance: 6 } }),
  );
  const move = (l: LessonView, status: Column) => {
    if (l.status !== status) setStatus.mutate({ id: l.id, status });
  };
  const onDragEnd = (e: DragEndEvent) => {
    const l = e.active.data.current?.lesson as LessonView | undefined;
    const status = e.over?.data.current?.status as Column | undefined;
    if (l && status) move(l, status);
  };
  const tint = studentColors(student?.color ?? 'blue').tint;
  const prep = new Set((courses.data ?? []).filter((c) => c.collegePrep).map((c) => c.id));
  // "Counts toward" chips for this child's courses (guardians only; nothing is fetched otherwise).
  const courseLinks = useCourseLinks();
  const towardOf = (id: string) => linksOf(courseLinks, id, student?.id);
  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">{t('lessons.eyebrow')}</span>
          <h1>{t('lessons.title')}</h1>
        </div>
        <div className="row">
          <div className="row" role="group" aria-label={t('gradebook.student')}>
            {(students.data ?? []).map((s) => (
              <Button
                key={s.id}
                aria-pressed={s.id === student?.id}
                variant={s.id === student?.id ? 'primary' : 'secondary'}
                onClick={() => setPicked(s.id)}
              >
                {s.displayName}
              </Button>
            ))}
          </div>
          <div style={{ minWidth: 200 }}>
            <SelectField label={t('lessons.course')} value={courseId} onChange={(e) => setCourseId(e.target.value)}>
              <option value="">{t('lessons.allCourses')}</option>
              {(courses.data ?? []).map((c) => (
                <option key={c.id} value={c.id}>
                  {c.title}
                </option>
              ))}
            </SelectField>
          </div>
          <CollegePrepBadge show={!!courseId && prep.has(courseId)} />
          <CountsTowardChips links={courseId ? towardOf(courseId) : []} />
        </div>
      </header>
      <Card as="div">
        <DndContext sensors={sensors} collisionDetection={pointerWithin} onDragEnd={onDragEnd}>
          <div className="lesson-board">
            {COLUMNS.map((c) => (
              <ColumnView
                key={c.status}
                col={c}
                items={board.data?.[c.key] ?? []}
                onMove={move}
                tint={tint}
                prep={prep}
                towardOf={towardOf}
              />
            ))}
          </div>
        </DndContext>
      </Card>
    </main>
  );
}
