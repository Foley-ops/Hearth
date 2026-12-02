import { useId, useState, type FormEvent } from 'react';
import type { ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { studentMeta } from '../../app/GuardianShell';
import { Avatar, Button, Card, Checkbox, Dialog, Field, studentColors, useToast } from '../../components';
import { t } from '../../i18n';
import { useSession } from '../../app/session';
import { StudentProgressOptions } from './StudentProgressOptions';
import { StudentReadingOptions } from '../a11y/AccessibilitySettings';
import type { Goal } from '../student/AboutMe';

const PALETTE = ['blue', 'amber', 'plum', 'teal'];

/** Whole years from `birthdate` (YYYY-MM-DD) to `today`. */
export function ageFrom(birthdate: string, today = new Date()): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(birthdate);
  if (!m) return null;
  const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
  let age = today.getFullYear() - y;
  const beforeBirthday = today.getMonth() + 1 < mo || (today.getMonth() + 1 === mo && today.getDate() < d);
  if (beforeBirthday) age -= 1;
  return age >= 0 ? age : null;
}

type Draft = {
  displayName: string;
  birthdate: string;
  gradeLabel: string;
  color: string;
  simplifiedMode: boolean;
  canSeeGrades: boolean;
  canSelfMark: boolean;
};

const empty: Draft = {
  displayName: '',
  birthdate: '',
  gradeLabel: '',
  color: '',
  simplifiedMode: false,
  canSeeGrades: true,
  canSelfMark: true,
};

function StudentForm({
  initial,
  onSave,
  onCancel,
  error,
  busy,
}: {
  initial: Draft;
  onSave: (d: Draft) => void;
  onCancel: () => void;
  error: string | null;
  busy: boolean;
}) {
  const [d, setD] = useState<Draft>(initial);
  const age = ageFrom(d.birthdate);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    onSave(d);
  };
  return (
    <form className="auth-form" onSubmit={submit}>
      <div className="form-grid">
        <Field
          label={t('students.name')}
          value={d.displayName}
          onChange={(e) => setD({ ...d, displayName: e.target.value })}
          required
        />
        <Field
          label={t('students.birthdate')}
          type="date"
          value={d.birthdate}
          onChange={(e) => setD({ ...d, birthdate: e.target.value })}
          hint={age === null ? t('students.ageHint') : t('students.age', { age })}
          required
        />
        <Field
          label={t('students.grade')}
          value={d.gradeLabel}
          onChange={(e) => setD({ ...d, gradeLabel: e.target.value })}
          placeholder="5th grade"
        />
      </div>
      <fieldset className="fieldset">
        <legend>{t('students.color')}</legend>
        <div className="palette">
          {PALETTE.map((c) => (
            <button
              key={c}
              type="button"
              aria-label={c}
              aria-pressed={d.color === c}
              style={{ background: studentColors(c).solid }}
              onClick={() => setD({ ...d, color: c })}
            />
          ))}
        </div>
      </fieldset>
      <Checkbox
        label={t('students.simplified')}
        checked={d.simplifiedMode}
        onChange={(e) => setD({ ...d, simplifiedMode: e.target.checked })}
      />
      <Checkbox
        label={t('students.canSeeGrades')}
        checked={d.canSeeGrades}
        onChange={(e) => setD({ ...d, canSeeGrades: e.target.checked })}
      />
      <Checkbox
        label={t('students.canSelfMark')}
        checked={d.canSelfMark}
        onChange={(e) => setD({ ...d, canSelfMark: e.target.checked })}
      />
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <div className="dialog-actions">
        <Button onClick={onCancel}>{t('common.cancel')}</Button>
        <Button type="submit" variant="primary" disabled={busy}>
          {t('common.save')}
        </Button>
      </div>
    </form>
  );
}

