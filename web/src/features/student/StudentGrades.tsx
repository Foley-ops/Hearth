import { useCommand } from '../../api/hooks';
import { attachmentUrl } from '../../api/call';
import { Card, EmptyState } from '../../components';
import { CollegePrepBadge } from '../../components/CollegePrepBadge';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import { gradeText } from '../gradebook/GradebookPage';
import type { Course, Gradebook } from '../gradebook/types';
import { useStudent } from './StudentShell';

function CourseGrades({ course, studentId }: { course: Course; studentId: string }) {
  const gb = useCommand<Gradebook>('gradebook.course', { courseId: course.id, studentId });
  const graded = (gb.data?.rows ?? []).filter((r) => r.grade);
  return (
    <Card
      title={
        <>
          {course.title} <CollegePrepBadge show={!!course.collegePrep} />
        </>
      }
      actions={gb.data ? <strong>{gb.data.average.display}</strong> : null}
    >
      {graded.length === 0 ? (
        <EmptyState>{t('sgrades.none')}</EmptyState>
      ) : (
        <ul className="plain-list">
          {graded.map((r) => (
            <li key={r.assignment.id} className="grade-line">
              <span>{r.assignment.title}</span>
              <strong>{gradeText(r, course.gradingScheme)}</strong>
              {r.grade?.feedback && <span className="small muted">{r.grade.feedback}</span>}
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

/** Grades, only when the guardian lets this student see them. Nothing is fetched otherwise. */
export function StudentGrades() {
  const { me, studentId } = useStudent();
  const allowed = me.student?.canSeeGrades ?? false;
  const courses = useCommand<Course[]>('course.list', { studentId }, { enabled: allowed });
  return (
    <>
      <h1>{t('portal.grades')}</h1>
      {!allowed ? (
        <EmptyState>{t('sgrades.hidden')}</EmptyState>
      ) : (
        (courses.data ?? []).map((c) => <CourseGrades key={c.id} course={c} studentId={studentId} />)
      )}
    </>
  );
}

interface PortfolioItem {
  id: string;
  onDate: string;
  sourceType: 'submission' | 'attachment' | 'note';
  sourceId: string;
  caption: string | null;
  subjectName: string | null;
  mime: string | null;
}

/** Read-only view of the work samples a grown-up starred. */
export function StudentPortfolio() {
  const { studentId } = useStudent();
  const items = useCommand<PortfolioItem[]>('portfolio.list', { studentId });
  const list = items.data ?? [];
  return (
    <>
      <h1>{t('portal.portfolio')}</h1>
      {list.length === 0 && items.isSuccess && <EmptyState>{t('sportfolio.empty')}</EmptyState>}
      <ul className="portfolio-grid">
        {list.map((p) => (
          <li key={p.id}>
            {p.sourceType === 'attachment' && p.mime?.startsWith('image/') && (
              <img src={attachmentUrl(p.sourceId)} alt={p.caption ?? t('student.photo')} />
            )}
            <strong>{p.caption ?? t('sportfolio.sample')}</strong>
            <span className="small muted">{[p.subjectName, shortDate(p.onDate)].filter(Boolean).join(' · ')}</span>
          </li>
        ))}
      </ul>
    </>
  );
}
