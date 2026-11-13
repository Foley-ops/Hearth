import { useState } from 'react';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Checkbox, Dialog, Field, SelectField, TextAreaField } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import { addDays } from '../../lib/time';

/** The planning features started from "Plan with AI" with a form (S324 project, S325 unit study,
 * S326 outing). */
export type PlanKind = 'project' | 'unit' | 'outing';

/** The longest range a plan may span, after its first day (the server's rule too). */
const MAX_SPAN_DAYS = 90;
const MAX_STUDENTS = 4;
const MAX_IDEA = 500;
const MAX_THEME = 200;
/** A unit study runs 1 to 6 weeks (the server's rule too); two by default. */
const UNIT_WEEKS = [1, 2, 3, 4, 5, 6];
const MAX_PLACE = 120;
/** An outing may be from 30 days ago (a page for a recent one) to a year ahead (the server's rule too). */
const OUTING_PAST_DAYS = 30;
const OUTING_AHEAD_DAYS = 365;

const TITLES: Record<PlanKind, string> = {
  project: 'week.projectTitle',
  unit: 'week.unitTitle',
  outing: 'week.outingTitle',
};

/** A household book as `book.list` returns it (only what the form shows). */
interface BookOption {
  id: string;
  title: string;
  authors: string | null;
}

/** Whole days from `a` to `b` (`YYYY-MM-DD`). */
function daysBetween(a: string, b: string): number {
  return Math.round((Date.parse(`${b}T00:00:00Z`) - Date.parse(`${a}T00:00:00Z`)) / 86_400_000);
}

/** The shared students checklist: active students, the first four ticked. */
function useStudentPicker(students: Student[]) {
  const active = students.filter((s) => !s.archived);
  const [picked, setPicked] = useState<string[]>(() => active.slice(0, MAX_STUDENTS).map((s) => s.id));
  const error = picked.length > MAX_STUDENTS ? t('week.studentsMax') : undefined;
  const studentIds = active.filter((s) => picked.includes(s.id)).map((s) => s.id);
  const field = (
    <fieldset className="fieldset">
      <legend>{t('week.students')}</legend>
      <div className="row wrap">
        {active.map((s) => (
          <Checkbox
            key={s.id}
            label={s.displayName}
            checked={picked.includes(s.id)}
            onChange={(e) => setPicked(e.target.checked ? [...picked, s.id] : picked.filter((x) => x !== s.id))}
          />
        ))}
      </div>
      {error && (
        <p className="small error" role="alert">
          {error}
        </p>
      )}
    </fieldset>
  );
  return { studentIds, ok: studentIds.length > 0 && !error, field };
}

/** One dialog for the "Plan with AI" forms: the fields of its kind and a shared students list. The
 * answer waits in the guardian's drafts inbox; nothing changes until a guardian accepts it. */
export function PlanDialog({
  kind,
  monday,
  today,
  students,
  onClose,
}: {
  kind: PlanKind;
  /** The week being planned (the default first day). */
  monday: string;
  today: string;
  students: Student[];
  onClose: () => void;
}) {
  return (
    <Dialog
      open
      title={t(TITLES[kind])}
      onClose={onClose}
      actions={<Button onClick={onClose}>{t('common.close')}</Button>}
    >
      {kind === 'project' && <ProjectFields monday={monday} today={today} students={students} />}
      {kind === 'unit' && <UnitFields students={students} />}
      {kind === 'outing' && <OutingFields monday={monday} today={today} students={students} />}
    </Dialog>
  );
}

