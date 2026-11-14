import { useQueryClient } from '@tanstack/react-query';
import { VoiceTypingButton, appendWords } from '../a11y/VoiceTypingButton';
import { useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router';
import { attachmentUrl, call, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import { useSession } from '../../app/session';
import type { Student } from '../../api/types';
import { Button, Card, Dialog, EmptyState, Field, Pill, useToast, type Tone } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import { attachmentForSpeech, NARRATION_MAX_MS } from '../../lib/speech/wav';
import type { Course } from '../gradebook/types';
import type { SessionSummary } from '../settings/HelperConversations';
import { StarButton } from '../portfolio/PortfolioPage';
import type { Attachment, SubmissionDetail } from '../student/AssignmentDetail';
import { WritingFeedbackAction } from './WritingFeedbackAction';

interface Comment {
  id: string;
  anchorJson: string | null;
  body: string;
  createdAt: string;
}

/** Photo types AI can read answers from (HEIC is shown but never sent, S335). */
const READABLE = ['image/jpeg', 'image/png', 'image/webp'];

const RESULT: Record<string, [string, Tone]> = {
  correct: ['review.correct', 'success'],
  incorrect: ['review.incorrect', 'danger'],
  unchecked: ['review.unchecked', 'neutral'],
};

function quoteOf(c: Comment): string | null {
  try {
    return c.anchorJson ? ((JSON.parse(c.anchorJson) as { quote?: string }).quote ?? null) : null;
  } catch {
    return null;
  }
}

/** Grade entry shaped by the course's grading scheme. */
function GradeForm({
  course,
  sub,
  onSaved,
}: {
  course: Course | undefined;
  sub: SubmissionDetail;
  onSaved: () => void;
}) {
  const toast = useToast();
  const scheme = course?.gradingScheme ?? 'points';
  const possible = sub.assignment.pointsPossible;
  const correct = sub.answers.filter((a) => a.autoResult === 'correct').length;
  const [score, setScore] = useState(possible && sub.answers.length ? String(correct) : '');
  const [max, setMax] = useState(possible ? String(possible) : sub.answers.length ? String(sub.answers.length) : '');
  const [level, setLevel] = useState<number | null>(null);
  const [complete, setComplete] = useState(true);
  const [feedback, setFeedback] = useState('');
  const save = async () => {
    const num = (s: string) => (s.trim() === '' ? null : Number(s));
    try {
      await call('grade.set', {
        assignmentId: sub.assignmentId,
        score: scheme === 'mastery4' || scheme === 'complete' ? null : num(score),
        maxScore: scheme === 'mastery4' || scheme === 'complete' ? null : num(max),
        masteryLevel: scheme === 'mastery4' ? level : null,
        complete: scheme === 'complete' ? complete : null,
        feedback: feedback.trim() || null,
      });
      onSaved();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  return (
    <div className="review-grade">
      {scheme === 'mastery4' ? (
        <div role="group" aria-label={t('review.level')} className="row">
          {[1, 2, 3, 4].map((n) => (
            <Button
              key={n}
              variant={level === n ? 'primary' : 'secondary'}
              aria-pressed={level === n}
              onClick={() => setLevel(n)}
            >
              {t('gradebook.level', { n })}
            </Button>
          ))}
        </div>
      ) : scheme === 'complete' ? (
        <label className="row">
          <input type="checkbox" checked={complete} onChange={(e) => setComplete(e.target.checked)} />
          {t('gradebook.complete')}
        </label>
      ) : (
        <div className="row">
          <Field
            label={t('review.score')}
            type="number"
            min={0}
            value={score}
            onChange={(e) => setScore(e.target.value)}
          />
          <Field label={t('review.outOf')} type="number" min={0} value={max} onChange={(e) => setMax(e.target.value)} />
        </div>
      )}
      <Field label={t('review.feedback')} value={feedback} onChange={(e) => setFeedback(e.target.value)} />
      <Button variant="primary" onClick={() => void save()}>
        {t('review.saveGrade')}
      </Button>
    </div>
  );
}

/** `/review/:submissionId`: everything the student turned in, auto-check results, grade or return. */
export function ReviewPage() {
  const { submissionId = '' } = useParams();
  const qc = useQueryClient();
  const toast = useToast();
  const navigate = useNavigate();
  const detail = useCommand<SubmissionDetail>('submission.get', { id: submissionId });
  const sub = detail.data;
  const files = useCommand<Attachment[]>('attachment.list', { ownerType: 'submission', ownerId: submissionId });
  const comments = useCommand<Comment[]>('comment.list', { targetType: 'submission', targetId: submissionId });
  const students = useCommand<Student[]>('student.list', {});
  const courses = useCommand<Course[]>('course.list', {});
  // Helper conversations are the guardian's to read (co-teachers open this page too).
  const isGuardian = useSession().data?.me?.role === 'guardian';
  const assignmentId = detail.data?.assignmentId;
  const helperLog = useCommand<SessionSummary[]>(
    'tutor.sessions',
    { assignmentId, limit: 1 },
    { enabled: isGuardian && !!assignmentId, retry: false },
  );
  const [zoom, setZoom] = useState<Attachment | null>(null);
  const [quote, setQuote] = useState('');
  const [note, setNote] = useState('');
  const [returnNote, setReturnNote] = useState('');

  if (detail.error) return <EmptyState>{detail.error.message}</EmptyState>;
  if (!sub) return <div className="shell-loading">{t('common.loading')}</div>;
  const a = sub.assignment;
  const student = students.data?.find((s) => s.id === sub.studentId);
  const course = courses.data?.find((c) => c.id === a.courseId);
  const photos = (files.data ?? []).filter((f) => f.mime.startsWith('image/'));
  const audio = (files.data ?? []).filter((f) => f.mime.startsWith('audio/'));
  const other = (files.data ?? []).filter((f) => !f.mime.startsWith('image/') && !f.mime.startsWith('audio/'));
  // Problems with no typed answer can be read from the photos of turned-in work (S335).
  const unread = a.items.some((it) => !sub.answers.find((x) => x.assignmentItemId === it.id)?.value?.trim());
  const canRead = sub.status === 'submitted' && unread && photos.some((f) => READABLE.includes(f.mime));
  // Wrong answers on work from a textbook section can be checked for a shared pattern (S337).
  const canFindPattern = !!a.structureNodeId && sub.answers.some((x) => x.autoResult === 'incorrect');
  const done = () => {
    void qc.invalidateQueries({
      predicate: (q) => /^(submission|gradebook|grade|assignment)\./.test(String(q.queryKey[0])),
    });
    navigate('/gradebook');
  };

  const addComment = async () => {
    try {
      await call('comment.add', {
        targetType: 'submission',
        targetId: sub.id,
        body: note,
        anchor: quote ? { quote } : null,
      });
      setNote('');
      setQuote('');
      void comments.refetch();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };

  const sendBack = async () => {
    try {
      await call('submission.return', { id: sub.id, feedback: returnNote });
      toast.show(t('review.returned'));
      done();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };

  return (
    <div className="page review-page">
      <Link to="/gradebook" className="small">
        {t('review.back')}
      </Link>
      <h1>{a.title}</h1>
      <p className="muted">{[student?.displayName, a.courseTitle].filter(Boolean).join(' · ')}</p>
      <div className="row">
        <StarButton studentId={sub.studentId} sourceType="submission" sourceId={sub.id} />
        {isGuardian && (helperLog.data?.length ?? 0) > 0 && (
          <Link
            to={`/settings/ai/conversations?student=${encodeURIComponent(sub.studentId)}&assignment=${encodeURIComponent(sub.assignmentId)}`}
          >
            {t('helperLog.forThisWork')}
          </Link>
        )}
      </div>

      {a.items.length > 0 && (
        <Card title={t('review.answers')}>
          {canRead && (
            <AiAction feature="photo_answers" input={{ submissionId: sub.id }} label={t('review.readAnswersAI')} />
          )}
          <table className="review-answers">
            <thead>
              <tr>
                <th scope="col">{t('student.problem')}</th>
                <th scope="col">{t('student.finalAnswer')}</th>
                <th scope="col">{t('review.autoCheck')}</th>
              </tr>
            </thead>
            <tbody>
              {a.items.map((it) => {
                const ans = sub.answers.find((x) => x.assignmentItemId === it.id);
                const [key, tone] = RESULT[ans?.autoResult ?? 'unchecked'];
                return (
                  <tr key={it.id}>
                    <th scope="row">{it.label}</th>
                    <td data-student-work>{ans?.value ?? '—'}</td>
                    <td>
                      <Pill tone={tone}>{t(key)}</Pill>
                      {ans?.fixed && <Pill tone="primary">{t('student.fixed')}</Pill>}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          {canFindPattern && (
            <AiAction feature="misconceptions" input={{ submissionId: sub.id }} label={t('review.misconceptionsAI')} />
          )}
        </Card>
      )}

      {photos.length + audio.length + other.length > 0 && (
        <Card title={t('review.files')}>
          <ul className="thumbs">
            {photos.map((f) => (
              <li key={f.id}>
                <button
                  type="button"
                  className="thumb-btn"
                  onClick={() => setZoom(f)}
                  aria-label={t('review.zoom', { name: f.originalName ?? '' })}
                >
                  <img src={attachmentUrl(f.id)} alt="" />
                </button>
                <StarButton
                  studentId={sub.studentId}
                  sourceType="attachment"
                  sourceId={f.id}
                  context={f.originalName ?? undefined}
                />
                {/* A page of turned-in handwritten work, as text for the guardian to read (S336). */}
                {sub.status !== 'draft' && READABLE.includes(f.mime) && (
                  <AiAction feature="handwriting" input={{ attachmentId: f.id }} label={t('review.transcribeAI')} />
                )}
              </li>
            ))}
          </ul>
          {audio.map((f) => (
            <div key={f.id} className="recording-row">
              <audio controls src={attachmentUrl(f.id)} aria-label={f.originalName ?? t('review.recording')} />
              {/* A recording of turned-in work, as text for the guardian to read, heard on this
                  Hearth (S348). The browser converts the recording it plays to 16 kHz WAV first. */}
              {sub.status !== 'draft' && (
                <AiAction
                  feature="narration_transcription"
                  label={t('review.transcribeAI')}
                  input={async () => ({
                    attachmentId: f.id,
                    audio: await attachmentForSpeech(attachmentUrl(f.id), NARRATION_MAX_MS),
                  })}
                />
              )}
            </div>
          ))}
          {other.map((f) => (
            <a key={f.id} href={attachmentUrl(f.id)} className="file-chip">
              {f.originalName ?? f.mime}
            </a>
          ))}
        </Card>
      )}
      <Dialog open={!!zoom} title={zoom?.originalName ?? t('student.photo')} onClose={() => setZoom(null)}>
        {zoom && <img className="zoomed" src={attachmentUrl(zoom.id)} alt={zoom.originalName ?? t('student.photo')} />}
      </Dialog>

      {sub.textBody && (
        <Card title={t('review.typed')}>
          <div
            className="typed-body"
            data-student-work
            onMouseUp={() => setQuote(window.getSelection()?.toString().trim() ?? '')}
            onKeyUp={() => setQuote(window.getSelection()?.toString().trim() ?? '')}
            // Sanitized on the server (ammonia) when the draft was saved.
            dangerouslySetInnerHTML={{ __html: sub.textBody }}
          />
          <ul className="plain-list review-comments" aria-label={t('review.comments')}>
            {(comments.data ?? []).map((c) => (
              <li key={c.id}>
                {quoteOf(c) && <q data-student-work>{quoteOf(c)}</q>} {c.body}
              </li>
            ))}
          </ul>
          <div className="row">
            {quote && <span className="small muted">{t('review.onSelection', { quote })}</span>}
            <Field label={t('review.comment')} value={note} onChange={(e) => setNote(e.target.value)} />
            <VoiceTypingButton field="comment" onText={(w) => setNote((n) => appendWords(n, w))} />
            <Button disabled={!note.trim()} onClick={() => void addComment()}>
              {t('review.addComment')}
            </Button>
          </div>
          <WritingFeedbackAction sub={sub} />
        </Card>
      )}

      <Card title={t('review.grade')}>
        <GradeForm course={course} sub={sub} onSaved={done} />
      </Card>
      <Card title={t('review.returnTitle')}>
        <Field label={t('review.whatToFix')} value={returnNote} onChange={(e) => setReturnNote(e.target.value)} />
        <Button variant="danger" disabled={!returnNote.trim()} onClick={() => void sendBack()}>
          {t('review.return')}
        </Button>
      </Card>
    </div>
  );
}
