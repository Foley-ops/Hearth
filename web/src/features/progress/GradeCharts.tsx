import { useState } from 'react';
import type { Student } from '../../api/types';
import { EmptyState, SelectField } from '../../components';
import { BarChart, DotTimeline, LineChart, type TimelinePoint } from '../../components/charts/charts';
import { t } from '../../i18n';
import { ChartCard } from './cards';
import { chartId } from './FlagCards';
import { toneOf } from './ReadingCharts';
import { shortDate, type CourseCharts, type GradedItem, type Summary } from './types';

const SHAPE: Record<GradedItem['kind'], TimelinePoint['shape']> = {
  practice: 'circle',
  test: 'square',
  project: 'diamond',
};

/** C1 for the chosen course, C2 practice vs tests, and C3 once the hint tutor exists. */
export function GradeCharts({ s, student }: { s: Summary; student: Student }) {
  const [chosen, setChosen] = useState<string | null>(null);
  if (s.courses.length === 0) return <EmptyState>{t('progress.noGrades')}</EmptyState>;
  const course: CourseCharts = s.courses.find((c) => c.courseId === chosen) ?? s.courses[0];
  const tone = toneOf(student);
  const flags = s.flags.shown.concat(s.flags.waiting).filter((f) => f.subject === course.courseId);
  const c1Flag = flags.find((f) => ['grade_drift', 'slow_slide', 'consecutive_declines'].includes(f.rule));
  const gapFlag = flags.find((f) => f.rule === 'practice_test_gap');
  const items = course.c1.items;
  // The marks a "declines" flag is about are the last ones it lists.
  const declines =
    (c1Flag?.rule === 'consecutive_declines' && (c1Flag.numbers.percents as number[] | undefined)?.length) || 0;
  const declineKind = c1Flag?.rule === 'consecutive_declines' ? String(c1Flag.numbers.kind ?? '').toLowerCase() : '';
  const lastOfKind = items
    .map((it, i) => ({ it, i }))
    .filter(({ it }) => it.kind === declineKind)
    .slice(-declines)
    .map(({ i }) => i);
  const points: TimelinePoint[] = items.map((it, i) => ({
    on: it.on,
    value: it.percent,
    shape: SHAPE[it.kind],
    group: t(`progress.kind_${it.kind}`),
    label: it.mapped ? `${it.title} ${t('progress.mappedMark')}` : it.title,
    flagged: declines > 0 && lastOfKind.includes(i),
  }));
  const mapped = items.some((it) => it.mapped);
  const c2 = course.c2;
  // The weekly lines count mastery levels as percent (the headline does not), so the note says so
  // when a shown week holds one, as C1's note does.
  const c2Mapped = c2.some((w) => w.mapped);
  // C2's headline numbers come from the summary (every scored item in the 8 weeks, counted once;
  // mastery levels are drawn on the lines but never stated as accuracy, so they are not in them).
  const p = course.c2Mean.practice == null ? null : Math.round(course.c2Mean.practice);
  const q = course.c2Mean.test == null ? null : Math.round(course.c2Mean.test);
  // A null test mean can also mean every quiz was graded by mastery level while the line still draws
  // them, so "no quizzes yet" is said only when the quiz line is empty too.
  const noQuizzes = q == null && c2.every((w) => w.test == null);
  const c2Title = gapFlag
    ? gapFlag.title
    : p != null && q != null
      ? t('progress.c2Vs', { p, q })
      : noQuizzes && p != null
        ? t('progress.c2PracticeOnly')
        : t('progress.c2Title', { course: course.title });
  // A shown gap flag owns the sentence too, so the title, the note and the flag card share one window.
  const c2Finding = gapFlag
    ? t('progress.c2Gap', { n: Math.round(Number(gapFlag.numbers.gap)) })
    : noQuizzes
      ? t('progress.c2NoQuizzes', { course: course.title })
      : p == null || q == null
        ? null
        : p > q
          ? t('progress.c2Gap', { n: p - q })
          : t('progress.c2NoGap');
  const c3 = s.courses.filter((c) => c.c3 && (c.c3.assistedN > 0 || c.c3.unassistedN > 0));
  return (
    <>
      {s.courses.length > 1 && (
        <SelectField label={t('progress.course')} value={course.courseId} onChange={(e) => setChosen(e.target.value)}>
          {s.courses.map((c) => (
            <option key={c.courseId} value={c.courseId}>
              {c.title}
            </option>
          ))}
        </SelectField>
      )}
      <div className="chart-grid">
        <ChartCard id={chartId('C1', course.courseId)} explain={t('progress.c1Explain')}>
          {items.length === 0 ? (
            <EmptyState>{t('progress.c1Empty')}</EmptyState>
          ) : (
            <DotTimeline
              title={
                c1Flag
                  ? c1Flag.title
                  : course.c1.baseline
                    ? t('progress.c1Steady', { course: course.title })
                    : t('progress.c1SoFar', { course: course.title })
              }
              label={t('progress.c1Label', { name: student.displayName, course: course.title })}
              points={points}
              trend={{ name: t('progress.ewma'), values: course.c1.ewma }}
              band={
                course.c1.baseline
                  ? { low: course.c1.baseline.low, high: course.c1.baseline.high, name: t('progress.usualRange') }
                  : undefined
              }
              tone={tone}
              unit="%"
              note={t(mapped ? 'progress.c1NoteMapped' : 'progress.c1Note', { n: course.c1.baseline?.items ?? 8 })}
            />
          )}
        </ChartCard>
        <ChartCard id={chartId('C2', course.courseId)} explain={t('progress.c2Explain')}>
          {c2.every((w) => w.practice == null && w.test == null) ? (
            <EmptyState>{t('progress.c2Empty')}</EmptyState>
          ) : (
            <LineChart
              title={c2Title}
              label={t('progress.c2Label', { course: course.title })}
              x={c2.map((w) => shortDate(w.weekStart))}
              series={[
                { name: t('progress.kind_practice'), values: c2.map((w) => w.practice), tone, dots: true },
                {
                  name: t('progress.kind_test'),
                  values: c2.map((w) => w.test),
                  tone: 'muted',
                  dashed: true,
                  dots: true,
                },
              ]}
              yMax={100}
              unit="%"
              note={
                <>
                  {t(c2Mapped ? 'progress.c2NoteMapped' : 'progress.c2Note')}
                  {c2Finding && (
                    <>
                      <br />
                      {c2Finding}
                    </>
                  )}
                </>
              }
            />
          )}
        </ChartCard>
        {s.tutorUsed && c3.length > 0 && (
          <ChartCard id={chartId('C3')} explain={t('progress.c3Explain')}>
            <BarChart
              title={t('progress.c3Title')}
              categories={c3.map((c) => c.title)}
              series={[
                { name: t('progress.withHints'), values: c3.map((c) => c.c3?.assistedPct ?? null), tone: 'muted' },
                { name: t('progress.withoutHints'), values: c3.map((c) => c.c3?.unassistedPct ?? null), tone },
              ]}
              unit="%"
            />
          </ChartCard>
        )}
      </div>
    </>
  );
}
