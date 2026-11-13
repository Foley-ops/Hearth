import { useState } from 'react';
import type { Student } from '../../api/types';
import { EmptyState, SelectField } from '../../components';
import { BarChart, BurnUp, Heatmap } from '../../components/charts/charts';
import { t } from '../../i18n';
import { ChartCard } from './cards';
import { chartId } from './FlagCards';
import { toneOf } from './ReadingCharts';
import { shortDate, type Summary, type TextbookCharts as Book } from './types';

const fmt1 = (n: number) => Math.round(n * 10) / 10;

/** B1, B2 and B3 for the chosen textbook (PROGRESS_ANALYTICS §3). */
export function TextbookCharts({ s, student }: { s: Summary; student: Student }) {
  const [chosen, setChosen] = useState<string | null>(null);
  if (s.textbooks.length === 0) return <EmptyState>{t('progress.noTextbooks')}</EmptyState>;
  const book: Book = s.textbooks.find((b) => b.textbookId === chosen) ?? s.textbooks[0];
  const tone = toneOf(student);
  const flags = s.flags.shown.concat(s.flags.waiting).filter((f) => f.subject === book.textbookId);
  const slowdown = flags.find((f) => f.rule === 'section_slowdown');
  const behind = flags.find((f) => f.rule === 'behind_plan');
  const sections = book.b1.sections;
  const flaggedLabels = slowdown
    ? ([] as string[]).concat((slowdown.numbers.section as string) ?? [], (slowdown.numbers.sections as string[]) ?? [])
    : [];
  const flagged = sections.map((x, i) => (flaggedLabels.includes(x.label) ? i : -1)).filter((i) => i >= 0);
  const b2 = book.b2;
  const unit = t(`progress.unitKind_${b2.unitKind}`);
  // The plan is counted through last week (this week is not over); done counts everything so far.
  const doneNow = b2.doneNow;
  const plannedNow = b2.plannedNow;
  const b2Title = b2.finished
    ? t('progress.b2Finished')
    : b2.behindBy <= 0
      ? t('progress.b2Ahead')
      : behind
        ? behind.title
        : t('progress.b2SlightlyBehind');
  const b2Note =
    b2.behindBy > 0 && !behind
      ? t('progress.b2NotFlagged', { n: b2.behindBy, done: doneNow, planned: plannedNow })
      : t('progress.b2Counts', { done: doneNow, planned: plannedNow, total: b2.total, unit });
  const hasMastery = book.b3.some((c) => c.firstTryPct != null);
  return (
    <>
      {s.textbooks.length > 1 && (
        <SelectField label={t('progress.book')} value={book.textbookId} onChange={(e) => setChosen(e.target.value)}>
          {s.textbooks.map((b) => (
            <option key={b.textbookId} value={b.textbookId}>
              {b.title}
            </option>
          ))}
        </SelectField>
      )}
      <div className="chart-grid">
        <ChartCard id={chartId('B1', book.textbookId)} explain={t('progress.b1Explain')}>
          {sections.length === 0 ? (
            <EmptyState>{t('progress.b1Empty')}</EmptyState>
          ) : (
            <BarChart
              title={slowdown ? slowdown.title : t('progress.b1Steady', { book: book.title })}
              label={t('progress.b1Label', { name: student.displayName, book: book.title })}
              categories={sections.map((x) => x.label)}
              series={[{ name: t('progress.activeMinutes'), values: sections.map((x) => x.activeMinutes), tone }]}
              dots={{ name: t('progress.calendarDays'), values: sections.map((x) => x.calendarDays), tone: 'muted' }}
              band={
                book.b1.p25 != null && book.b1.p75 != null
                  ? { low: book.b1.p25, high: book.b1.p75, name: t('progress.middleHalf') }
                  : undefined
              }
              flagged={flagged}
              unit={t('progress.minutes')}
              note={
                book.b1.median != null
                  ? t('progress.b1Note', { median: fmt1(book.b1.median), n: book.b1.sample })
                  : t('progress.b1NoBand')
              }
            />
          )}
        </ChartCard>
        <ChartCard id={chartId('B2', book.textbookId)} explain={t('progress.b2Explain', { unit })}>
          {b2.weeks.length === 0 ? (
            <EmptyState>{t('progress.b2Empty')}</EmptyState>
          ) : (
            <BurnUp
              title={b2Title}
              label={t('progress.b2Label', { book: book.title, unit })}
              weeks={b2.weeks.map(shortDate)}
              planned={b2.planned}
              done={b2.done}
              total={b2.total}
              tone={tone}
              projection={
                b2.projection
                  ? {
                      likely: shortDate(b2.projection.likely),
                      early: shortDate(b2.projection.early),
                      late: b2.projection.late ? shortDate(b2.projection.late) : null,
                    }
                  : undefined
              }
              note={b2Note}
            />
          )}
        </ChartCard>
        <ChartCard id={chartId('B3', book.textbookId)} explain={t('progress.b3Explain')}>
          {!hasMastery ? (
            <EmptyState>{t('progress.b3Empty')}</EmptyState>
          ) : (
            <Heatmap
              title={t('progress.b3Title', { book: book.title })}
              cells={book.b3.map((c) => ({ label: c.label, value: c.firstTryPct, band: c.band }))}
            />
          )}
        </ChartCard>
      </div>
    </>
  );
}
