import { useQueries } from '@tanstack/react-query';
import { useEffect, useState, type FormEvent } from 'react';
import { AREAS, areaLabel } from '../../api/areas';

import { call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { useSession } from '../../app/session';
import { DESCRIPTION_MAX, LEVELS, MATERIALS_MAX, SYLLABUS_MAX, counterText, levelLabel } from '../../api/levels';
import type { Student } from '../../api/types';
import { Button, Card, Checkbox, Dialog, Field, SelectField, TextAreaField, useToast } from '../../components';
import { CollegePrepBadge } from '../../components/CollegePrepBadge';
import {
  CountsTowardChips,
  CountsTowardSelect,
  linksOf,
  towardRows,
  useCourseLinks,
} from '../../components/CountsToward';
import { RecordFiles } from '../../components/RecordFiles';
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

/** What `college.list` returns, as far as the course dialog reads it. */
interface CollegeListing {
  targets: {
    name: string;
    studentId: string;
    requirements: { id: string; kind: string; area: string | null; lab: boolean; label: string }[];
  }[];
  links: { requirementId: string; courseId: string | null }[];
}

/**
 * The course dialog's **Counts toward** (COLLEGE_PREP §4.5, UI_SPEC_ADDENDUM_2 §1): the target rows of
 * the children enrolled in the course, "<child> · <target> · <row>". Shown only when one of them has a
 * target; each choice links or unlinks the course at once. Guardians only.
 */
function CourseTowardField({ course, students }: { course: Course; students: Student[] }) {
  const toast = useToast();
  const kids = course.studentIds;
  const lists = useQueries({
    queries: kids.map((studentId) => ({
      queryKey: ['college.list', { studentId }],
      queryFn: () => call<CollegeListing>('college.list', { studentId }),
    })),
  });
  const link = useMutationCommand('college.link', ['college.']);
  const unlink = useMutationCommand('college.unlink', ['college.']);
  const fail = (err: unknown) => toast.show((err as ApiError).message, { tone: 'error' });
  const loaded = lists.flatMap((q) => (q.data ? [q.data] : []));
  const rows = loaded.flatMap((l) => towardRows(l.targets));
  if (rows.length === 0) return null;
  const name = (id: string) => students.find((s) => s.id === id)?.displayName ?? '';
  const selected = loaded.flatMap((l) => l.links.filter((x) => x.courseId === course.id).map((x) => x.requirementId));
  return (
    <CountsTowardSelect
      options={rows.map((r) => ({
        requirementId: r.requirementId,
        label: t('college.towardChild', { child: name(r.studentId), target: r.target, row: r.row }),
      }))}
      selected={selected}
      disabled={link.isPending || unlink.isPending}
      onAdd={(requirementId) => link.mutate({ requirementId, courseId: course.id }, { onError: fail })}
      onRemove={(requirementId) => unlink.mutate({ requirementId, courseId: course.id }, { onError: fail })}
    />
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
  const guardian = useSession().data?.me?.role === 'guardian';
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
        {guardian && course && <CourseTowardField course={course} students={students.data ?? []} />}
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
          {course && <RecordFiles ownerType="course" ownerId={course.id} />}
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
  const links = useCourseLinks();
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
                  <strong>{c.title}</strong> <CollegePrepBadge show={!!c.collegePrep} />{' '}
                  <CountsTowardChips links={linksOf(links, c.id)} />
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
