import { useState } from 'react';
import { Link } from 'react-router';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { useAiFeatures } from '../../api/ai';
import { Button, Card, Field, Pill, ProgressBar, studentColors, type Tone } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { CollegePrepBadge } from '../../components/CollegePrepBadge';
import { CountsTowardChips, linksOf, useCourseLinks, type CourseLink } from '../../components/CountsToward';
import { useSession } from '../../app/session';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import type { Term } from '../settings/TermsSettings';
import { RubricEditor } from './RubricEditor';
import type { Assignment, Board, Course, Gradebook, Rubric } from './types';
import './gradebook.css';

export const SCHEME_LABEL: Record<Course['gradingScheme'], string> = {
  weighted: 'Weighted percent',
  points: 'Points',
  letter: 'Letter grade',
  mastery4: 'Mastery, 1–4',
  complete: 'Complete / not yet',
};

const CHIP: Record<string, [string, Tone | 'student']> = {
  done: ['Done', 'success'],
  in_progress: ['In progress', 'student'],
  todo: ['To do', 'neutral'],
  needs_grading: ['Needs grading', 'danger'],
};

export function weightsText(c: Course): string {
  if (c.gradingScheme === 'mastery4') return t('gradebook.masteryScale');
  if (c.gradingScheme !== 'weighted') return SCHEME_LABEL[c.gradingScheme];
  return Object.entries(c.weights)
    .map(([k, v]) => `${k} ${v}%`)
    .join(' · ');
}

function shortGrade(label: string | null): string {
  return label ? label.split(' ')[0] : '';
}

function CourseCard({
  course,
  studentId,
  selected,
  color,
  toward,
  onPick,
}: {
  course: Course;
  studentId: string;
  selected: boolean;
  color: string;
  /** The course's "Counts toward" links for this child (guardians only; else none). */
  toward: CourseLink[];
  onPick: () => void;
}) {
  const gb = useCommand<Gradebook>('gradebook.course', { courseId: course.id, studentId });
  return (
    <button
      type="button"
      className="course-card"
      aria-pressed={selected}
      onClick={onPick}
      style={{ borderColor: selected ? studentColors(color).solid : undefined }}
    >
      <span className="name">
        {course.title} <CollegePrepBadge show={!!course.collegePrep} /> <CountsTowardChips links={toward} />
      </span>
      <span className="avg">{gb.data?.average.display ?? '–'}</span>
      <span className="scheme">{SCHEME_LABEL[course.gradingScheme]}</span>
    </button>
  );
}

function ScoreCell({ row, scheme }: { row: Gradebook['rows'][number]; scheme: Course['gradingScheme'] }) {
  const set = useMutationCommand('grade.set', ['gradebook.', 'today.', 'submission.']);
  const a = row.assignment;
  const max = scheme === 'mastery4' ? 4 : (row.grade?.maxScore ?? a.pointsPossible ?? 0);
  const current = scheme === 'mastery4' ? row.grade?.masteryLevel : row.grade?.score;
  const [value, setValue] = useState(current === null || current === undefined ? '' : String(current));
  const id = `score-${a.id}`;
  if (scheme === 'complete') {
    return (
      <label className="check">
        <input
          type="checkbox"
          checked={row.grade?.complete ?? false}
          onChange={(e) => set.mutate({ assignmentId: a.id, complete: e.target.checked })}
        />
        <span>{t('gradebook.complete')}</span>
      </label>
    );
  }
  const save = (v: string) => {
    setValue(v);
    const n = v === '' ? null : Number(v);
    if (n !== null && Number.isNaN(n)) return;
    set.mutate(
      scheme === 'mastery4'
        ? { assignmentId: a.id, masteryLevel: n }
        : { assignmentId: a.id, score: n, maxScore: max || null },
    );
  };
  return (
    <div className="score-cell">
      <label htmlFor={id} className="visually-hidden">
        {t('gradebook.scoreFor', { title: a.title })}
      </label>
      <input
        id={id}
        className="input"
        type="number"
        min={0}
        max={max || undefined}
        value={value}
        onChange={(e) => save(e.target.value)}
      />
      <span className="muted">/ {max || '–'}</span>
    </div>
  );
}

/** Attach one of the household's saved rubrics to an assignment, or none (guardians; S330). Shown
 * only once at least one rubric exists ("New rubric" in the header writes one); works with AI off. */
function RubricPicker({ assignment, rubrics }: { assignment: Assignment; rubrics: Rubric[] }) {
  const attach = useMutationCommand('rubric.attach', ['gradebook.', 'assignment.']);
  if (rubrics.length === 0) return null;
  const id = `rubric-${assignment.id}`;
  return (
    <>
      <label htmlFor={id} className="visually-hidden">
        {t('gradebook.rubricFor', { title: assignment.title })}
      </label>
      <select
        id={id}
        className="input rubric-select"
        value={assignment.rubricId ?? ''}
        onChange={(e) => attach.mutate({ assignmentId: assignment.id, rubricId: e.target.value || null })}
      >
        <option value="">{t('gradebook.noRubric')}</option>
        {rubrics.map((r) => (
          <option key={r.id} value={r.id}>
            {r.title}
          </option>
        ))}
      </select>
    </>
  );
}

