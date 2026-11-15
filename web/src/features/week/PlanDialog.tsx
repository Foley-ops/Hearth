import { useState } from 'react';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Checkbox, Dialog, Field, SelectField, TextAreaField } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { AiPrivacyHint } from '../../components/ai/AiPrivacyHint';
import { t } from '../../i18n';
import { addDays, parseHm } from '../../lib/time';

/** The planning features started from "Plan with AI" with a form (S324 project, S325 unit study,
 * S326 outing, S345 rhythm helper). */
export type PlanKind = 'project' | 'unit' | 'outing' | 'rhythm';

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
  rhythm: 'week.rhythmTitle',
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

/** One dialog for the "Plan with AI" forms (S324 to S326, S345 rhythm helper): the fields of its
 * kind and a shared students list. The answer waits in the guardian's drafts inbox; nothing changes until a guardian accepts it. */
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
      {kind === 'rhythm' && <RhythmFields students={students} />}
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

/** The weekday codes a rhythm may be for (the server's `parse_weekday_code`). */
const RHYTHM_DAYS = ['MO', 'TU', 'WE', 'TH', 'FR', 'SA', 'SU'];
/** The shortest day a rhythm is for, in minutes (the server's rule too). */
const MIN_DAY = 60;
const MAX_NOTES = 500;

/** "08:00" as the server's messages say it: "8:00", "15:00". */
const hm24 = (hm: string) => hm.replace(/^0(\d)/, '$1');

/** A time window the guardian may tick (a co-op, a quiet time): whether it is on, and its times. */
function useWindow(start: string, end: string) {
  const [on, setOn] = useState(false);
  const [from, setFrom] = useState(start);
  const [to, setTo] = useState(end);
  return { on, setOn, from, setFrom, to, setTo };
}

/** A day rhythm: the day it is for, its hours inside the household's school day, a co-op the family
 * goes to, a nap or quiet time, the students and the guardian's notes (S345). The rhythm waits in the
 * drafts inbox; accepting saves it under Day rhythms, ready to apply. */
function RhythmFields({ students }: { students: Student[] }) {
  const picker = useStudentPicker(students);
  const household = useCommand<{ dayStart: string; dayEnd: string }>('household.get', {});
  const [weekday, setWeekday] = useState('');
  const [start, setStart] = useState<string | null>(null);
  const [end, setEnd] = useState<string | null>(null);
  const coop = useWindow('09:00', '12:00');
  const nap = useWindow('13:00', '14:30');
  const [notes, setNotes] = useState('');
  const school = household.data;
  const dayStart = start ?? school?.dayStart ?? '';
  const dayEnd = end ?? school?.dayEnd ?? '';
  // On the field the server names: the start when it is outside the school day, else the end.
  const dayMessage = school
    ? t('week.rhythmTimeError', { start: hm24(school.dayStart), end: hm24(school.dayEnd) })
    : '';
  const startError =
    school && (!dayStart || parseHm(dayStart) < parseHm(school.dayStart) || parseHm(dayStart) > parseHm(school.dayEnd))
      ? dayMessage
      : undefined;
  const endError =
    school &&
    !startError &&
    (!dayEnd || parseHm(dayEnd) > parseHm(school.dayEnd) || parseHm(dayEnd) - parseHm(dayStart) < MIN_DAY)
      ? dayMessage
      : undefined;
  const timeError = startError ?? endError;
  const outside = (w: { from: string; to: string }) =>
    !w.from ||
    !w.to ||
    parseHm(w.from) < parseHm(dayStart) ||
    parseHm(w.from) >= parseHm(w.to) ||
    parseHm(w.to) > parseHm(dayEnd);
  const coopDayError = coop.on && !weekday ? t('week.rhythmCoopDay') : undefined;
  const coopError = coop.on && outside(coop) ? t('week.rhythmWindowError') : undefined;
  const napError = nap.on && outside(nap) ? t('week.rhythmWindowError') : undefined;
  const ready = !!school && picker.ok && !timeError && !coopDayError && !coopError && !napError;
  const input = {
    studentIds: picker.studentIds,
    dayStart,
    dayEnd,
    ...(weekday ? { weekday } : {}),
    ...(coop.on ? { coop: { start: coop.from, end: coop.to } } : {}),
    ...(nap.on ? { nap: { start: nap.from, end: nap.to } } : {}),
    ...(notes.trim() ? { constraints: notes.trim() } : {}),
  };
  const bounds = school ? { min: school.dayStart, max: school.dayEnd, step: 300 } : { step: 300 };
  return (
    <div className="stack">
      <p className="small muted">{t('week.rhythmHint')}</p>
      <SelectField
        label={t('week.rhythmDay')}
        value={weekday}
        error={coopDayError}
        onChange={(e) => setWeekday(e.target.value)}
      >
        <option value="">{t('week.rhythmAnyDay')}</option>
        {RHYTHM_DAYS.map((d) => (
          <option key={d} value={d}>
            {t(`week.rhythmDays.${d}`)}
          </option>
        ))}
      </SelectField>
      <div className="row wrap">
        <Field
          label={t('week.rhythmStart')}
          type="time"
          value={dayStart}
          {...bounds}
          onChange={(e) => setStart(e.target.value)}
          error={startError}
        />
        <Field
          label={t('week.rhythmEnd')}
          type="time"
          value={dayEnd}
          {...bounds}
          onChange={(e) => setEnd(e.target.value)}
          error={endError}
        />
      </div>
      <Checkbox label={t('week.rhythmCoop')} checked={coop.on} onChange={(e) => coop.setOn(e.target.checked)} />
      {coop.on && (
        <div className="row wrap">
          <Field
            label={t('week.rhythmCoopFrom')}
            type="time"
            value={coop.from}
            step={300}
            onChange={(e) => coop.setFrom(e.target.value)}
          />
          <Field
            label={t('week.rhythmCoopTo')}
            type="time"
            value={coop.to}
            step={300}
            onChange={(e) => coop.setTo(e.target.value)}
            error={coopError}
          />
        </div>
      )}
      <Checkbox label={t('week.rhythmNap')} checked={nap.on} onChange={(e) => nap.setOn(e.target.checked)} />
      {nap.on && (
        <div className="row wrap">
          <Field
            label={t('week.rhythmNapFrom')}
            type="time"
            value={nap.from}
            step={300}
            onChange={(e) => nap.setFrom(e.target.value)}
          />
          <Field
            label={t('week.rhythmNapTo')}
            type="time"
            value={nap.to}
            step={300}
            onChange={(e) => nap.setTo(e.target.value)}
            error={napError}
          />
        </div>
      )}
      {picker.field}
      <TextAreaField
        label={t('week.rhythmNotes')}
        value={notes}
        maxLength={MAX_NOTES}
        rows={3}
        hint={<AiPrivacyHint text={notes} before={t('week.rhythmNotesHint')} />}
        onChange={(e) => setNotes(e.target.value)}
      />
      <AiAction
        feature="rhythm_helper"
        input={input}
        label={t('week.rhythmGo')}
        variant="primary"
        size="normal"
        disabled={!ready}
      />
    </div>
  );
}
