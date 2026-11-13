import { useState } from 'react';
import type { Student } from '../../api/types';
import { Button, Checkbox, Dialog, Field, TextAreaField } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import { addDays } from '../../lib/time';

/** The planning features started from "Plan with AI" with a form (S324 project; S325 and S326 add
 * their kinds here). */
export type PlanKind = 'project';

/** The longest range a plan may span, after its first day (the server's rule too). */
const MAX_SPAN_DAYS = 90;
const MAX_STUDENTS = 4;
const MAX_IDEA = 500;

/** Whole days from `a` to `b` (`YYYY-MM-DD`). */
function daysBetween(a: string, b: string): number {
  return Math.round((Date.parse(`${b}T00:00:00Z`) - Date.parse(`${a}T00:00:00Z`)) / 86_400_000);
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
  const active = students.filter((s) => !s.archived);
  const [picked, setPicked] = useState<string[]>(() => active.slice(0, MAX_STUDENTS).map((s) => s.id));
  const [idea, setIdea] = useState('');
  const [from, setFrom] = useState(monday);
  const [to, setTo] = useState(addDays(monday, 27));
  const span = from && to ? daysBetween(from, to) : NaN;
  const fromError = from && from < today ? t('week.fromPast') : undefined;
  const toError = Number.isFinite(span) && (span < 0 || span > MAX_SPAN_DAYS) ? t('week.rangeError') : undefined;
  const studentsError = picked.length > MAX_STUDENTS ? t('week.studentsMax') : undefined;
  const studentIds = active.filter((s) => picked.includes(s.id)).map((s) => s.id);
  const ready =
    kind === 'project' &&
    idea.trim().length >= 3 &&
    studentIds.length > 0 &&
    !studentsError &&
    !!from &&
    !!to &&
    !fromError &&
    !toError;
  return (
    <Dialog
      open
      title={t('week.projectTitle')}
      onClose={onClose}
      actions={<Button onClick={onClose}>{t('common.close')}</Button>}
    >
      <div className="stack">
        <p className="small muted">{t('week.projectHint')}</p>
        <TextAreaField
          label={t('week.projectIdea')}
          value={idea}
          maxLength={MAX_IDEA}
          rows={3}
          onChange={(e) => setIdea(e.target.value)}
        />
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
          {studentsError && (
            <p className="small error" role="alert">
              {studentsError}
            </p>
          )}
        </fieldset>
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
          input={{ idea: idea.trim(), studentIds, from, to }}
          label={t('week.projectGo')}
          variant="primary"
          size="normal"
          disabled={!ready}
        />
      </div>
    </Dialog>
  );
}
