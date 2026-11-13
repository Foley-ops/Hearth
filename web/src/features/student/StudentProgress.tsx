import { Navigate } from 'react-router';
import { useCommand } from '../../api/hooks';
import { ProgressBar } from '../../components';
import { t } from '../../i18n';
import { useStudent } from './StudentShell';

/** `progress.studentView` (PROGRESS_ANALYTICS §6). */
export interface StudentView {
  enabled: boolean;
  younger: boolean;
  shelf: { title: string; finishedOn: string; days: number }[];
  stickers: number;
  readingNow: string | null;
  streakDays: number;
  fastestBook: { title: string; finishedOn: string; days: number } | null;
  longestBook: { title: string; finishedOn: string; days: number } | null;
  textbooks: { title: string; done: number; total: number; doneThisWeek: number; gettingFaster: boolean }[];
  courses: { title: string; direction: 'up' | 'steady' | 'down' }[];
}

const SPINES = ['blue', 'amber', 'plum', 'teal'];

/** The books finished this term, as spines on a shelf (taller for longer reads). */
function Shelf({ books }: { books: StudentView['shelf'] }) {
  return (
    <ul className="book-shelf" aria-label={t('myProgress.shelf')}>
      {books.map((b, i) => (
        <li
          key={`${b.title}-${i}`}
          className={`spine spine-${SPINES[i % SPINES.length]}`}
          style={{ height: `${Math.min(160, 96 + b.days * 3)}px` }}
          title={t('myProgress.spineTip', { title: b.title, days: b.days })}
        >
          <span>{b.title}</span>
        </li>
      ))}
    </ul>
  );
}

const ARROW: Record<StudentView['courses'][number]['direction'], string> = { up: '↗', steady: '→', down: '↘' };

/**
 * `/student/progress`: growth, not alarms. A shelf of finished books, the reading streak, personal
 * bests, textbook progress and, only if a guardian turned it on, a trend arrow per class. Never red
 * flags, percentiles or comparisons with anyone else. Younger students see the shelf and stickers only.
 */
export function StudentProgress() {
  const { me } = useStudent();
  const view = useCommand<StudentView>('progress.studentView', {});
  const v = view.data;
  if (view.isPending) return <p className="muted">{t('common.loading')}</p>;
  if (!v || !v.enabled) return <Navigate to="/student/today" replace />;
  const name = me.student?.displayName ?? '';
  if (v.younger) {
    return (
      <div className="page my-progress young-progress">
        <h1>{t('myProgress.title')}</h1>
        <p className="sticker-count" aria-label={t('myProgress.stickersLabel', { n: v.stickers })}>
          {Array.from({ length: Math.min(v.stickers, 30) }, (_, i) => (
            <span key={i} aria-hidden="true" className="sticker">
              ★
            </span>
          ))}
          <strong>{t('myProgress.stickers', { n: v.stickers })}</strong>
        </p>
        {v.shelf.length > 0 ? <Shelf books={v.shelf} /> : <p>{t('myProgress.noBooksYet', { name })}</p>}
      </div>
    );
  }
  return (
    <div className="page my-progress">
      <h1>{t('myProgress.title')}</h1>
      <section className="card" aria-labelledby="shelf-h">
        <h2 id="shelf-h">{t('myProgress.booksFinished', { n: v.shelf.length })}</h2>
        {v.shelf.length > 0 ? (
          <Shelf books={v.shelf} />
        ) : (
          <p className="muted">{t('myProgress.noBooksYet', { name })}</p>
        )}
        {v.readingNow && <p className="small">{t('myProgress.readingNow', { title: v.readingNow })}</p>}
      </section>
      <div className="stat-row">
        <div className="card stat-card">
          <span className="small muted">{t('myProgress.streak')}</span>
          <strong>{t('myProgress.days', { n: v.streakDays })}</strong>
        </div>
        {v.fastestBook && (
          <div className="card stat-card">
            <span className="small muted">{t('myProgress.quickest')}</span>
            <strong>{v.fastestBook.title}</strong>
            <span className="small">{t('myProgress.days', { n: v.fastestBook.days })}</span>
          </div>
        )}
        {v.longestBook && (
          <div className="card stat-card">
            <span className="small muted">{t('myProgress.biggest')}</span>
            <strong>{v.longestBook.title}</strong>
            <span className="small">{t('myProgress.finishedIt', { n: v.longestBook.days })}</span>
          </div>
        )}
      </div>
      {v.textbooks.map((b) => (
        <section key={b.title} className="card" aria-labelledby={`tb-${b.title}`}>
          <h2 id={`tb-${b.title}`}>{b.title}</h2>
          <p>{t('myProgress.thisWeek', { n: b.doneThisWeek })}</p>
          <ProgressBar
            value={b.done}
            max={b.total}
            label={t('myProgress.ofSections', { done: b.done, total: b.total })}
          />
          <p className="small muted">{t('myProgress.ofSections', { done: b.done, total: b.total })}</p>
          <p>{b.gettingFaster ? t('myProgress.gettingFaster') : t('myProgress.steady')}</p>
        </section>
      ))}
      <section className="card" aria-labelledby="classes-h">
        <h2 id="classes-h">{t('myProgress.classes')}</h2>
        {v.courses.length === 0 ? (
          <p className="muted">{t('myProgress.askParent')}</p>
        ) : (
          <ul className="plain-list">
            {v.courses.map((c) => (
              <li key={c.title}>
                <span aria-hidden="true">{ARROW[c.direction]}</span> {c.title}: {t(`myProgress.dir_${c.direction}`)}
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
