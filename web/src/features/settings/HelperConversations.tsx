import { useState } from 'react';
import { Link, useSearchParams } from 'react-router';
import type { ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Card, Checkbox, Chip, EmptyState, Pill, SelectField, useToast } from '../../components';
import { has, t } from '../../i18n';
import { longDate } from '../../lib/time';
import type { Assignment, Course } from '../gradebook/types';
import '../gradebook/gradebook.css';

/** One conversation in the guardian's list (`tutor.sessions`). `feature` is any student helper. */
export interface SessionSummary {
  id: string;
  studentId: string;
  studentName: string;
  feature: string;
  assignmentId: string | null;
  assignmentTitle: string | null;
  courseTitle: string | null;
  onDate: string;
  startedAt: string;
  endedAt: string | null;
  messages: number;
  hints: number;
  blocked: number;
  minutes: number;
  helperOff: boolean;
}

/** Something Hearth kept from the student: a blocked reply, a dropped quiz question, the quiz key. */
export interface Withheld {
  n: number;
  reason: string;
  text: string;
  data?: Record<string, unknown> | null;
}

/** A turn as the guardian reads it (`tutor.session`). */
export interface GuardianTurn {
  n: number;
  who: 'student' | 'helper';
  text: string;
  itemId: string | null;
  itemLabel: string | null;
  at: string;
  source: 'model' | 'hearth' | null;
  flag: string | null;
  /** `word`, `read_aloud`, `quiz`, `quiz_answer`, `dictation`, `flag`; none for hint and coach turns. */
  kind: string | null;
  data: Record<string, unknown> | null;
  withheld: Withheld | null;
  alsoWithheld: Withheld[];
}

export interface SessionDetail extends SessionSummary {
  turns: GuardianTurn[];
}

interface OffRow {
  targetType: 'course' | 'assignment';
  targetId: string;
  title: string;
  studentId: string | null;
}

interface QuizQuestion {
  index: number;
  kind: string;
  text: string;
  choices?: string[];
}

interface QuizKey {
  answers?: string[];
  why?: string[];
}

const INVALIDATE = ['tutor.', 'ai.overview'];

/** The label of a blocked or failed reply's flag. */
function flagLabel(flag: string): string {
  if (flag === 'unavailable') return t('helperLog.unavailable');
  if (flag === 'quiz_dropped') return t('helperLog.quiz_dropped');
  return has(`helperLog.blocked_${flag}`) ? t(`helperLog.blocked_${flag}`) : t('helperLog.blocked');
}

function kindLabel(feature: string): string {
  return has(`helperLog.kind_${feature}`) ? t(`helperLog.kind_${feature}`) : feature;
}

const str = (v: unknown): string | null => (typeof v === 'string' && v.trim() ? v : null);

/** A switch (a checkbox with the switch role, as on the AI settings tabs) with its visible label. */
function Switch({
  on,
  label,
  disabled,
  onChange,
}: {
  on: boolean;
  label: string;
  disabled?: boolean;
  onChange: (v: boolean) => void;
}) {
  return (
    <label className="row switch-row">
      <input
        type="checkbox"
        role="switch"
        checked={on}
        disabled={disabled}
        onChange={(e) => onChange(e.target.checked)}
      />
      <span>{label}</span>
    </label>
  );
}

/** `/settings/ai/conversations` (S353, ADR-153): every helper conversation of the household,
 * newest first, filterable by student, assignment and "blocked only". Opening one shows what the
 * student saw, each blocked or failed reply flagged, and what the AI wrote behind a disclosure. The
 * guardian also turns helpers off here, per course or assignment. */
