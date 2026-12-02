import { useQueries } from '@tanstack/react-query';
import { Fragment, useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router';
import { call, type ApiError } from '../../api/call';
import { AREAS, areaLabel } from '../../api/areas';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, SegmentedControl } from '../../components';
import { CollegePrepBadge } from '../../components/CollegePrepBadge';
import { CountsTowardChips, linksOf, useCourseLinks, type CourseLink } from '../../components/CountsToward';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import type { Balance, BalanceEvidence, BalanceRow } from './types';
import './SubjectBalance.css';

type Measure = 'work' | 'time' | 'credits';
const MEASURES: Measure[] = ['work', 'time', 'credits'];

/** Earlier school years the year picker looks at; it lists those with anything recorded. */
const EARLIER_YEARS = 5;

/** 1170 → "19 h 30 m", 45 → "45 m", 0 → "—". */
export function hm(minutes: number): string {
  if (!minutes) return '—';
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  if (!h) return `${m} m`;
  return m ? `${h} h ${m} m` : `${h} h`;
}

function credits(n: number): string {
  return String(Number(n.toFixed(2)));
}

/** "2026–27" → "2025–26" … (the same August–July labels as the server). */
function earlierYears(label: string, n: number): string[] {
  const start = Number(label.slice(0, 4));
  if (!Number.isFinite(start)) return [];
  return Array.from({ length: n }, (_, i) => {
    const y = start - 1 - i;
    return `${y}–${String((y + 1) % 100).padStart(2, '0')}`;
  });
}

function areaIndex(key: string): number {
  const i = (AREAS as readonly string[]).indexOf(key);
  return i < 0 ? AREAS.length : i;
}

function hasData(b: Balance): boolean {
  return b.rows.length > 0 || b.noArea.courses.length > 0 || b.unlinkedMinutes > 0;
}

function value(r: BalanceRow, m: Measure): number {
  if (m === 'time') return r.minutes;
  if (m === 'credits') return r.credits;
  return r.lessonsDone + r.assignmentsDone;
}

function barLabel(v: number, m: Measure): string {
  if (m === 'time') return hm(v);
  if (m === 'credits') return v ? t('balance.creditsShort', { n: credits(v) }) : '—';
  return t('balance.doneShort', { n: v });
}

/** The rule sentence of the evidence drawer. */
function ruleText(row: BalanceRow, year: string, current: boolean): string {
  const courses = row.evidence.filter((e) => e.kind === 'course');
  const start = Number(year.slice(0, 4));
  const from = `${shortDate(`${start}-08-01`)}, ${start}`;
  const to = current ? t('balance.today') : `${shortDate(`${start + 1}-07-31`)}, ${start + 1}`;
  const when = t('balance.ruleWhen', { from, to });
  if (courses.length === 0) return `${t('balance.ruleLines', { area: row.label })} ${when}`;
  const list = courses
    .map((c) => (c.subject ? t('balance.ruleCourse', { course: c.title, subject: c.subject }) : c.title))
    .join(t('balance.and'));
  const key = courses.length === 1 ? 'balance.ruleOne' : 'balance.ruleMany';
  return `${t(key, { courses: list, area: row.label })} ${when}`;
}

type Group = {
  name: string;
  items: { key: string; what: string; when: string; prep?: boolean; toward?: CourseLink[] }[];
};

/** `towardOf` gives a course's "Counts toward" links for this child (guardians; else none). */
function groups(row: BalanceRow, towardOf: (courseId: string) => CourseLink[]): Group[] {
  const of = (k: BalanceEvidence['kind']) => row.evidence.filter((e) => e.kind === k);
  const prep = new Set(row.courses.filter((c) => c.collegePrep).map((c) => c.id));
  const out: Group[] = [
    {
      name: t('balance.evCourses'),
      items: of('course').map((e) => ({
        key: e.id,
        what: e.subject ? t('balance.evCourse', { course: e.title, subject: e.subject }) : e.title,
        when: e.enrolled ? t('balance.enrolled') : '',
        prep: prep.has(e.id),
        toward: towardOf(e.id),
      })),
    },
    {
      name: t('balance.evLessons', { n: row.lessonsDone }),
      items: of('lesson').map((e) => ({ key: e.id, what: e.title, when: e.on ? shortDate(e.on) : '' })),
    },
    {
      name: t('balance.evAssignments', { n: row.assignmentsDone }),
      items: of('assignment').map((e) => ({ key: e.id, what: e.title, when: e.on ? shortDate(e.on) : '' })),
    },
    {
      name: t('balance.evTime', { time: hm(row.minutes) }),
      items: of('time').map((e, i) => ({
        key: `${e.id}-${e.on}-${i}`,
        what: e.title,
        when: `${e.on ? shortDate(e.on) : ''} · ${hm(e.minutes ?? 0)}`,
      })),
    },
    {
      name: t('balance.evLines'),
      items: of('line').map((e) => ({
        key: e.id,
        what: e.title,
        when: t('balance.creditsShort', { n: credits(e.credits ?? 0) }),
      })),
    },
  ];
  return out.filter((g) => g.items.length > 0);
}