/** A project: the idea, the students and a date range (S324). */
function ProjectFields({ monday, today, students }: { monday: string; today: string; students: Student[] }) {
  const picker = useStudentPicker(students);
  const [idea, setIdea] = useState('');
  const [from, setFrom] = useState(monday);
  const [to, setTo] = useState(addDays(monday, 27));
  const span = from && to ? daysBetween(from, to) : NaN;
  const fromError = from && from < today ? t('week.fromPast') : undefined;
  const toError = Number.isFinite(span) && (span < 0 || span > MAX_SPAN_DAYS) ? t('week.rangeError') : undefined;
  const ready = idea.trim().length >= 3 && picker.ok && !!from && !!to && !fromError && !toError;
  return (
    <div className="stack">
      <p className="small muted">{t('week.projectHint')}</p>
      <TextAreaField
        label={t('week.projectIdea')}
        value={idea}
        maxLength={MAX_IDEA}
        rows={3}
        onChange={(e) => setIdea(e.target.value)}
      />
      {picker.field}
      <div className="row wrap">
        <Field
          label={t('week.from')}
          type="date"
          value={from}
          min={today}
          onChange={(e) => setFrom(e.target.value)}
          error={fromError}
        />
        <Field
          label={t('week.to')}
          type="date"
          value={to}
          min={from}
          onChange={(e) => setTo(e.target.value)}
          error={toError}
        />
      </div>
      <AiAction
        feature="project_plan"
        input={{ idea: idea.trim(), studentIds: picker.studentIds, from, to }}
        label={t('week.projectGo')}
        variant="primary"
        size="normal"
        disabled={!ready}
      />
    </div>
  );
}

/** A unit study: a theme or one of the household's reading books, the students and a length in
 * weeks (S325). Picking a book sends the book (its title and authors) instead of a theme. */
function UnitFields({ students }: { students: Student[] }) {
  const picker = useStudentPicker(students);
  const books = useCommand<BookOption[]>('book.list', { kind: 'reading' });
  const [theme, setTheme] = useState('');
  const [bookId, setBookId] = useState('');
  const [weeks, setWeeks] = useState(2);
  const topic = bookId ? { bookId } : { theme: theme.trim() };
  const ready = (bookId !== '' || theme.trim().length >= 3) && picker.ok;
  return (
    <div className="stack">
      <p className="small muted">{t('week.unitHint')}</p>
      <Field
        label={t('week.unitTheme')}
        value={theme}
        maxLength={MAX_THEME}
        disabled={bookId !== ''}
        hint={bookId ? t('week.unitThemeOff') : undefined}
        onChange={(e) => setTheme(e.target.value)}
      />
      <SelectField label={t('week.unitBook')} value={bookId} onChange={(e) => setBookId(e.target.value)}>
        <option value="">{t('week.unitNoBook')}</option>
        {(books.data ?? []).map((b) => (
          <option key={b.id} value={b.id}>
            {b.authors ? `${b.title} · ${b.authors}` : b.title}
          </option>
        ))}
      </SelectField>
      {picker.field}
      <SelectField label={t('week.unitWeeks')} value={String(weeks)} onChange={(e) => setWeeks(Number(e.target.value))}>
        {UNIT_WEEKS.map((n) => (
          <option key={n} value={n}>
            {n === 1 ? t('week.unitWeeksOne') : t('week.unitWeeksMany', { n })}
          </option>
        ))}
      </SelectField>
      <AiAction
        feature="unit_study"
        input={{ ...topic, studentIds: picker.studentIds, weeks }}
        label={t('week.unitGo')}
        variant="primary"
        size="normal"
        disabled={!ready}
      />
    </div>
  );
}

/** An outing: where, the day and the students going (S326). The plan and a portfolio page per
 * student wait in the drafts inbox. */
function OutingFields({ monday, today, students }: { monday: string; today: string; students: Student[] }) {
  const picker = useStudentPicker(students);
  const [place, setPlace] = useState('');
  const [on, setOn] = useState(monday);
  const min = addDays(today, -OUTING_PAST_DAYS);
  const max = addDays(today, OUTING_AHEAD_DAYS);
  const onError = on && (on < min || on > max) ? t('week.outingDateError') : undefined;
  const ready = place.trim().length >= 2 && !!on && !onError && picker.ok;
  return (
    <div className="stack">
      <p className="small muted">{t('week.outingHint')}</p>
      <Field
        label={t('week.outingPlace')}
        value={place}
        maxLength={MAX_PLACE}
        onChange={(e) => setPlace(e.target.value)}
      />
      <Field
        label={t('week.outingDate')}
        type="date"
        value={on}
        min={min}
        max={max}
        onChange={(e) => setOn(e.target.value)}
        error={onError}
      />
      {picker.field}
      <AiAction
        feature="outing_plan"
        input={{ place: place.trim(), on, studentIds: picker.studentIds }}
        label={t('week.outingGo')}
        variant="primary"
        size="normal"
        disabled={!ready}
      />
    </div>
  );
}
