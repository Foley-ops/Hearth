import { useState } from 'react';
import type { Student } from '../../api/types';
import { EmptyState, SelectField } from '../../components';
import { BarChart } from '../../components/charts/charts';
import { t } from '../../i18n';
import { ChartCard } from './cards';
import { chartId } from './FlagCards';
import { toneOf } from './ReadingCharts';
import { shortDate, type AdherenceWeek, type Summary } from './types';

const ALL = '';
const r1 = (n: number) => Math.round(n * 10) / 10;

/** Sum the subjects' weeks into one series. */
function total(subjects: { weeks: AdherenceWeek[] }[]): AdherenceWeek[] {
  const first = subjects[0]?.weeks ?? [];
  return first.map((w, i) => ({
    weekStart: w.weekStart,
    plannedHours: subjects.reduce((s, x) => s + (x.weeks[i]?.plannedHours ?? 0), 0),
    doneHours: subjects.reduce((s, x) => s + (x.weeks[i]?.doneHours ?? 0), 0),
    carryOvers: subjects.reduce((s, x) => s + (x.weeks[i]?.carryOvers ?? 0), 0),
  }));
}

/** D1 schedule adherence: planned vs done hours per week, carry-overs as a line (PROGRESS_ANALYTICS §3). */
export function HabitsChart({ s, student }: { s: Summary; student: Student }) {
  const [subject, setSubject] = useState(ALL);
  if (s.d1.length === 0) return <EmptyState>{t('progress.noSchedule')}</EmptyState>;
  const chosen = s.d1.find((d) => d.subject === subject);
  const weeks = chosen ? chosen.weeks : total(s.d1);
  const flags = s.flags.shown.concat(s.flags.waiting).filter((f) => f.rule === 'carry_over_buildup');
  // A flag is about one subject: its sentence titles the chart only when that subject is on screen.
  const flag = chosen ? flags.find((f) => f.subject === chosen.subject) : undefined;
  const planned = weeks.reduce((a, w) => a + w.plannedHours, 0);
  const done = weeks.reduce((a, w) => a + w.doneHours, 0);
  return (
    <>
      <SelectField label={t('progress.subject')} value={subject} onChange={(e) => setSubject(e.target.value)}>
        <option value={ALL}>{t('progress.allSubjects')}</option>
        {s.d1.map((d) => (
          <option key={d.subject} value={d.subject}>
            {d.subject}
          </option>
        ))}
      </SelectField>
      <div className="chart-grid">
        <ChartCard id={chartId('D1')} explain={t('progress.d1Explain')}>
          <BarChart
            title={flag ? flag.title : t('progress.d1Title', { done: r1(done), planned: r1(planned) })}
            label={t('progress.d1Label', { name: student.displayName })}
            categories={weeks.map((w) => shortDate(w.weekStart))}
            series={[
              { name: t('progress.planned'), values: weeks.map((w) => r1(w.plannedHours)), tone: 'muted' },
              { name: t('progress.done'), values: weeks.map((w) => r1(w.doneHours)), tone: toneOf(student) },
            ]}
            overlay={{ name: t('progress.carryOvers'), values: weeks.map((w) => w.carryOvers), tone: 'amber' }}
            unit={t('progress.hours')}
            note={t('progress.d1Note')}
          />
        </ChartCard>
      </div>
    </>
  );
}
