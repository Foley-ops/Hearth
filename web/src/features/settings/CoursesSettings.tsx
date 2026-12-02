import { useEffect, useState, type FormEvent } from 'react';
import { AREAS, areaLabel } from '../../api/areas';
import { attachmentUrl, call, upload, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import {
  DESCRIPTION_MAX,
  LEVELS,
  MATERIALS_MAX,
  SYLLABUS_MAX,
  counterText,
  levelLabel,
  sizeText,
} from '../../api/levels';
import type { Student } from '../../api/types';
import { Button, Card, Checkbox, Dialog, Field, SelectField, TextAreaField, useToast } from '../../components';
import { CollegePrepBadge } from '../../components/CollegePrepBadge';
import { t } from '../../i18n';
import { SCHEME_LABEL } from '../gradebook/GradebookPage';
import type { Course, CourseRecord } from '../gradebook/types';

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
  level: string;
  collegePrep: boolean;
  description: string;
  syllabus: string;
  materials: string;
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
    level: c?.level ?? '',
    collegePrep: c?.collegePrep ?? false,
    // The record texts are not in list rows; an existing course's come from `course.get`.
    description: '',
    syllabus: '',
    materials: '',
  };
}

interface FileRow {
  id: string;
  mime: string;
  bytes: number;
  originalName: string | null;
}

/** A course's Files (COLLEGE_PREP §3.3): upload, list with name and size, remove. Guardians only. */
function CourseFiles({ courseId }: { courseId: string }) {
  const toast = useToast();
  const files = useCommand<FileRow[]>('attachment.list', { ownerType: 'course', ownerId: courseId });
  const fail = (err: unknown) => toast.show((err as ApiError).message, { tone: 'error' });
  return (
    <div className="course-files">
      <span className="course-files-label">{t('courses.files')}</span>
      {(files.data ?? []).map((f) => (
        <div key={f.id} className="course-file">
          <a href={attachmentUrl(f.id)} target="_blank" rel="noreferrer">
            {f.originalName ?? f.mime}
          </a>
          <span className="muted small">
            {sizeText(f.bytes)} ·{' '}
            <Button
              variant="link"
              size="small"
              aria-label={t('courses.removeFileNamed', { name: f.originalName ?? f.mime })}
              onClick={async () => {
                try {
                  await call('attachment.delete', { id: f.id });
                  await files.refetch();
                } catch (err) {
                  fail(err);
                }
              }}
            >
              {t('courses.removeFile')}
            </Button>
          </span>
        </div>
      ))}
      <label className="btn btn-small course-file-add">
        {t('courses.addFile')}
        <input
          className="visually-hidden"
          type="file"
          accept="image/*,application/pdf,text/plain"
          onChange={async (e) => {
            const input = e.target;
            const f = input.files?.[0];
            if (!f) return;
            try {
              await upload('course', courseId, f, f.name);
              await files.refetch();
            } catch (err) {
              fail(err);
            } finally {
              input.value = '';
            }
          }}
        />
      </label>
      <span className="muted small">{t('courses.wordAsPdf')}</span>
    </div>
  );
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
  const record = useCommand<CourseRecord>('course.get', { id: course?.id }, { enabled: !!course });
  const [d, setD] = useState<Draft>(draftOf(course));
  // An existing course's texts arrive with `course.get`; until then they are not sent, so a save
  // never wipes them (absent fields keep their stored value).
  const [textsLoaded, setTextsLoaded] = useState(!course);
  useEffect(() => {
    const r = record.data;
    if (!r || textsLoaded) return;
    setTextsLoaded(true);
    setD((x) => ({ ...x, description: r.description, syllabus: r.syllabus, materials: r.materials }));
  }, [record.data, textsLoaded]);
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
        level: d.level || null,
        collegePrep: d.collegePrep,
        ...(textsLoaded ? { description: d.description, syllabus: d.syllabus, materials: d.materials } : {}),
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
        <div className="form-grid">
          <SelectField
            label={t('courses.level')}
            value={d.level}
            onChange={(e) => setD({ ...d, level: e.target.value })}
          >
            <option value="">{t('courses.levelNone')}</option>
            {LEVELS.map((l) => (
              <option key={l} value={l}>
                {levelLabel(l)}
              </option>
            ))}
          </SelectField>
          <Checkbox
            label={t('courses.collegePrep')}
            checked={d.collegePrep}
            onChange={(e) => setD({ ...d, collegePrep: e.target.checked })}
          />
        </div>
        <details className="course-record">
          <summary>{t('courses.record')}</summary>
          <TextAreaField
            label={t('courses.description')}
            value={d.description}
            maxLength={DESCRIPTION_MAX}
            rows={4}
            disabled={!textsLoaded}
            hint={counterText(d.description, DESCRIPTION_MAX)}
            onChange={(e) => setD({ ...d, description: e.target.value })}
          />
          <TextAreaField
            label={t('courses.syllabus')}
            value={d.syllabus}
            maxLength={SYLLABUS_MAX}
            rows={6}
            disabled={!textsLoaded}
            hint={counterText(d.syllabus, SYLLABUS_MAX)}
            onChange={(e) => setD({ ...d, syllabus: e.target.value })}
          />
          <TextAreaField
            label={t('courses.materials')}
            value={d.materials}
            maxLength={MATERIALS_MAX}
            rows={4}
            disabled={!textsLoaded}
            hint={counterText(d.materials, MATERIALS_MAX)}
            onChange={(e) => setD({ ...d, materials: e.target.value })}
          />
          {course && <CourseFiles courseId={course.id} />}
        </details>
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
                <span className="course-title-line">
                  <strong>{c.title}</strong> <CollegePrepBadge show={!!c.collegePrep} />
                </span>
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
