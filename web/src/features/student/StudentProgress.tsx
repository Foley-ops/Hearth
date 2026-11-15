import { Navigate } from 'react-router';
import { useCommand } from '../../api/hooks';
import { ProgressBar } from '../../components';
import { t } from '../../i18n';
import { useStudent } from './StudentShell';

type ChapterState = 'done' | 'current' | 'todo';

/** `progress.studentView` (PROGRESS_ANALYTICS §6). */
export interface StudentView {
  enabled: boolean;
  younger: boolean;
  /** The current term's name, or null when today is in no term. */
  term: string | null;
  /** The guardian turned class trends on (always true in an adult's preview). */
  showGrades: boolean;
  shelf: { title: string; finishedOn: string; days: number }[];
  stickers: number;
  readingNow: string | null;
  streakDays: number;
  fastestBook: { title: string; finishedOn: string; days: number } | null;
  longestBook: { title: string; finishedOn: string; days: number } | null;
  textbooks: {
    title: string;
    done: number;
    total: number;
    doneThisWeek: number;
    gettingFaster: boolean;
    /** `n` is the chapter's place in the book; `number` its printed number, shown when present. */
    chapters: { n: number; number: string | null; title: string | null; state: ChapterState }[];
  }[];
  courses: { title: string; direction: 'up' | 'steady' | 'down' }[];
}

const SPINES = ['blue', 'amber', 'plum', 'teal'];
/** Days shown as squares under the reading streak. */
const STREAK_SQUARES = 14;

/** The books finished this term, as spines on a shelf (taller for longer reads), and room for the next. */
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
      <li aria-hidden="true" className="spine spine-next">
        +
      </li>
    </ul>
  );
}

const ARROW: Record<StudentView['courses'][number]['direction'], string> = { up: '↗', steady: '→', down: '↘' };

function chapterName(c: { n: number; number: string | null; title: string | null }) {
  const n = c.number ?? c.n;
  return c.title ? t('myProgress.chapterLabel', { n, title: c.title }) : t('myProgress.chapterNumber', { n });
}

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
  const streakOn = Math.min(v.streakDays, STREAK_SQUARES);
  return (
    <div className="page my-progress">
      <header className="page-header">
        <div className="titles">
          {v.term && <span className="eyebrow">{v.term}</span>}
          <h1>{t('myProgress.title')}</h1>
        </div>
      </header>
      <section className="card progress-block" aria-labelledby="shelf-h">
        <div className="block-head">
          <h2 id="shelf-h">{t('myProgress.booksFinished', { n: v.shelf.length })}</h2>
          {v.readingNow && <span className="block-aside">{t('myProgress.readingNow', { title: v.readingNow })}</span>}
        </div>
        <Shelf books={v.shelf} />
        {v.shelf.length === 0 && <p className="muted">{t('myProgress.noBooksYet', { name })}</p>}
        <div className="stat-row">
          <div className="stat-tile stat-tile-streak">
            <span className="stat-label">{t('myProgress.streak')}</span>
            <strong className="stat-big">{t('myProgress.days', { n: v.streakDays })}</strong>
            <div aria-hidden="true" className="streak-days">
              {Array.from({ length: STREAK_SQUARES }, (_, i) => (
                <span key={i} className={i >= STREAK_SQUARES - streakOn ? 'on' : undefined} />
              ))}
            </div>
          </div>
          {v.fastestBook && (
            <div className="stat-tile">
              <span className="stat-label">{t('myProgress.quickest')}</span>
              <strong className="stat-book">{v.fastestBook.title}</strong>
              <span className="stat-sub">{t('myProgress.days', { n: v.fastestBook.days })}</span>
            </div>
          )}
          {v.longestBook && (
            <div className="stat-tile">
              <span className="stat-label">{t('myProgress.biggest')}</span>
              <strong className="stat-book">{v.longestBook.title}</strong>
              <span className="stat-sub">{t('myProgress.finishedIt', { n: v.longestBook.days })}</span>
            </div>
          )}
        </div>
      </section>
      {v.textbooks.map((b, i) => {
        const current = b.chapters.find((c) => c.state === 'current');
        return (
          <section key={i} className="card progress-block" aria-labelledby={`tb-${i}`}>
            <div className="block-head">
              <h2 id={`tb-${i}`}>{b.title}</h2>
              <span className="tb-week">{t('myProgress.thisWeek', { n: b.doneThisWeek })}</span>
            </div>
            <div className="tb-bar">
              <div className="tb-label">
                <span>{t('myProgress.ofSections', { done: b.done, total: b.total })}</span>
                {current && <span className="muted">{chapterName(current)}</span>}
              </div>
              <ProgressBar
                value={b.done}
                max={b.total}
                label={t('myProgress.ofSections', { done: b.done, total: b.total })}
              />
            </div>
            {b.chapters.length > 0 && (
              <ol className="chapter-strip" aria-label={t('myProgress.chapters')}>
                {b.chapters.map((c) => (
                  <li key={c.n} className={`chapter-${c.state}`} title={chapterName(c)}>
                    <span aria-hidden="true">{c.number ?? c.n}</span>
                    <span className="visually-hidden">
                      {chapterName(c)}: {t(`myProgress.chapter_${c.state}`)}
                    </span>
                  </li>
                ))}
              </ol>
            )}
            <p className="progress-note">
              <strong>{b.gettingFaster ? t('myProgress.gettingFasterLead') : t('myProgress.steady')}</strong>{' '}
              {b.gettingFaster ? t('myProgress.gettingFasterBody') : t('myProgress.steadyBody')}
            </p>
          </section>
        );
      })}
      <section className="card progress-block" aria-labelledby="classes-h">
        <h2 id="classes-h">{t('myProgress.classes')}</h2>
        {!v.showGrades ? (
          <p className="muted">{t('myProgress.askParent')}</p>
        ) : v.courses.length === 0 ? (
          <p className="muted">{t('myProgress.noTrendsYet')}</p>
        ) : (
          <ul className="trend-grid">
            {v.courses.map((c) => (
              <li key={c.title} className="trend-tile">
                <span className="trend-course">{c.title}</span>
                <span className={`trend-dir trend-${c.direction}`}>
                  <span aria-hidden="true">{ARROW[c.direction]}</span> {t(`myProgress.dir_${c.direction}`)}
                </span>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
