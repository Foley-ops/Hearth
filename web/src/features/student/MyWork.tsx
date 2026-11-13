import { StudentChecks } from './StudentAssessment';
import { Link } from 'react-router';
import { useCommand } from '../../api/hooks';
import { Card, EmptyState, Pill, type Tone } from '../../components';
import { t } from '../../i18n';
import { addDays, mondayOf, shortDate, todayIn } from '../../lib/time';
import type { Assignment } from '../gradebook/types';
import { useStudent } from './StudentShell';

const OPEN = ['todo', 'in_progress', 'returned'];
const STATUS: Record<Assignment['status'], [string, Tone]> = {
  todo: ['To do', 'neutral'],
  in_progress: ['In progress', 'primary'],
  submitted: ['Turned in', 'success'],
  graded: ['Graded', 'success'],
  returned: ['Needs fixing', 'warn'],
};

export function groupWork(list: Assignment[], today: string) {
  const sunday = addDays(mondayOf(today), 6);
  const open = list.filter((a) => OPEN.includes(a.status));
  return {
    overdue: open.filter((a) => a.dueDate && a.dueDate < today),
    today: list.filter((a) => a.dueDate === today),
    week: list.filter((a) => a.dueDate && a.dueDate > today && a.dueDate <= sunday),
  };
}

export function WorkRow({ a }: { a: Assignment }) {
  const [label, tone] = STATUS[a.status];
  return (
    <Link to={`/student/work/${a.id}`} className="work-row">
      <div className="who">
        <strong>{a.title}</strong>
        <span className="small muted">
          {a.courseTitle}
          {a.dueDate ? ` · ${t('portal.due', { date: shortDate(a.dueDate) })}` : ''}
        </span>
      </div>
      <Pill tone={tone}>{label}</Pill>
    </Link>
  );
}

export function MyWork() {
  const { me, studentId } = useStudent();
  const today = todayIn(me.household.timezone);
  const list = useCommand<Assignment[]>('assignment.list', { studentId });
  const g = groupWork(list.data ?? [], today);
  const section = (title: string, items: Assignment[], empty: string) => (
    <Card title={title}>
      {items.length === 0 ? <EmptyState>{empty}</EmptyState> : items.map((a) => <WorkRow key={a.id} a={a} />)}
    </Card>
  );
  return (
    <>
      <h1>{t('portal.myWork')}</h1>
      <StudentChecks />
      {g.overdue.length > 0 && section(t('portal.overdue'), g.overdue, '')}
      {section(t('portal.dueToday'), g.today, t('portal.nothingDueToday'))}
      {section(t('portal.thisWeek'), g.week, t('portal.nothingThisWeek'))}
    </>
  );
}
