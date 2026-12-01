import { useState, type FormEvent } from 'react';
import { AREAS, areaLabel } from '../../api/areas';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Card, Checkbox, Dialog, Field, SelectField } from '../../components';
import { t } from '../../i18n';
import { SCHEME_LABEL } from '../gradebook/GradebookPage';
import type { Course } from '../gradebook/types';

interface Subject {
  id: string;
  name: string;
  complianceSubjectsJson?: string;
  area?: string | null;
}

function complianceOf(s: Subject): string[] {
  try {
    return JSON.parse(s.complianceSubjectsJson ?? '[]') as string[];
  } catch {
    return [];
  }
}

/** The ten areas plus "No area" (value ''), for a subject's Area select. */
function AreaOptions() {
  return (
    <>
      <option value="">{t('courses.noArea')}</option>
      {AREAS.map((a) => (
        <option key={a} value={a}>
          {areaLabel(a)}
        </option>
      ))}
    </>
  );
}

interface Textbook {
  id: string;
  title: string;
}

type Draft = {
  title: string;
  subjectId: string;
  newSubject: string;
  newSubjectArea: string;
  gradeBand: string;
  gradingScheme: Course['gradingScheme'];
  weights: [string, string][];
  textbookId: string;
  studentIds: string[];
};

function draftOf(c: Course | null): Draft {
  return {
    title: c?.title ?? '',
    subjectId: c?.subjectId ?? '',
    newSubject: '',
    newSubjectArea: '',
    gradeBand: c?.gradeBand ?? '',
    gradingScheme: c?.gradingScheme ?? 'weighted',
    weights: c
      ? Object.entries(c.weights).map(([k, v]) => [k, String(v)])
      : [
          ['Test', '40'],
          ['Practice', '30'],
          ['Project', '30'],
        ],
    textbookId: c?.textbookId ?? '',
    studentIds: c?.studentIds ?? [],
  };
}

export function weightsSum(ws: [string, string][]): number {
  return ws.reduce((a, [, v]) => a + (Number(v) || 0), 0);
}