/** AI materials for a typed topic in the selected course (S332 vocabulary, S333 word problems).
 * Renders nothing unless one is on; the buttons wait for a topic. */
function AiMaterialsRow({ studentId, courseId }: { studentId: string; courseId: string }) {
  const { isOn } = useAiFeatures();
  const [topic, setTopic] = useState('');
  if (!isOn('vocabulary') && !isOn('word_problems')) return null;
  const typed = topic.trim();
  return (
    <div className="ai-materials" role="group" aria-label={t('gradebook.aiMaterials')}>
      <Field
        label={t('gradebook.topic')}
        hint={t('gradebook.topicHint')}
        value={topic}
        maxLength={120}
        onChange={(e) => setTopic(e.target.value)}
      />
      <AiAction
        feature="vocabulary"
        input={{ studentId, courseId, topic: typed }}
        label={t('gradebook.vocabularyAI')}
        disabled={!typed}
      />
      <AiAction
        feature="word_problems"
        input={{ studentId, courseId, topic: typed }}
        label={t('gradebook.wordProblemsAI')}
        disabled={!typed}
      />
    </div>
  );
}

export function gradeText(row: Gradebook['rows'][number], scheme: Course['gradingScheme']): string {
  const g = row.grade;
  if (!g) return '';
  if (scheme === 'mastery4') return g.masteryLevel ? t('gradebook.level', { n: g.masteryLevel }) : '';
  if (scheme === 'complete') return g.complete ? t('gradebook.complete') : t('gradebook.notYet');
  const max = g.maxScore ?? row.assignment.pointsPossible;
  return g.score !== null && max ? `${Math.round((g.score / max) * 100)}%` : '';
}

export function LessonsPanel({ studentId, courseId }: { studentId: string; courseId: string }) {
  const board = useCommand<Board>('lesson.board', { studentId, courseId });
  const b = board.data ?? { todo: [], inProgress: [], done: [] };
  const current = b.inProgress[0] ?? b.todo[0] ?? b.done[b.done.length - 1];
  const inUnit = (xs: Board['todo']) => xs.filter((l) => l.unitId === current?.unitId);
  const total = inUnit(b.todo).length + inUnit(b.inProgress).length + inUnit(b.done).length;
  const pct = total ? Math.round((inUnit(b.done).length / total) * 100) : 0;
  const cols: [string, Board['todo']][] = [
    [t('gradebook.todo'), b.todo],
    [t('gradebook.doing'), b.inProgress],
    [t('gradebook.doneCol'), b.done],
  ];
  return (
    <Card as="aside" title={t('gradebook.lessons')} className="lessons-panel">
      {current ? (
        <>
          <div className="stat-row">
            <strong>{current.unitTitle}</strong>
            <span className="muted">{t('gradebook.pctDone', { pct })}</span>
          </div>
          <ProgressBar value={pct} label={t('gradebook.pctDone', { pct })} />
        </>
      ) : (
        <p className="muted small">{t('gradebook.noLessons')}</p>
      )}
      <div className="mini-board">
        {cols.map(([label, items]) => (
          <div key={label} className="mini-col">
            <span className="mini-head">
              {label} · {items.length}
            </span>
            {items.slice(0, 4).map((l) => (
              <div key={l.id} className="mini-chip">
                {l.title}
              </div>
            ))}
          </div>
        ))}
      </div>
      <Link to="/week">{t('gradebook.seeOnPlanner')}</Link>
    </Card>
  );
}

