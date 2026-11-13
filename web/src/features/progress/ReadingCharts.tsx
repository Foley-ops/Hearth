import type { Student } from '../../api/types';
import { EmptyState } from '../../components';
import { BarChart, LineChart, type Tone } from '../../components/charts/charts';
import { t } from '../../i18n';
import { ChartCard } from './cards';
import { chartId } from './FlagCards';
import { shortDate, type Summary } from './types';

/** The student's palette color as a chart tone. */
const STUDENT_TONES: Tone[] = ['blue', 'amber', 'plum', 'teal'];

export function toneOf(s: Student): Tone {
  return STUDENT_TONES.find((x) => x === s.color) ?? 'blue';
}

const median = (xs: number[]) => {
  if (!xs.length) return null;
  const a = [...xs].sort((p, q) => p - q);
  const m = Math.floor(a.length / 2);
  return a.length % 2 ? a[m] : (a[m - 1] + a[m]) / 2;
};

/** A1 days to finish each book (with the running median) and A2 reading pace. */
export function ReadingCharts({ s, student }: { s: Summary; student: Student }) {
  const tone = toneOf(student);
  const books = s.a1.books;
  const flagged = s.flags.shown
    .concat(s.flags.waiting)
    .filter((f) => f.rule === 'long_book')
    .map((f) => books.findIndex((b) => b.entryId === f.subject))
    .filter((i) => i >= 0);
  const recent = median(books.slice(-5).map((b) => b.days));
  const weeks = s.a2.weeks;
  const lastFour = median(weeks.slice(-4).map((w) => w.value));
  const unit = t(`progress.unit_${s.a2.unit}`);
  return (
    <div className="chart-grid">
      <ChartCard id={chartId('A1')} explain={t('progress.a1Explain')}>
        {books.length === 0 ? (
          <EmptyState>{t('progress.a1Empty')}</EmptyState>
        ) : (
          <BarChart
            title={t('progress.a1Title', { name: student.displayName, n: Math.round(recent ?? 0) })}
            label={t('progress.a1Label', { name: student.displayName })}
            categories={books.map((b) => (b.readTogether ? `${b.title} ${t('progress.together')}` : b.title))}
            series={[{ name: t('progress.days'), values: books.map((b) => b.days), tone }]}
            overlay={{ name: t('progress.runningMedian'), values: books.map((b) => b.rollingMedian), tone: 'muted' }}
            flagged={flagged}
            note={t('progress.a1Sub')}
          />
        )}
      </ChartCard>
      <ChartCard id={chartId('A2')} explain={t('progress.a2Explain', { unit })}>
        {weeks.every((w) => w.value === 0) ? (
          <EmptyState>{t('progress.a2Empty')}</EmptyState>
        ) : (
          <LineChart
            title={t('progress.a2Title', { n: Math.round((lastFour ?? 0) * 10) / 10, unit })}
            label={t('progress.a2Label', { name: student.displayName, unit })}
            x={weeks.map((w) => shortDate(w.weekStart))}
            series={[{ name: student.displayName, values: weeks.map((w) => w.value), tone, dots: true }]}
            unit={unit}
            note={t('progress.a2Sub', { unit })}
          />
        )}
      </ChartCard>
    </div>
  );
}