function EvidenceDrawer({
  row,
  year,
  current,
  towardOf,
  onClose,
}: {
  row: BalanceRow;
  year: string;
  current: boolean;
  towardOf: (courseId: string) => CourseLink[];
  onClose: () => void;
}) {
  const closeRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    closeRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [onClose]);
  return (
    <aside className="card balance-drawer" aria-labelledby="balance-ev-h">
      <div className="balance-drawer-head">
        <h3 id="balance-ev-h">{t('balance.drawerTitle', { area: row.label, year })}</h3>
        <button ref={closeRef} type="button" className="btn btn-small" aria-label={t('common.close')} onClick={onClose}>
          ×
        </button>
      </div>
      <p className="balance-rule">{ruleText(row, year, current)}</p>
      {groups(row, towardOf).map((g) => (
        <div key={g.name} className="balance-group">
          <span className="balance-group-name">{g.name}</span>
          <ul>
            {g.items.map((i) => (
              <li key={i.key}>
                <span>
                  {i.what}
                  {i.prep && (
                    <>
                      {' '}
                      <CollegePrepBadge />
                    </>
                  )}
                  {!!i.toward?.length && (
                    <>
                      {' '}
                      <CountsTowardChips links={i.toward} />
                    </>
                  )}
                </span>
                {i.when && <span className="muted">{i.when}</span>}
              </li>
            ))}
          </ul>
        </div>
      ))}
    </aside>
  );
}

function noAreaLine(b: Balance): string {
  const parts: string[] = [];
  const subjects = b.noArea.subjects;
  if (subjects.length > 0) {
    const named = subjects.map((s) => {
      const titles = b.noArea.courses.filter((c) => c.subject === s).map((c) => c.title);
      return titles.length ? `${s} (${titles.join(', ')})` : s;
    });
    const key = subjects.length === 1 ? 'balance.noAreaOne' : 'balance.noAreaMany';
    parts.push(t(key, { n: subjects.length, list: named.join(', ') }));
  }
  const bare = b.noArea.courses.filter((c) => !c.subject).map((c) => c.title);
  if (bare.length > 0) {
    const key = bare.length === 1 ? 'balance.noSubjectOne' : 'balance.noSubjectMany';
    parts.push(t(key, { n: bare.length, list: bare.join(', ') }));
  }
  return parts.join(' ');
}

/**
 * Progress → Subject balance (COLLEGE_PREP §2.3, UI_SPEC_ADDENDUM_2 §2, SubjectBalance.dc.html): what
 * was done in each subject area this school year, in area order, with the evidence behind each
 * number. Facts only: one neutral bar colour, no target, no flag and no comparison.
 */