export function HelperConversations() {
  const [params, setParams] = useSearchParams();
  const studentId = params.get('student');
  const assignmentId = params.get('assignment');
  const [blockedOnly, setBlockedOnly] = useState(false);
  const students = useCommand<Student[]>('student.list', {});
  const filter = {
    ...(studentId ? { studentId } : {}),
    ...(assignmentId ? { assignmentId } : {}),
    ...(blockedOnly ? { blockedOnly: true } : {}),
  };
  const list = useCommand<SessionSummary[]>('tutor.sessions', filter);
  const sessions = list.data ?? [];
  const kids = (students.data ?? []).filter((s) => !s.archived);
  const pick = (id: string | null) => {
    const next = new URLSearchParams(params);
    if (id) next.set('student', id);
    else next.delete('student');
    setParams(next);
  };
  const clearWork = () => {
    const next = new URLSearchParams(params);
    next.delete('assignment');
    setParams(next);
  };
  // The chip's title comes from any conversation on that work, whatever the other filters show.
  const onWork = useCommand<SessionSummary[]>(
    'tutor.sessions',
    { assignmentId, limit: 1 },
    { enabled: !!assignmentId },
  );
  const workTitle = onWork.data?.[0]?.assignmentTitle;
  return (
    <div className="stack helper-log">
      <header className="stack">
        <span className="eyebrow">
          <Link to="/settings/ai">{t('helperLog.breadcrumb')}</Link>
        </span>
        <h2>{t('helperLog.title')}</h2>
        <p className="muted">{t('helperLog.intro')}</p>
      </header>
      <div className="row wrap helper-log-filters">
        <div className="row wrap" role="group" aria-label={t('helperLog.students')}>
          <button type="button" className="student-pill" aria-pressed={!studentId} onClick={() => pick(null)}>
            {t('helperLog.allStudents')}
          </button>
          {kids.map((s) => (
            <button
              key={s.id}
              type="button"
              className="student-pill"
              aria-pressed={s.id === studentId}
              onClick={() => pick(s.id)}
            >
              {s.displayName}
            </button>
          ))}
        </div>
        <Checkbox
          label={t('helperLog.blockedOnly')}
          checked={blockedOnly}
          onChange={(e) => setBlockedOnly(e.target.checked)}
        />
        {assignmentId && (
          <span className="row">
            <Chip>{workTitle ? t('helperLog.onWork', { title: workTitle }) : t('helperLog.onOneWork')}</Chip>
            <Button size="small" variant="link" onClick={clearWork}>
              {t('helperLog.allWork')}
            </Button>
          </span>
        )}
      </div>
      {list.isLoading ? (
        <div className="shell-loading">{t('common.loading')}</div>
      ) : list.error ? (
        <EmptyState>{list.error.message}</EmptyState>
      ) : sessions.length === 0 ? (
        <EmptyState>{t('helperLog.empty')}</EmptyState>
      ) : (
        <ul className="plain-list stack">
          {sessions.map((s) => (
            <li key={s.id}>
              <SessionCard s={s} />
            </li>
          ))}
        </ul>
      )}
      <WhereOff students={kids} />
    </div>
  );
}

function SessionCard({ s }: { s: SessionSummary }) {
  const [open, setOpen] = useState(false);
  const toast = useToast();
  const setOff = useMutationCommand('tutor.setOff', INVALIDATE);
  const offRows = useCommand<OffRow[]>('tutor.offList', {});
  // Off for the whole course (not this assignment alone): the card's switch can't turn it back on.
  const courseOff =
    s.helperOff &&
    !!offRows.data &&
    !offRows.data.some((r) => r.targetType === 'assignment' && r.targetId === s.assignmentId);
  const title = s.assignmentId ? (s.assignmentTitle ?? t('helperLog.deletedAssignment')) : t('helperLog.anyPage');
  const date = s.onDate ? longDate(s.onDate) : '';
  const counts =
    s.feature === 'hint_tutor'
      ? t('helperLog.counts', { messages: s.messages, hints: s.hints, minutes: s.minutes })
      : t('helperLog.countsNoHints', { messages: s.messages, minutes: s.minutes });
  const listId = `helper-log-${s.id}`;
  return (
    <Card as="article" title={title}>
      <p className="small muted">{[s.studentName, s.courseTitle, date].filter(Boolean).join(' · ')}</p>
      <div className="row wrap">
        <Chip>{kindLabel(s.feature)}</Chip>
        <span className="small">{counts}</span>
        {s.blocked > 0 && <Pill tone="warn">{t('helperLog.blockedCount', { n: s.blocked })}</Pill>}
        {!s.endedAt && <Pill tone="neutral">{t('helperLog.stillOpen')}</Pill>}
      </div>
      <div>
        <Button
          size="small"
          aria-expanded={open}
          aria-controls={open ? listId : undefined}
          onClick={() => setOpen((v) => !v)}
        >
          {open ? t('helperLog.hide') : t('helperLog.open')}
        </Button>
      </div>
      {open && <Transcript id={s.id} listId={listId} name={s.studentName} date={date} />}
      {s.assignmentId && s.assignmentTitle && (
        <div className="row helper-log-foot">
          <Switch
            on={!s.helperOff}
            disabled={courseOff}
            label={t('helperLog.helperOnHere', { title: s.assignmentTitle })}
            onChange={(on) =>
              setOff.mutate(
                { targetType: 'assignment', targetId: s.assignmentId, off: !on },
                { onError: (e) => toast.show((e as ApiError).message, { tone: 'error' }) },
              )
            }
          />
          {courseOff && s.courseTitle && (
            <span className="small muted">{t('helperLog.courseOff', { course: s.courseTitle })}</span>
          )}
        </div>
      )}
    </Card>
  );
}

