import { t } from '../../i18n';
import { addDays, mondayOf, zoned } from '../../lib/time';
import type { Occurrence } from './types';

/** First Monday on or before the 1st of `date`'s month, and the number of days to show. */
export function monthRange(date: string): { start: string; days: number; month: string } {
  const first = date.slice(0, 8) + '01';
  const start = mondayOf(first);
  const [y, m] = first.split('-').map(Number);
  const nextMonth = m === 12 ? `${y + 1}-01-01` : `${y}-${String(m + 1).padStart(2, '0')}-01`;
  let days = 0;
  while (addDays(start, days) < nextMonth || days % 7 !== 0) days++;
  return { start, days, month: first.slice(0, 7) };
}

export function MonthView({
  date,
  today,
  tz,
  occurrences,
  onPick,
}: {
  date: string;
  today: string;
  tz: string;
  occurrences: Occurrence[];
  onPick: (day: string) => void;
}) {
  const { start, days, month } = monthRange(date);
  const counts = new Map<string, { total: number; done: number }>();
  for (const o of occurrences) {
    if (o.source === 'external') continue;
    const d = zoned(o.start, tz).date;
    const c = counts.get(d) ?? { total: 0, done: 0 };
    c.total += 1;
    c.done += o.status === 'done' ? 1 : 0;
    counts.set(d, c);
  }
  const longDay = (d: string) =>
    new Date(`${d}T12:00:00`).toLocaleDateString('en-US', { weekday: 'long', month: 'long', day: 'numeric' });
  const heads = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  return (
    <section aria-label={t('week.monthLabel')} className="card-flat" style={{ padding: 12 }}>
      <div className="month-grid" aria-hidden="true" style={{ marginBottom: 6 }}>
        {heads.map((h) => (
          <div key={h} className="muted small" style={{ fontWeight: 600 }}>
            {h}
          </div>
        ))}
      </div>
      <div className="month-grid">
        {Array.from({ length: days }, (_, i) => {
          const d = addDays(start, i);
          const c = counts.get(d);
          const cls = ['month-day', d.slice(0, 7) !== month ? 'outside' : '', d === today ? 'today' : '']
            .filter(Boolean)
            .join(' ');
          return (
            <button key={d} type="button" className={cls} onClick={() => onPick(d)}>
              <span className="num">{Number(d.slice(8))}</span>
              <span className="visually-hidden"> {longDay(d)}</span>
              {c && <span className="counts">{t('week.monthCounts', { total: c.total, done: c.done })}</span>}
            </button>
          );
        })}
      </div>
    </section>
  );
}
