import { Link } from 'react-router';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Avatar, Card, EmptyState, Pill } from '../../components';
import { t } from '../../i18n';

/** A turned-in submission waiting for the guardian (`submission.list { status: 'submitted' }`). */
export interface SubmissionSummary {
  id: string;
  assignmentId: string;
  assignmentTitle: string;
  courseTitle: string;
  studentId: string;
  submittedAt: string | null;
  status: string;
  /** Items the auto-check could not mark correct (incorrect or no key). */
  needsReview: number;
}

function when(iso: string | null): string {
  if (!iso) return '';
  const d = new Date(iso);
  return d.toLocaleString('en-US', { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
}

/** Reusable list of submissions needing grading (Today and Gradebook). */
export function GradingQueue({
  studentId,
  title = t('queue.title'),
  limit,
}: {
  studentId?: string;
  title?: string;
  limit?: number;
}) {
  const subs = useCommand<SubmissionSummary[]>('submission.list', {
    status: 'submitted',
    ...(studentId ? { studentId } : {}),
  });
  const students = useCommand<Student[]>('student.list', {});
  const rows = (subs.data ?? []).slice(0, limit);
  return (
    <Card
      title={title}
      actions={<span className="muted small">{t('queue.count', { n: subs.data?.length ?? 0 })}</span>}
    >
      {rows.length === 0 && !subs.isLoading && <EmptyState>{t('queue.empty')}</EmptyState>}
      {rows.map((s) => {
        const st = students.data?.find((x) => x.id === s.studentId);
        return (
          <div key={s.id} className="settings-row">
            {st && <Avatar name={st.displayName} color={st.color} size={28} />}
            <div className="who">
              <strong>{s.assignmentTitle}</strong>
              <span className="muted small">
                {[st?.displayName, s.courseTitle, when(s.submittedAt)].filter(Boolean).join(' · ')}
              </span>
            </div>
            {s.needsReview > 0 && <Pill tone="danger">{t('queue.toCheck', { n: s.needsReview })}</Pill>}
            <div className="actions">
              <Link
                className="btn btn-small btn-primary"
                to={`/review/${s.id}`}
                aria-label={t('queue.gradeLabel', { title: s.assignmentTitle })}
              >
                {t('queue.grade')}
              </Link>
            </div>
          </div>
        );
      })}
    </Card>
  );
}