export function SubjectBalance({ student }: { student: Student }) {
  const [year, setYear] = useState<string | null>(null);
  const [measure, setMeasure] = useState<Measure>('work');
  const [open, setOpen] = useState<string | null>(null);
  const [help, setHelp] = useState(false);
  const rowButtons = useRef(new Map<string, HTMLButtonElement>());
  // The drawer's "Counts toward" chips on courses (guardians only; nothing is fetched otherwise).
  const courseLinks = useCourseLinks();
  const towardOf = (courseId: string) => linksOf(courseLinks, courseId, student.id);

  const current = useCommand<Balance>('progress.balance', { studentId: student.id });
  const currentYear = current.data?.schoolYear ?? null;
  const earlier = earlierYears(currentYear ?? '', currentYear ? EARLIER_YEARS : 0);
  const probes = useQueries({
    queries: earlier.map((y) => {
      const payload = { studentId: student.id, schoolYear: y };
      return {
        queryKey: ['progress.balance', payload],
        queryFn: () => call<Balance>('progress.balance', payload),
      };
    }),
  });
  const years = currentYear
    ? [currentYear, ...earlier.filter((_, i) => probes[i]?.data && hasData(probes[i].data as Balance))]
    : [];
  const chosen = year && year !== currentYear ? year : null;
  const picked = useCommand<Balance>(
    'progress.balance',
    { studentId: student.id, schoolYear: chosen },
    { enabled: !!chosen },
  );
  const q = chosen ? picked : current;
  const b = q.data;
  const shownYear = chosen ?? currentYear ?? '';
  const isCurrent = !chosen;

  const onClose = useCallback(() => {
    setOpen(null);
    if (open) rowButtons.current.get(open)?.focus();
  }, [open]);

  // Always in area order, never by size, so nothing reads as a ranking.
  const rows = [...(b?.rows ?? [])].sort((x, y) => areaIndex(x.area) - areaIndex(y.area));
  const max = Math.max(0, ...rows.map((r) => value(r, measure)));
  const openRow = rows.find((r) => r.area === open) ?? null;

  return (
    <div className="balance-wrap" id="balance">
      <section className="card balance-card" aria-labelledby="balance-h">
        <div className="balance-head">
          <div className="titles">
            <h2 id="balance-h">{t('balance.title')}</h2>
            <span className="small muted">{t('balance.subtitle', { name: student.displayName })}</span>
          </div>
          <div className="row wrap balance-controls">
            <label className="balance-year">
              {t('balance.schoolYear')}
              <select
                value={shownYear}
                onChange={(e) => {
                  setOpen(null);
                  setYear(e.target.value);
                }}
              >
                {years.map((y) => (
                  <option key={y} value={y}>
                    {y}
                  </option>
                ))}
              </select>
            </label>
            <SegmentedControl<Measure>
              label={t('balance.barShows')}
              value={measure}
              onChange={setMeasure}
              options={MEASURES.map((m) => ({ value: m, label: t(`balance.measure_${m}`) }))}
            />
          </div>
        </div>

        {q.isPending && <p className="muted">{t('common.loading')}</p>}
        {q.error && <p role="alert">{(q.error as ApiError).message}</p>}
        {b && (
          <>
            {rows.length > 0 && (
              <div className="balance-scroll">
                <table className="balance-table">
                  <thead>
                    <tr>
                      <th scope="col">{t('balance.area')}</th>
                      <th scope="col">{t(`balance.col_${measure}`)}</th>
                      <th scope="col">{t('balance.courses')}</th>
                      <th scope="col" className="num">
                        {t('balance.lessonsDone')}
                      </th>
                      <th scope="col" className="num">
                        {t('balance.assignmentsDone')}
                      </th>
                      <th scope="col" className="num">
                        {t('balance.linkedTime')}
                      </th>
                      <th scope="col" className="num">
                        {t('balance.credits')}
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((r) => {
                      const v = value(r, measure);
                      const w = max > 0 ? (v / max) * 100 : 0;
                      return (
                        <tr key={r.area} className={open === r.area ? 'is-open' : undefined}>
                          <th scope="row">
                            <button
                              type="button"
                              className="balance-area"
                              ref={(el) => {
                                if (el) rowButtons.current.set(r.area, el);
                                else rowButtons.current.delete(r.area);
                              }}
                              aria-label={t('balance.showWhat', { area: r.label })}
                              aria-expanded={open === r.area}
                              onClick={() => setOpen(open === r.area ? null : r.area)}
                            >
                              {r.label}
                            </button>
                          </th>
                          <td className="balance-bar-cell">
                            <div className="balance-bar">
                              <div className="balance-track" aria-hidden="true">
                                <div className="balance-fill" style={{ width: `${w.toFixed(1)}%` }} />
                              </div>
                              <span>{barLabel(v, measure)}</span>
                            </div>
                          </td>
                          <td>
                            {r.courses.map((c, i) => (
                              <Fragment key={c.id}>
                                {i > 0 && ', '}
                                {c.title}
                                {c.collegePrep && (
                                  <>
                                    {' '}
                                    <CollegePrepBadge />
                                  </>
                                )}
                              </Fragment>
                            ))}
                          </td>
                          <td className="num">{r.lessonsDone}</td>
                          <td className="num">{r.assignmentsDone}</td>
                          <td className="num">{hm(r.minutes)}</td>
                          <td className="num">{r.credits ? credits(r.credits) : '—'}</td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
            {b.emptyAreas.length > 0 && (
              <p className="balance-note">
                {t('balance.nothingIn', { year: b.schoolYear, list: b.emptyAreas.map(areaLabel).join(', ') })}
              </p>
            )}
            {b.noArea.courses.length > 0 && (
              <p className="balance-note">
                {noAreaLine(b)} · <Link to="/settings/courses">{t('balance.setAreas')}</Link>
              </p>
            )}
            {b.unlinkedMinutes > 0 && (
              <p className="balance-note">{t('balance.unlinked', { time: hm(b.unlinkedMinutes) })}</p>
            )}
            <div className="balance-help">
              <Button variant="link" size="small" aria-expanded={help} onClick={() => setHelp(!help)}>
                {t('balance.whatCounts')}
              </Button>
              {help && <p>{t('balance.whatCountsText')}</p>}
            </div>
          </>
        )}
      </section>
      {openRow && (
        <EvidenceDrawer row={openRow} year={shownYear} current={isCurrent} towardOf={towardOf} onClose={onClose} />
      )}
    </div>
  );
}
