import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState } from 'react';
import { useParams } from 'react-router';
import { call, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import { Button, Card, Pill, useToast, type Tone } from '../../components';
import { t } from '../../i18n';
import { shortDate, todayIn } from '../../lib/time';
import type { Assignment } from '../gradebook/types';
import { useStudent } from './StudentShell';
import { TypedEditor } from './TypedEditor';
import { PhotoButton, Thumbs, uploadPhoto } from './Uploads';
import { Recorder } from './Recorder';
import { useActiveTime } from './useActiveTime';
import { HelperPanel, whyText } from './helpers/HelperPanel';
import { useTutorStatus } from './helpers/useTutor';
import { useHelpers } from './helpers/useHelpers';
import { PracticeQuiz } from './helpers/PracticeQuiz';
import { DictateButton } from './helpers/DictateButton';

export interface SubmissionDetail {
  id: string;
  assignmentId: string;
  studentId: string;
  textBody: string | null;
  status: 'draft' | 'submitted' | 'returned' | 'graded';
  selfCheck: 'checking' | 'done' | null;
  stepsDone: string[];
  answers: { id: string; assignmentItemId: string; value: string | null; autoResult: string; fixed: boolean }[];
  assignment: Assignment;
}

export interface Attachment {
  id: string;
  mime: string;
  originalName: string | null;
}

const STATUS: Record<string, [string, Tone]> = {
  draft: ['In progress', 'primary'],
  submitted: ['Turned in', 'success'],
  graded: ['Graded', 'success'],
  returned: ['Needs fixing', 'warn'],
};

const ANSWER_MODES = ['answer', 'answer_photo'];
const PHOTO_MODES = ['photo', 'answer_photo', 'upload'];
/** Answer modes the hint tutor helps with (problems with answers). */
const HINT_MODES = ['answer', 'answer_photo', 'photo'];

/** The one helper panel open on this page (the hint tutor, the writing coach or the practice quiz;
 * word help opens under the helper bar, on every page). */
type OpenHelper = { kind: 'hint'; itemId: string } | { kind: 'coach' } | { kind: 'quiz' };

export function AssignmentDetail({ assignmentId }: { assignmentId?: string }) {
  const params = useParams();
  const id = assignmentId ?? params.assignmentId ?? '';
  const { me, layout } = useStudent();
  // The younger layout never shows the hint tutor or writing coach (off in younger-student mode).
  const helper = useTutorStatus(id, layout !== 'young' && !!id);
  // The portal's own helpers on this work (S352): the practice quiz and dictation. Dictation is a
  // younger-mode helper too (YOUNG_HELPERS), so the younger layout asks for them as well.
  const helpers = useHelpers(id, !!id);
  const [open, setOpen] = useState<OpenHelper | null>(null);
  const qc = useQueryClient();
  const toast = useToast();
  const draft = useCommand<SubmissionDetail>('submission.getOrCreateDraft', { assignmentId: id });
  const sub = draft.data;
  // About how long the student actively worked (PROGRESS_ANALYTICS §2); only while it is a draft or returned for revision.
  useActiveTime(sub && (sub.status === 'draft' || sub.status === 'returned') ? id : undefined);
  const files = useCommand<Attachment[]>(
    'attachment.list',
    { ownerType: 'submission', ownerId: sub?.id },
    { enabled: !!sub },
  );
  const [answers, setAnswers] = useState<Record<string, string>>({});
  const [steps, setSteps] = useState<string[]>([]);
  const [fixed, setFixed] = useState<string[]>([]);
  const [sent, setSent] = useState<string | null>(null);
  const loaded = useRef<string | null>(null);
  useEffect(() => {
    if (!sub || loaded.current === sub.id) return;
    loaded.current = sub.id;
    setAnswers(Object.fromEntries(sub.answers.map((a) => [a.assignmentItemId, a.value ?? ''])));
    setSteps(sub.stepsDone);
    setFixed(sub.answers.filter((a) => a.fixed).map((a) => a.assignmentItemId));
  }, [sub]);
  if (!sub) return <p className="muted">{t('common.loading')}</p>;
  const a = sub.assignment;
  const editable = sub.status === 'draft' || sub.status === 'returned';
  const answerMode = ANSWER_MODES.includes(a.answerMode);
  const photoMode = PHOTO_MODES.includes(a.answerMode);
  const typedMode = a.answerMode === 'typed';
  const audioMode = a.answerMode === 'audio';
  const photos = files.data ?? [];
  const photoFor = (label: string) => photos.filter((p) => p.originalName?.startsWith(label + ' · '));
  const answered = a.items.filter((i) => (answers[i.id] ?? '').trim()).length;
  const refresh = () =>
    qc.invalidateQueries({ predicate: (q) => /^(submission|attachment|assignment)\./.test(String(q.queryKey[0])) });

  const save = async (patch: Partial<{ steps: string[] }> = {}) => {
    await call('submission.saveDraft', {
      id: sub.id,
      stepsDone: patch.steps ?? steps,
      answers: a.items.map((i) => ({ itemId: i.id, value: answers[i.id] ?? '' })),
    });
  };
  const toggleStep = async (stepId: string) => {
    const next = steps.includes(stepId) ? steps.filter((s) => s !== stepId) : [...steps, stepId];
    setSteps(next);
    if (editable) await save({ steps: next }).catch(() => undefined);
  };
  const turnIn = async () => {
    try {
      await save();
      if (sub.selfCheck === 'checking') await call('submission.markFixed', { id: sub.id, itemIds: fixed });
      const done = await call<SubmissionDetail>('submission.submit', { id: sub.id });
      if (done.selfCheck === 'checking' && done.status === 'draft') setSent(t('student.selfCheckNow'));
      else setSent(a.gradingMode === 'auto' ? t('student.sentAuto') : t('student.sent'));
      await refresh();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const [label, tone] = STATUS[sub.status] ?? STATUS.draft;
  const today = todayIn(me.household.timezone);
  const due =
    a.dueDate === today ? t('student.dueToday') : a.dueDate ? t('portal.due', { date: shortDate(a.dueDate) }) : '';
  const hint = layout !== 'young' && HINT_MODES.includes(a.answerMode) ? helper.data?.hintTutor : null;
  const hintFor = (itemId: string) => hint?.items.find((i) => i.itemId === itemId);
  const openItem = open?.kind === 'hint' ? hintFor(open.itemId) : undefined;
  const coach = layout !== 'young' && typedMode ? helper.data?.writingCoach : null;
  const coachOpen = open?.kind === 'coach' && !!coach?.on;
  const quiz = layout !== 'young' && helpers.status?.quizReady ? helpers.entry('practice_quiz') : undefined;
  const quizOpen = open?.kind === 'quiz' && !!quiz?.on;
  const dictation = editable && helpers.on('dictation');
  const panel = quizOpen ? (
    <PracticeQuiz key="quiz" assignmentId={id} onClose={() => setOpen(null)} />
  ) : coachOpen && coach ? (
    <HelperPanel
      key="coach"
      assignmentId={id}
      feature="writing_coach"
      offer={coach}
      session={helper.data?.sessions.find((s) => s.feature === 'writing_coach' && !s.ended)}
      onClose={() => setOpen(null)}
    />
  ) : hint && openItem ? (
    <HelperPanel
      key={openItem.itemId}
      assignmentId={id}
      feature="hint_tutor"
      offer={hint}
      item={openItem}
      session={helper.data?.sessions.find((s) => s.feature === 'hint_tutor' && !s.ended)}
      onClose={() => setOpen(null)}
    />
  ) : null;

  const card = (
    <Card as="section" className="assignment-card">
      <div className="card-head">
        <div className="titles" style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
          <span className="small muted">{[a.courseTitle, due].filter(Boolean).join(' · ')}</span>
          <h1>{a.title}</h1>
        </div>
        <Pill tone={tone}>{label}</Pill>
      </div>
      {quiz && (
        <div className="small helper-entry">
          <Pill tone="primary">{t('helper.label')}</Pill>
          {quiz.on ? (
            <Button className="helper-btn" aria-pressed={quizOpen} onClick={() => setOpen({ kind: 'quiz' })}>
              {t('helper.quiz')}
            </Button>
          ) : (
            <span className="muted">{whyText(quiz.why)}</span>
          )}
        </div>
      )}
      {a.steps.length > 0 && (
        <ol className="step-list">
          {a.steps.map((s) => (
            <li key={s.id}>
              <button
                type="button"
                className="step-btn"
                aria-pressed={steps.includes(s.id)}
                onClick={() => void toggleStep(s.id)}
                disabled={!editable}
              >
                <span aria-hidden="true" className="step-mark">
                  {steps.includes(s.id) ? '✓' : ''}
                </span>
                <span>{s.label}</span>
              </button>
            </li>
          ))}
          {sub.selfCheck === 'checking' && (
            <li>
              <div className="step-btn self-check">
                <span aria-hidden="true" className="step-mark" />
                <span>{t('student.selfCheckStep')}</span>
              </div>
            </li>
          )}
        </ol>
      )}
      {a.items.length > 0 && (answerMode || photoMode) && (
        <div className="exercises">
          <div className="card-head">
            <h2>{t('student.exercises')}</h2>
            <span className="small muted">{t(`student.mode_${a.answerMode}`)}</span>
          </div>
          {hint && !hint.on && (
            <p className="small muted helper-off">
              <Pill tone="primary">{t('helper.label')}</Pill> {whyText(hint.why)}
            </p>
          )}
          <div
            className="table-wrap"
            tabIndex={0}
            role="region"
            aria-label={t('common.tableOf', { name: t('student.exercises') })}
          >
            <table className="table">
              <thead>
                <tr>
                  <th scope="col">{t('student.problem')}</th>
                  {answerMode && <th scope="col">{t('student.finalAnswer')}</th>}
                  {photoMode && <th scope="col">{t('student.work')}</th>}
                  {sub.selfCheck === 'checking' && <th scope="col">{t('student.fixed')}</th>}
                  {hint?.on && <th scope="col">{t('helper.hint')}</th>}
                </tr>
              </thead>
              <tbody>
                {a.items.map((item) => (
                  <tr key={item.id}>
                    <th scope="row">{item.label}</th>
                    {answerMode && (
                      <td>
                        <label className="visually-hidden" htmlFor={`ans-${item.id}`}>
                          {t('student.answerFor', { label: item.label })}
                        </label>
                        <input
                          id={`ans-${item.id}`}
                          className="input"
                          value={answers[item.id] ?? ''}
                          placeholder="e.g. 7/12"
                          disabled={!editable}
                          onChange={(e) => setAnswers((x) => ({ ...x, [item.id]: e.target.value }))}
                        />
                      </td>
                    )}
                    {photoMode && (
                      <td>
                        <PhotoButton
                          ownerId={sub.id}
                          label={item.label}
                          count={photoFor(item.label).length}
                          disabled={!editable}
                          onDone={() => void files.refetch()}
                        />
                      </td>
                    )}
                    {sub.selfCheck === 'checking' && (
                      <td>
                        <label className="check">
                          <input
                            type="checkbox"
                            checked={fixed.includes(item.id)}
                            onChange={(e) =>
                              setFixed((f) => (e.target.checked ? [...f, item.id] : f.filter((x) => x !== item.id)))
                            }
                          />
                          <span className="visually-hidden">{t('student.fixedFor', { label: item.label })}</span>
                        </label>
                      </td>
                    )}
                    {hint?.on && (
                      <td>
                        <HintButton
                          label={item.label}
                          offer={hintFor(item.id)}
                          pressed={open?.kind === 'hint' && open.itemId === item.id}
                          onOpen={() => setOpen({ kind: 'hint', itemId: item.id })}
                        />
                      </td>
                    )}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}
      <Thumbs files={photos} editable={editable} onChange={() => void files.refetch()} />
      {typedMode && (
        <TypedEditor
          submissionId={sub.id}
          initial={sub.textBody ?? ''}
          disabled={!editable}
          extra={dictation ? <DictateButton assignmentId={id} /> : undefined}
        />
      )}
      {coach && (
        <div className="small helper-entry">
          <Pill tone="primary">{t('helper.label')}</Pill>
          {coach.on ? (
            <>
              <Button aria-pressed={coachOpen} onClick={() => setOpen({ kind: 'coach' })}>
                {t('helper.coachOpen')}
              </Button>
              <span className="muted">{t('helper.savedDraft')}</span>
            </>
          ) : (
            <span className="muted">{whyText(coach.why)}</span>
          )}
        </div>
      )}
      {audioMode && <Recorder ownerId={sub.id} disabled={!editable} onDone={() => void files.refetch()} />}
      <div className="row">
        {photoMode && editable && (
          <label className="btn">
            {t('student.uploadAll')}
            <input
              className="visually-hidden"
              type="file"
              multiple
              accept="image/*,application/pdf"
              onChange={async (e) => {
                for (const f of Array.from(e.target.files ?? []))
                  await uploadPhoto(sub.id, f, f.name).catch((err: ApiError) =>
                    toast.show(err.message, { tone: 'error' }),
                  );
                void files.refetch();
              }}
            />
          </label>
        )}
        {editable && (
          <Button variant="primary" onClick={() => void turnIn()}>
            {sub.selfCheck === 'checking' ? t('student.turnInAgain') : t('student.turnIn')}
          </Button>
        )}
        <span className="small muted" role="status">
          {sent ??
            (a.items.length ? t('student.progress', { answered, total: a.items.length, photos: photos.length }) : '')}
        </span>
      </div>
    </Card>
  );
  // Desktop: the helper beside the work, as in the StudentWeb mockup's right column. Tablet and
  // phone: under it, a card gap below (the panel scrolls itself into view). The card stays the wrapper's first child
  // either way, so opening a helper never remounts the work (the typed editor keeps its text).
  const side = !!panel && layout === 'desktop';
  return (
    <div className={side ? 'portal-grid helper-grid' : panel ? 'helper-stack' : undefined}>
      {card}
      {side ? <aside className="helper-aside">{panel}</aside> : panel}
    </div>
  );
}

/** "Hint" on a problem's row: off when the guardian has no answer for it or its hints are used. */
function HintButton({
  label,
  offer,
  pressed,
  onOpen,
}: {
  label: string;
  offer?: { hasKey: boolean; hintsLeft: number };
  pressed: boolean;
  onOpen(): void;
}) {
  const why = !offer?.hasKey
    ? t('helper.noKey', { label })
    : offer.hintsLeft <= 0
      ? t('helper.noHintsLeft', { label })
      : undefined;
  return (
    <Button
      size="small"
      className="hint-btn"
      aria-label={t('helper.hintFor', { label })}
      aria-pressed={pressed}
      disabled={!!why}
      title={why}
      onClick={onOpen}
    >
      {t('helper.hint')}
    </Button>
  );
}
