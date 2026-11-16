import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Card } from '../../components';
import { t } from '../../i18n';
import { hoursText } from '../../lib/time';
import type { Totals } from './types';

export function TotalsPanel({
  from,
  to,
  students,
  syncNote,
  enabled = true,
}: {
  from: string;
  to: string;
  students: Student[];
  syncNote?: string;
  /** False until the week's range is final (the household's time zone has loaded). */
  enabled?: boolean;
}) {
  const totals = useCommand<Totals>('schedule.totals', { from, to }, { enabled });
  const d = totals.data;
  const row = (label: string, value: string) => (
    <div className="stat-row" key={label}>
      <span>{label}</span>
      <strong>{value}</strong>
    </div>
  );
  return (
    <Card title={t('week.totals')}>
      {row(t('week.done'), d ? t('week.doneOf', { done: d.done, total: d.total }) : '–')}
      {students.map((s) => {
        const st = d?.students.find((x) => x.studentId === s.id);
        return row(t('week.ownLessons', { name: s.displayName }), hoursText(st?.academicMin ?? 0));
      })}
      {row(t('week.legendTogether'), hoursText(d?.togetherMin ?? 0))}
      {row(t('week.legendLife'), hoursText(d?.lifeMin ?? 0))}
      <p className="muted" style={{ margin: '4px 0 0', fontSize: 12, lineHeight: 1.5 }}>
        {t('week.totalsNote')}
        {syncNote ? ` ${syncNote}` : ''}
      </p>
    </Card>
  );
}
