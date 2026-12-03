import { useState } from 'react';
import { Link, useParams } from 'react-router';
import { attachmentUrl, call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Card, EmptyState, Field, Pill, useToast, type Tone } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import { DemoLabel, type AttemptView, type ItemKind } from '../student/StudentAssessment';

export interface Installed {
  id: string;
  packId: string;
  version: string;
  title: string;
  subject: string;
  status: 'published' | 'demo' | 'draft';
  notice: string | null;
  gradeBand: string[];
  sections: number;
  items: number;
  authors: string[];
}

const STATUS_TONE: Record<AttemptView['status'], Tone> = {
  in_progress: 'neutral',
  awaiting_scoring: 'warn',
  complete: 'success',
};

/** On `/assessments`: installed placement checks to give, and this student's attempts. */
export function ChecksCard({ student }: { student: Student }) {
  const toast = useToast();
  const packs = useCommand<Installed[]>('assessment.list', {});
  const attempts = useCommand<AttemptView[]>('assessment.attempts', { studentId: student.id });
  const assign = useMutationCommand<AttemptView>('assessment.assign', ['assessment.']);
  return (
    <Card title={t('assessments.checksTitle')} className="results-card">
      {packs.data && packs.data.length === 0 && <EmptyState>{t('assessments.noPacks')}</EmptyState>}
      {(packs.data ?? []).map((p) => (
        <div key={p.id} className="row wrap check-row">
          <span className="strong">{p.title}</span>
          <DemoLabel demo={p.status === 'demo'} />
          <span className="small muted">
            {t('assessments.packMeta', { band: p.gradeBand.join('–'), items: p.items, authors: p.authors.join(', ') })}
          </span>
          <Button
            size="small"
            onClick={() =>
              assign.mutate(
                { assessmentId: p.id, studentId: student.id },
                { onSuccess: () => toast.show(t('assessments.assigned', { name: student.displayName })) },
              )
            }
          >
            {t('assessments.give', { name: student.displayName })}
            <span className="visually-hidden">{`: ${p.title}`}</span>
          </Button>
        </div>
      ))}
      {(attempts.data ?? []).length > 0 && (
        <ul className="plain-list">
          {(attempts.data ?? []).map((a) => (
            <li key={a.id} className="row wrap">
              <Link to={`/assessments/attempts/${a.id}`}>
                {a.title} · {shortDate(a.startedAt.slice(0, 10))}
              </Link>
              <Pill tone={STATUS_TONE[a.status]}>{t(`assessments.status_${a.status}`)}</Pill>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

interface Report {
  attempt: AttemptView;
  subject: string;
  authors: string[];
  placement: string | null;
  placementSection: string | null;
  skills: {
    skillId: string;
    name: string;
    earned: number;
    possible: number;
    status: 'secure' | 'developing' | 'not_yet' | 'not_reached';
  }[];
  sectionTitles: [string, string][];
  pending: {
    itemId: string;
    sectionId: string;
    kind: ItemKind;
    prompt: string;
    points: number;
    rubric: { points: number; description: string }[];
    passage: string | null;
    targetWcpm: number | null;
    response: Record<string, unknown>;
  }[];
}

const SKILL_TONE: Record<Report['skills'][number]['status'], Tone> = {
  secure: 'success',
  developing: 'warn',
  not_yet: 'danger',
  not_reached: 'neutral',
};

function ScoreForm({
  attemptId,
  item,
  onDone,
}: {
  attemptId: string;
  item: Report['pending'][number];
  onDone: () => void;
}) {
  const [value, setValue] = useState('');
  const [error, setError] = useState<string | null>(null);
  const read = item.kind === 'read_aloud';
  const submit = async () => {
    try {
      await call('assessment.score', {
        attemptId,
        itemId: item.itemId,
        ...(read ? { wcpm: Number(value) } : { points: Number(value) }),
      });
      onDone();
    } catch (err) {
      setError((err as ApiError).message);
    }
  };
  const attachment = typeof item.response.attachmentId === 'string' ? item.response.attachmentId : null;
  return (
    <div className="score-item">
      <p className="strong">{item.prompt}</p>
      {item.passage && <blockquote className="passage">{item.passage}</blockquote>}
      {/* The child's own answer: never translated (S355). */}
      {typeof item.response.text === 'string' && (
        <p className="answer-text" data-student-work>
          {item.response.text}
        </p>
      )}
      {attachment && (
        <a href={attachmentUrl(attachment)} target="_blank" rel="noreferrer">
          {t('assessments.openUpload')}
        </a>
      )}
      {item.rubric.length > 0 && (
        <ul className="small">
          {item.rubric.map((r) => (
            <li key={r.points}>{t('assessments.rubricLevel', { points: r.points, text: r.description })}</li>
          ))}
        </ul>
      )}
      <div className="row wrap">
        <Field
          label={
            read
              ? t('assessments.wcpm', { target: item.targetWcpm ?? '' })
              : t('assessments.pointsOf', { points: item.points })
          }
          type="number"
          min={0}
          max={read ? undefined : item.points}
          value={value}
          onChange={(e) => setValue(e.target.value)}
        />
        <Button variant="primary" size="small" disabled={value === ''} onClick={() => void submit()}>
          {t('assessments.saveScore')}
          <span className="visually-hidden">{`: ${item.prompt}`}</span>
        </Button>
      </div>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

/** `/assessments/attempts/:attemptId`: skills profile, placement, path, and items to score. */
export function AssessmentReportPage() {
  const { attemptId = '' } = useParams();
  const report = useCommand<Report>('assessment.report', { attemptId });
  const students = useCommand<Student[]>('student.list', {});
  const r = report.data;
  if (!r) return <main className="page" />;
  const name = students.data?.find((s) => s.id === r.attempt.studentId)?.displayName ?? '';
  const titles = new Map(r.sectionTitles);
  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">
            <Link to={`/assessments?student=${r.attempt.studentId}`}>{t('assessments.title')}</Link>
          </span>
          <h1>{t('assessments.reportTitle', { name, title: r.attempt.title })}</h1>
        </div>
        <DemoLabel demo={r.attempt.demo} />
      </header>
      {r.attempt.demo && <p className="muted small">{r.attempt.notice ?? t('assessments.demoBody')}</p>}
      <div className="assessments-layout">
        <Card title={t('assessments.placementTitle')}>
          {r.attempt.status === 'complete' ? (
            <p className="placement">{r.placement ?? t('assessments.noPlacement')}</p>
          ) : (
            <p className="muted">{t(`assessments.status_${r.attempt.status}`)}</p>
          )}
          <ol className="path">
            {r.attempt.path.map((p) => (
              <li key={p.section}>
                {titles.get(p.section) ?? p.section}:{' '}
                {t(p.passed ? 'assessments.passed' : 'assessments.notPassed', {
                  correct: p.correct,
                  of: p.of,
                })}
              </li>
            ))}
          </ol>
          {r.attempt.ability && (
            <p>
              {t('assessments.ability', {
                theta: r.attempt.ability.theta.toFixed(2),
                se: r.attempt.ability.se.toFixed(2),
                n: r.attempt.ability.items,
              })}
            </p>
          )}
          <p className="small muted">{t('assessments.byAuthors', { authors: r.authors.join(', ') })}</p>
          {r.attempt.status === 'complete' && (
            <AiAction
              feature="placement_explainer"
              input={{ attemptId: r.attempt.id }}
              label={t('assessments.explainAI')}
            />
          )}
        </Card>
        <Card title={t('assessments.skillsTitle')}>
          <ul className="plain-list">
            {r.skills.map((s) => (
              <li key={s.skillId} className="row wrap">
                <span>{s.name}</span>
                <Pill tone={SKILL_TONE[s.status]}>{t(`assessments.skill_${s.status}`)}</Pill>
                {s.possible > 0 && (
                  <span className="small muted">
                    {t('assessments.pointsEarned', { earned: s.earned, possible: s.possible })}
                  </span>
                )}
              </li>
            ))}
          </ul>
        </Card>
        {r.pending.length > 0 && (
          <Card title={t('assessments.toScore')} className="results-card">
            {r.pending.map((p) => (
              <ScoreForm key={p.itemId} attemptId={r.attempt.id} item={p} onDone={() => void report.refetch()} />
            ))}
          </Card>
        )}
      </div>
    </main>
  );
}