function Transcript({ id, listId, name, date }: { id: string; listId: string; name: string; date: string }) {
  const detail = useCommand<SessionDetail>('tutor.session', { id });
  if (detail.isLoading) return <div className="shell-loading">{t('common.loading')}</div>;
  if (!detail.data) return <p className="small muted">{t('helperLog.loadFailed')}</p>;
  const turns = detail.data.turns;
  return (
    // A child's conversation: never translated (S355).
    <ol
      id={listId}
      className="helper-transcript"
      aria-label={t('helperLog.transcript', { name, date })}
      data-student-work
    >
      {turns.map((turn) => (
        <TurnItem key={turn.n} turn={turn} name={name} turns={turns} />
      ))}
    </ol>
  );
}

function TurnItem({ turn, name, turns }: { turn: GuardianTurn; name: string; turns: GuardianTurn[] }) {
  const who = turn.who === 'student' ? name : turn.source === 'hearth' ? t('helperLog.hearth') : t('helperLog.helper');
  const held = [turn.withheld, ...(turn.alsoWithheld ?? [])].filter((w): w is Withheld => !!w);
  const key = held.find((w) => w.reason === 'quiz_key');
  const originals = held.filter((w) => w.reason !== 'quiz_key');
  // A quiz that kept enough questions has no flag; the ones Hearth left out still count as blocked.
  const dropped = !turn.flag && originals.some((w) => w.reason === 'quiz_dropped');
  return (
    <li className={`helper-turn ${turn.who}`}>
      <div className="row wrap">
        <strong>{who}</strong>
        {turn.itemLabel && <Chip>{t('helperLog.problem', { label: turn.itemLabel })}</Chip>}
        {turn.flag && <Pill tone="warn">{flagLabel(turn.flag)}</Pill>}
        {dropped && <Pill tone="warn">{t('helperLog.quiz_dropped')}</Pill>}
      </div>
      <TurnBody turn={turn} name={name} turns={turns} />
      {originals.length > 0 && <Originals held={originals} name={name} />}
      {key && <QuizAnswers turn={turn} quizKey={(key.data ?? {}) as QuizKey} name={name} />}
    </li>
  );
}