function PinDialog({ student, onClose }: { student: Student; onClose: () => void }) {
  const [pin, setPin] = useState('');
  const setPinCmd = useMutationCommand('student.setPin', ['student.', 'auth.']);
  const toast = useToast();
  return (
    <Dialog open title={t('students.setPinFor', { name: student.displayName })} onClose={onClose}>
      <form
        className="auth-form"
        onSubmit={(e) => {
          e.preventDefault();
          setPinCmd.mutate(
            { id: student.id, pin },
            {
              onSuccess: () => {
                toast.show(t('students.pinSaved', { name: student.displayName }));
                onClose();
              },
            },
          );
        }}
      >
        <Field
          label={t('students.pin')}
          inputMode="numeric"
          pattern="[0-9]*"
          maxLength={6}
          value={pin}
          onChange={(e) => setPin(e.target.value.replace(/\D/g, ''))}
          hint={t('students.pinHint')}
          error={setPinCmd.error?.message}
        />
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={pin.length < 4}>
            {t('students.savePin')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** Hosted mode: the link a tablet opens to show this household's student sign-in. */
export function StudentSignInLink() {
  const hosted = useSession().data?.hosted;
  const code = useCommand<{ code: string; path: string }>('household.signinCode', {}, { enabled: !!hosted });
  const rotate = useMutationCommand('household.signinCode', ['household.']);
  if (!hosted || !code.data) return null;
  const url = `${window.location.origin}${code.data.path}`;
  return (
    <Card title={t('students.signinLinkTitle')}>
      <p className="small muted">{t('students.signinLinkBody')}</p>
      <p>
        <code>{url}</code>
      </p>
      <Button size="small" onClick={() => rotate.mutate({ rotate: true })}>
        {t('students.signinLinkRotate')}
      </Button>
    </Card>
  );
}

/**
 * "Goals, in <name>'s words" (UI_SPEC_ADDENDUM_2 §7): what the child wrote on About me, read-only.
 * Only the child can change it, so there is no edit control here.
 */
export function StudentGoals({ student, timezone }: { student: Student; timezone?: string }) {
  const headId = useId();
  const got = useCommand<{ goal: Goal | null }>('goals.get', { studentId: student.id });
  if (!got.isSuccess) return null;
  const g = got.data.goal;
  const name = student.displayName;
  const wrote = !!g && (g.colleges.trim() !== '' || g.afterSchool.trim() !== '');
  return (
    <section className="student-goals" aria-labelledby={headId}>
      <h3 id={headId}>{t('students.goalsTitle', { name })}</h3>
      {wrote && g ? (
        <>
          {g.colleges.trim() !== '' && (
            <div className="goal">
              <span>{t('students.goalsColleges')}</span>
              <q>{g.colleges}</q>
            </div>
          )}
          {g.afterSchool.trim() !== '' && (
            <div className="goal">
              <span>{t('students.goalsAfter')}</span>
              <q>{g.afterSchool}</q>
            </div>
          )}
          <span className="written">
            {t('students.goalsWritten', {
              name,
              date: new Date(g.updatedAt).toLocaleDateString('en-US', {
                month: 'short',
                day: 'numeric',
                year: 'numeric',
                timeZone: timezone,
              }),
            })}
          </span>
        </>
      ) : (
        <p className="none">{t('students.goalsNone', { name })}</p>
      )}
    </section>
  );
}

export function StudentsSettings() {
  const me = useSession().data?.me;
  const isGuardian = me?.role === 'guardian';
  const list = useCommand<Student[]>('student.list', {});
  const create = useMutationCommand<Student>('student.create', ['student.', 'auth.']);
  const update = useMutationCommand<Student>('student.update', ['student.', 'auth.']);
  const [editing, setEditing] = useState<Student | 'new' | null>(null);
  const [pinFor, setPinFor] = useState<Student | null>(null);
  const [error, setError] = useState<string | null>(null);

  const save = (d: Draft) => {
    setError(null);
    const body = { ...d, gradeLabel: d.gradeLabel || null, color: d.color || undefined };
    const opts = {
      onSuccess: () => setEditing(null),
      onError: (e: ApiError) => setError(e.message),
    };
    if (editing === 'new') create.mutate(body, opts);
    else if (editing) update.mutate({ id: editing.id, ...body }, opts);
  };

  return (
    <>
      <StudentSignInLink />
      <StudentProgressOptions />
      <StudentReadingOptions />
      <Card
        title={t('students.title')}
        actions={
          <Button variant="primary" onClick={() => setEditing('new')}>
            {t('students.add')}
          </Button>
        }
      >
        <div className="settings-list">
          {(list.data ?? []).map((s) => (
            <div key={s.id} className="settings-row">
              <Avatar name={s.displayName} color={s.color} size={36} />
              <div className="who">
                <strong>{s.displayName}</strong>
                <span className="muted small">{studentMeta(s)}</span>
              </div>
              <div className="actions">
                <Button size="small" onClick={() => setPinFor(s)}>
                  {s.hasPin ? t('students.changePin') : t('students.setPin')}
                </Button>
                <Button size="small" onClick={() => setEditing(s)}>
                  {t('common.edit')}
                </Button>
              </div>
              {isGuardian && <StudentGoals student={s} timezone={me?.household?.timezone} />}
            </div>
          ))}
        </div>
        {editing && (
          <Dialog
            open
            title={editing === 'new' ? t('students.add') : t('students.editTitle', { name: editing.displayName })}
            onClose={() => setEditing(null)}
          >
            <StudentForm
              initial={
                editing === 'new'
                  ? empty
                  : {
                      displayName: editing.displayName,
                      birthdate: editing.birthdate,
                      gradeLabel: editing.gradeLabel ?? '',
                      color: editing.color,
                      simplifiedMode: editing.simplifiedMode,
                      canSeeGrades: editing.canSeeGrades,
                      canSelfMark: editing.canSelfMark,
                    }
              }
              onSave={save}
              onCancel={() => setEditing(null)}
              error={error}
              busy={create.isPending || update.isPending}
            />
          </Dialog>
        )}
        {pinFor && <PinDialog student={pinFor} onClose={() => setPinFor(null)} />}
      </Card>
    </>
  );
}