export function CourseEditor({ course, onClose }: { course: Course | null; onClose: () => void }) {
  const subjects = useCommand<Subject[]>('subject.list', {});
  const students = useCommand<Student[]>('student.list', {});
  const textbooks = useCommand<Textbook[]>('textbook.list', {}, { retry: false });
  const save = useMutationCommand(course ? 'course.update' : 'course.create', ['course.', 'gradebook.']);
  const createSubject = useMutationCommand<Subject>('subject.create', ['subject.']);
  const [d, setD] = useState<Draft>(draftOf(course));
  const sum = weightsSum(d.weights);
  const weightError =
    d.gradingScheme === 'weighted' && Math.abs(sum - 100) > 0.001 ? t('courses.weightsSum', { sum }) : null;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (weightError) return;
    let subjectId = d.subjectId || null;
    if (d.subjectId === '__new' && d.newSubject.trim()) {
      subjectId = (await createSubject.mutateAsync({ name: d.newSubject, area: d.newSubjectArea || null })).id;
    }
    save.mutate(
      {
        ...(course ? { id: course.id } : {}),
        title: d.title,
        subjectId: subjectId === '__new' ? null : subjectId,
        gradeBand: d.gradeBand || null,
        gradingScheme: d.gradingScheme,
        weights:
          d.gradingScheme === 'weighted'
            ? Object.fromEntries(d.weights.filter(([k]) => k.trim()).map(([k, v]) => [k.trim(), Number(v)]))
            : {},
        textbookId: d.textbookId || null,
        studentIds: d.studentIds,
      },
      { onSuccess: onClose },
    );
  };

  return (
    <Dialog open title={course ? t('courses.edit', { name: course.title }) : t('courses.new')} onClose={onClose}>
      <form className="auth-form" onSubmit={submit}>
        <Field
          label={t('courses.titleField')}
          value={d.title}
          onChange={(e) => setD({ ...d, title: e.target.value })}
          placeholder="Math 5"
        />
        <div className="form-grid">
          <SelectField
            label={t('courses.subject')}
            value={d.subjectId}
            onChange={(e) => setD({ ...d, subjectId: e.target.value })}
          >
            <option value="">{t('courses.noSubject')}</option>
            {(subjects.data ?? []).map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
            <option value="__new">{t('courses.newSubject')}</option>
          </SelectField>
          {d.subjectId === '__new' && (
            <>
              <Field
                label={t('courses.newSubjectName')}
                value={d.newSubject}
                onChange={(e) => setD({ ...d, newSubject: e.target.value })}
              />
              <SelectField
                label={t('courses.area')}
                value={d.newSubjectArea}
                onChange={(e) => setD({ ...d, newSubjectArea: e.target.value })}
              >
                <AreaOptions />
              </SelectField>
            </>
          )}
          <Field
            label={t('courses.gradeBand')}
            value={d.gradeBand}
            onChange={(e) => setD({ ...d, gradeBand: e.target.value })}
            placeholder="5"
          />
          <SelectField
            label={t('courses.scheme')}
            value={d.gradingScheme}
            onChange={(e) => setD({ ...d, gradingScheme: e.target.value as Course['gradingScheme'] })}
          >
            {(Object.keys(SCHEME_LABEL) as Course['gradingScheme'][]).map((s) => (
              <option key={s} value={s}>
                {SCHEME_LABEL[s]}
              </option>
            ))}
          </SelectField>
          <SelectField
            label={t('courses.textbook')}
            value={d.textbookId}
            onChange={(e) => setD({ ...d, textbookId: e.target.value })}
          >
            <option value="">{t('courses.noTextbook')}</option>
            {(textbooks.data ?? []).map((b) => (
              <option key={b.id} value={b.id}>
                {b.title}
              </option>
            ))}
          </SelectField>
        </div>
        {d.gradingScheme === 'weighted' && (
          <fieldset className="fieldset">
            <legend>{t('courses.weights')}</legend>
            {d.weights.map(([k, v], i) => (
              <div key={i} className="form-grid">
                <Field
                  label={t('courses.category', { n: i + 1 })}
                  value={k}
                  onChange={(e) =>
                    setD({ ...d, weights: d.weights.map((w, j) => (j === i ? [e.target.value, w[1]] : w)) })
                  }
                />
                <Field
                  label={t('courses.percent', { n: i + 1 })}
                  type="number"
                  min={0}
                  max={100}
                  value={v}
                  onChange={(e) =>
                    setD({ ...d, weights: d.weights.map((w, j) => (j === i ? [w[0], e.target.value] : w)) })
                  }
                />
              </div>
            ))}
            <div className="row">
              <Button size="small" onClick={() => setD({ ...d, weights: [...d.weights, ['', '0']] })}>
                {t('courses.addCategory')}
              </Button>
              <span className={weightError ? 'error' : 'muted small'} role={weightError ? 'alert' : undefined}>
                {weightError ?? t('courses.total', { sum })}
              </span>
            </div>
          </fieldset>
        )}
        <fieldset className="fieldset">
          <legend>{t('courses.students')}</legend>
          <div className="row">
            {(students.data ?? []).map((s) => (
              <Checkbox
                key={s.id}
                label={s.displayName}
                checked={d.studentIds.includes(s.id)}
                onChange={(e) =>
                  setD({
                    ...d,
                    studentIds: e.target.checked ? [...d.studentIds, s.id] : d.studentIds.filter((x) => x !== s.id),
                  })
                }
              />
            ))}
          </div>
        </fieldset>
        {save.error && (
          <p className="error" role="alert">
            {save.error.message}
          </p>
        )}
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={!!weightError}>
            {t('common.save')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function SubjectRow({ subject }: { subject: Subject }) {
  const update = useMutationCommand<Subject>('subject.update', ['subject.']);
  const [area, setArea] = useState(subject.area ?? '');
  const compliance = complianceOf(subject);
  const save = (next: string) => {
    const before = area;
    setArea(next);
    update.mutate(
      { id: subject.id, name: subject.name, complianceSubjects: compliance, area: next || null },
      { onError: () => setArea(before) },
    );
  };
  return (
    <div className="settings-row">
      <div className="who">
        <strong>{subject.name}</strong>
        {compliance.length > 0 && (
          <span className="muted small">{compliance.map((c) => c.replace(/_/g, ' ')).join(', ')}</span>
        )}
      </div>
      <div className="actions">
        <SelectField
          label={t('courses.area')}
          aria-label={t('courses.areaFor', { name: subject.name })}
          value={area}
          onChange={(e) => save(e.target.value)}
          error={update.error?.message}
        >
          <AreaOptions />
        </SelectField>
      </div>
    </div>
  );
}

/** Settings → Courses → Subjects (UI_SPEC_ADDENDUM_2 §1): each subject's area, set by the guardian. */
function SubjectsCard() {
  const subjects = useCommand<Subject[]>('subject.list', {});
  return (
    <Card title={t('courses.subjectsTitle')}>
      <p className="small muted">{t('courses.subjectsNote')}</p>
      <div className="settings-list">
        {(subjects.data ?? []).map((s) => (
          <SubjectRow key={s.id} subject={s} />
        ))}
      </div>
    </Card>
  );
}

export function CoursesSettings() {
  const courses = useCommand<Course[]>('course.list', {});
  const [editing, setEditing] = useState<Course | 'new' | null>(null);
  return (
    <>
      <SubjectsCard />
      <Card
        title={t('courses.title')}
        actions={
          <Button variant="primary" onClick={() => setEditing('new')}>
            {t('courses.new')}
          </Button>
        }
      >
        <div className="settings-list">
          {(courses.data ?? []).map((c) => (
            <div key={c.id} className="settings-row">
              <div className="who">
                <strong>{c.title}</strong>
                <span className="muted small">{SCHEME_LABEL[c.gradingScheme]}</span>
              </div>
              <div className="actions">
                <Button size="small" onClick={() => setEditing(c)} aria-label={t('courses.edit', { name: c.title })}>
                  {t('common.edit')}
                </Button>
              </div>
            </div>
          ))}
        </div>
        {editing && <CourseEditor course={editing === 'new' ? null : editing} onClose={() => setEditing(null)} />}
      </Card>
    </>
  );
}