/** What the student saw (or did), by kind. */
function TurnBody({ turn, name, turns }: { turn: GuardianTurn; name: string; turns: GuardianTurn[] }) {
  const d = turn.data ?? {};
  switch (turn.kind) {
    case 'read_aloud':
      return (
        <div>
          <Chip>{t('helperLog.readAloud')}</Chip>
          <p>{turn.text}</p>
        </div>
      );
    case 'word':
      if (turn.who === 'student') {
        const sentence = str(d.sentence);
        return (
          <div>
            <p>{t('helperLog.askedWord', { word: turn.text })}</p>
            {sentence && <p className="small muted">{t('helperLog.wordSentence', { sentence })}</p>}
          </div>
        );
      }
      return (
        <div>
          <p>{turn.text}</p>
          {str(d.example) && <p className="small muted">{t('helper.example', { sentence: str(d.example) ?? '' })}</p>}
        </div>
      );
    case 'quiz': {
      const questions = Array.isArray(d.questions) ? (d.questions as QuizQuestion[]) : [];
      return (
        <div>
          <p>
            <strong>{turn.text}</strong>
          </p>
          {questions.length > 0 && (
            <ol className="helper-quiz">
              {questions.map((q) => (
                <li key={q.index}>
                  {q.text}
                  {q.choices && q.choices.length > 0 && <span className="small muted"> ({q.choices.join(' · ')})</span>}
                </li>
              ))}
            </ol>
          )}
        </div>
      );
    }
    case 'quiz_answer': {
      const n = typeof d.index === 'number' ? d.index + 1 : '?';
      return (
        <p className="row wrap">
          <span>{t('helperLog.quizAnswer', { n, text: turn.text })}</span>
          {d.correct === true && <Pill tone="success">{t('helperLog.right')}</Pill>}
          {d.correct === false && <Pill tone="neutral">{t('helperLog.notRight')}</Pill>}
        </p>
      );
    }
    case 'dictation':
      return (
        <div>
          <Chip>{t('helperLog.dictated')}</Chip>
          <p>{turn.text}</p>
        </div>
      );
    case 'flag': {
      const flagged = turns.find((x) => x.n === d.turn);
      const reason = str(d.reason);
      return (
        <div>
          <Pill tone="warn">{t('helperLog.studentFlag')}</Pill>
          {flagged && <p className="small muted">{t('helperLog.flagOn', { text: flagged.text })}</p>}
          {reason && <p>{t('helperLog.flagReason', { name, reason })}</p>}
        </div>
      );
    }
    default:
      return <p>{turn.text}</p>;
  }
}

/** What the AI wrote that the student never saw, behind a disclosure (a guardian may be reading
 * with the child nearby). */
function Originals({ held, name }: { held: Withheld[]; name: string }) {
  const [shown, setShown] = useState(false);
  return (
    <div className="helper-original">
      <Button size="small" variant="link" aria-expanded={shown} onClick={() => setShown((v) => !v)}>
        {shown ? t('helperLog.hideOriginal') : t('helperLog.showOriginal', { name })}
      </Button>
      {shown &&
        held.map((w, i) => {
          const d = w.data ?? {};
          const why = str(d.why);
          return (
            <blockquote key={i}>
              {w.reason === 'quiz_dropped' ? (
                <p>{t('helperLog.droppedQuestion', { text: w.text })}</p>
              ) : (
                <p>{w.text}</p>
              )}
              {str(d.example) && <p className="small">{t('helper.example', { sentence: str(d.example) ?? '' })}</p>}
              {w.reason === 'quiz_dropped' && str(d.answer) && (
                <p className="small">{t('helperLog.quizAnswerKey', { answer: str(d.answer) ?? '' })}</p>
              )}
              {why && has(`helperLog.dropped_${why}`) && (
                <p className="small muted">{t('helperLog.droppedWhy', { why: t(`helperLog.dropped_${why}`) })}</p>
              )}
            </blockquote>
          );
        })}
    </div>
  );
}