export function GradebookPage() {
  const students = useCommand<Student[]>('student.list', {});
  const terms = useCommand<Term[]>('term.list', {});
  const [picked, setPicked] = useState<string | null>(null);
  const [courseId, setCourseId] = useState<string | null>(null);
  const list = students.data ?? [];
  const student = list.find((s) => s.id === picked) ?? list[0];
  const courses = useCommand<Course[]>('course.list', { studentId: student?.id }, { enabled: !!student });
  const course = (courses.data ?? []).find((c) => c.id === courseId) ?? courses.data?.[0];
  const gb = useCommand<Gradebook>(
    'gradebook.course',
    { courseId: course?.id, studentId: student?.id },
    { enabled: !!course && !!student },
  );
  const today = new Date().toISOString().slice(0, 10);
  const term = (terms.data ?? []).find((x) => x.startDate <= today && today <= x.endDate);
  const sc = studentColors(student?.color ?? 'blue');
  const guardian = useSession().data?.me?.role === 'guardian';
  const rubrics = useCommand<Rubric[]>('rubric.list', {}, { enabled: guardian });
  const courseLinks = useCourseLinks();
  const [writingRubric, setWritingRubric] = useState(false);

  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">{term?.name ?? ''}</span>
          <h1>{t('gradebook.title')}</h1>
        </div>
        <div className="row" role="group" aria-label={t('gradebook.student')}>
          {list.map((s) => {
            const c = studentColors(s.color);
            const on = s.id === student?.id;
            return (
              <button
                key={s.id}
                type="button"
                className="student-pill"
                aria-pressed={on}
                onClick={() => {
                  setPicked(s.id);
                  setCourseId(null);
                }}
                style={
                  on ? { background: c.ink, color: 'var(--color-on-primary)', borderColor: c.ink } : { color: c.ink }
                }
              >
                {s.displayName}
                {s.gradeLabel ? ` · ${shortGrade(s.gradeLabel)}` : ''}
              </button>
            );
          })}
          <Link className="btn btn-small" to={student ? `/assessments?student=${student.id}` : '/assessments'}>
            {t('assessments.link')}
          </Link>
          {/* Rubrics work with AI off (S345 drift fix): guardians write one by hand here. */}
          {guardian && (
            <Button size="small" onClick={() => setWritingRubric(true)}>
              {t('gradebook.newRubric')}
            </Button>
          )}
          {student && (
            <AiAction
              key={student.id}
              feature="report_comments"
              input={{ studentId: student.id }}
              label={t('gradebook.commentsAI')}
            />
          )}
        </div>
      </header>
      <div className="course-cards">
        {student &&
          (courses.data ?? []).map((c) => (
            <CourseCard
              key={c.id}
              course={c}
              studentId={student.id}
              selected={c.id === course?.id}
              color={student.color}
              toward={linksOf(courseLinks, c.id, student.id)}
              onPick={() => setCourseId(c.id)}
            />
          ))}
      </div>
      {course && student && (
        <div className="gradebook-layout">
          <Card
            title={t('gradebook.assignmentsTitle', { course: course.title })}
            actions={<span className="muted small">{weightsText(course)}</span>}
            className="assignments-card"
          >
            <AiMaterialsRow key={`${student.id}:${course.id}`} studentId={student.id} courseId={course.id} />
            {/* Scrolls sideways on phones, so it takes keyboard focus. */}
            <div
              className="table-wrap"
              tabIndex={0}
              role="region"
              aria-label={t('common.tableOf', { name: t('gradebook.assignmentsTitle', { course: course.title }) })}
            >
              <table className="table">
                <thead>
                  <tr>
                    <th scope="col">{t('gradebook.colAssignment')}</th>
                    <th scope="col">{t('gradebook.colCategory')}</th>
                    <th scope="col">{t('gradebook.colDue')}</th>
                    <th scope="col">{t('gradebook.colStatus')}</th>
                    <th scope="col">{t('gradebook.colScore')}</th>
                    <th scope="col" style={{ textAlign: 'right' }}>
                      {t('gradebook.colGrade')}
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {(gb.data?.rows ?? []).map((row) => {
                    const [label, tone] = CHIP[row.chip];
                    return (
                      <tr key={row.assignment.id}>
                        <td>
                          <div className="cell-title">
                            <span>{row.assignment.title}</span>
                            <span className="muted small">
                              {row.assignment.templateKey ? t('gradebook.fromBook') : ''}
                            </span>
                            <div className="row wrap rubric-tools">
                              {guardian && <RubricPicker assignment={row.assignment} rubrics={rubrics.data ?? []} />}
                              <AiAction
                                feature="rubric"
                                input={{ assignmentId: row.assignment.id }}
                                label={t('gradebook.rubricAI')}
                                size="small"
                              />
                              {/* Worksheets lay out practice Hearth wrote or you typed, never a book's pages (S333). */}
                              {!row.assignment.templateKey &&
                                !row.assignment.structureNodeId &&
                                row.assignment.items.length > 0 && (
                                  <AiAction
                                    feature="worksheet"
                                    input={{ assignmentId: row.assignment.id }}
                                    label={t('gradebook.worksheetAI')}
                                    size="small"
                                  />
                                )}
                            </div>
                          </div>
                        </td>
                        <td>{row.assignment.category ?? ''}</td>
                        <td>{row.assignment.dueDate ? shortDate(row.assignment.dueDate) : ''}</td>
                        <td>
                          {tone === 'student' ? (
                            <Pill style={{ background: sc.tint, color: sc.ink }}>{label}</Pill>
                          ) : (
                            <Pill tone={tone}>{label}</Pill>
                          )}
                        </td>
                        <td>
                          <ScoreCell row={row} scheme={course.gradingScheme} />
                        </td>
                        <td style={{ textAlign: 'right', fontWeight: 600 }}>{gradeText(row, course.gradingScheme)}</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            <p className="muted small" style={{ margin: 0 }}>
              {t('gradebook.note')}
            </p>
          </Card>
          <LessonsPanel studentId={student.id} courseId={course.id} />
        </div>
      )}
      {writingRubric && (
        <RubricEditor
          assignments={course && student ? (gb.data?.rows ?? []).map((r) => r.assignment) : []}
          onClose={() => setWritingRubric(false)}
        />
      )}
    </main>
  );
}