/** The quiz's own answers and whys (never an answer key of the book), behind a disclosure. */
function QuizAnswers({ turn, quizKey, name }: { turn: GuardianTurn; quizKey: QuizKey; name: string }) {
  const [shown, setShown] = useState(false);
  const listed = turn.data?.questions;
  const questions = Array.isArray(listed) ? (listed as QuizQuestion[]) : [];
  const answers = quizKey.answers ?? [];
  return (
    <div className="helper-original">
      <Button size="small" variant="link" aria-expanded={shown} onClick={() => setShown((v) => !v)}>
        {shown ? t('helperLog.hideQuizKey') : t('helperLog.showQuizKey', { name })}
      </Button>
      {shown && (
        <ol className="helper-quiz">
          {answers.map((a, i) => (
            <li key={i}>
              {questions[i] && <span className="small muted">{questions[i].text} </span>}
              <strong>{t('helperLog.quizAnswerKey', { answer: a })}</strong>
              {quizKey.why?.[i] && <span className="small"> {quizKey.why[i]}</span>}
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}

/** "Where helpers are off" (tutor.md correction 16): courses by switch, assignments by list. */
function WhereOff({ students }: { students: Student[] }) {
  const off = useCommand<OffRow[]>('tutor.offList', {});
  const courses = useCommand<Course[]>('course.list', {});
  const setOff = useMutationCommand('tutor.setOff', INVALIDATE);
  const toast = useToast();
  const rows = off.data ?? [];
  const save = (targetType: 'course' | 'assignment', targetId: string, isOff: boolean) =>
    setOff.mutate(
      { targetType, targetId, off: isOff },
      { onError: (e) => toast.show((e as ApiError).message, { tone: 'error' }) },
    );
  const offAssignments = rows.filter((r) => r.targetType === 'assignment');
  return (
    <Card title={t('helperLog.whereOff')}>
      <div className="stack">
        <h3>{t('aiSettings.offTitle')}</h3>
        <p className="small muted">{t('aiSettings.offBody')}</p>
        <ul className="plain-list stack">
          {(courses.data ?? []).map((c) => {
            const isOff = rows.some((r) => r.targetType === 'course' && r.targetId === c.id);
            return (
              <li key={c.id}>
                <Switch
                  on={isOff}
                  label={t('aiSettings.offCourse', { course: c.title })}
                  onChange={(v) => save('course', c.id, v)}
                />
              </li>
            );
          })}
        </ul>
        <h3>{t('aiSettings.offAssignments')}</h3>
        {offAssignments.length === 0 ? (
          <p className="small muted">{t('aiSettings.offAssignmentNone')}</p>
        ) : (
          <ul className="plain-list stack">
            {offAssignments.map((r) => (
              <li key={r.targetId} className="row wrap">
                <span>
                  {r.title}
                  {r.studentId && (
                    <span className="small muted">
                      {' '}
                      · {students.find((s) => s.id === r.studentId)?.displayName ?? ''}
                    </span>
                  )}
                </span>
                <Button size="small" onClick={() => save('assignment', r.targetId, false)}>
                  {t('aiSettings.offAssignmentRemove', { title: r.title })}
                </Button>
              </li>
            ))}
          </ul>
        )}
        {students.map((s) => (
          <OffPicker
            key={s.id}
            student={s}
            taken={offAssignments.map((r) => r.targetId)}
            onAdd={(id) => save('assignment', id, true)}
          />
        ))}
      </div>
    </Card>
  );
}

function OffPicker({ student, taken, onAdd }: { student: Student; taken: string[]; onAdd: (id: string) => void }) {
  const work = useCommand<Assignment[]>('assignment.list', { studentId: student.id });
  const [chosen, setChosen] = useState('');
  // Helpers only run on work the student can still do or fix.
  const open = (work.data ?? []).filter((a) => a.status !== 'graded' && !taken.includes(a.id));
  if (open.length === 0) return null;
  return (
    <div className="row wrap helper-off-pick">
      <SelectField
        label={t('aiSettings.offAssignmentPick', { name: student.displayName })}
        value={chosen}
        onChange={(e) => setChosen(e.target.value)}
      >
        <option value="">{t('aiSettings.offAssignmentChoose')}</option>
        {open.map((a) => (
          <option key={a.id} value={a.id}>
            {a.courseTitle ? `${a.title} · ${a.courseTitle}` : a.title}
          </option>
        ))}
      </SelectField>
      <Button
        disabled={!chosen}
        onClick={() => {
          onAdd(chosen);
          setChosen('');
        }}
      >
        {t('aiSettings.offAssignmentAdd')}
      </Button>
    </div>
  );
}
