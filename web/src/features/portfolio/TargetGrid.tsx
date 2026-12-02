import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { AREAS } from '../../api/areas';
import type { ApiError } from '../../api/call';
import { useCommand, useHouseholdToday, useMutationCommand } from '../../api/hooks';
import { Button, useToast } from '../../components';
import { CollegePrepBadge } from '../../components/CollegePrepBadge';
import { CountsTowardChips, towardRows, type TowardRow } from '../../components/CountsToward';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import type { Requirement, TargetRecord } from './TargetForm';

/** A cell's state, as `college.gaps` returns it (COLLEGE_PREP §4.4). */
export type GapState =
  | 'met'
  | 'in_progress'
  | 'short'
  | 'recommended'
  | 'not_linked'
  | 'recorded'
  | 'none_recorded'
  | 'policy'
  | 'ready'
  | 'not_yet'
  | 'check_by_hand';

/** A child's result as the college commands read it: id, test name and date. There is no score. */
export interface ResultRef {
  id: string;
  testName: string;
  takenOn: string;
}

export interface Counted {
  lineId: string;
  title: string;
  schoolYear: string;
  credits: number;
  completed: boolean;
  /** `matched` by the row's own rule, `line` "linked by you", `course` "linked by you, through the course". */
  via: 'matched' | 'line' | 'course';
}

export interface NotCounted {
  lineId: string | null;
  courseId: string | null;
  title: string;
  schoolYear: string | null;
  reason: string;
}

export interface GapCell {
  /** Null for the target's notes. */
  requirementId: string | null;
  kind: 'area' | 'total' | 'course' | 'test' | 'document' | 'notes';
  label: string;
  required: boolean;
  state: GapState;
  text: string;
  recommended: string | null;
  evidence: {
    sourceUrl: string;
    checkedOn: string;
    counted: Counted[];
    notCounted: NotCounted[];
    results: ResultRef[];
    sentence: string;
  };
}

export interface TargetGaps {
  targetId: string;
  name: string;
  checkedOn: string;
  cells: GapCell[];
  notes: GapCell | null;
  stillToGo: { requirementId: string; label: string; amount: number }[];
}

export interface CollegeLink {
  id: string;
  requirementId: string;
  courseId: string | null;
  transcriptEntryId: string | null;
  externalResultId: string | null;
}

/** What `college.list` returns (COLLEGE_PREP §7.1). */
export interface CollegeListing {
  targets: TargetRecord[];
  links: CollegeLink[];
  results: ResultRef[];
  /** Config `college.search_url`; empty hides the helper's search links. */
  searchUrl: string;
}

export type Tone = 'green' | 'blue' | 'amber' | 'grey';

/**
 * The one palette of COLLEGE_PREP §4.4 (UI_SPEC_ADDENDUM_2 §4, the mockup's `P` map): background and
 * text. No red anywhere.
 */
export const PALETTE: Record<Tone, [string, string]> = {
  green: ['#DDF0E4', '#1C5432'],
  blue: ['#E3EAFB', '#1B3A94'],
  amber: ['#FCEBD2', '#7A4106'],
  grey: ['#F1F2F5', '#3C4556'],
};

/**
 * A cell's colour. Green: met, recorded, ready. Blue: in progress. Amber only for a row the guardian
 * entered as required: short, a required course not linked, a required test with none recorded.
 * Everything else is grey (recommended, recommended not linked, a policy, not yet, check by hand).
 */
export function toneOf(state: GapState, required: boolean): Tone {
  switch (state) {
    case 'met':
    case 'recorded':
    case 'ready':
      return 'green';
    case 'in_progress':
      return 'blue';
    case 'short':
    case 'not_linked':
    case 'none_recorded':
      return required ? 'amber' : 'grey';
    default:
      return 'grey';
  }
}

/** Units and credits as people write them: "1", "0.5", "11.5". */
function units(x: number): string {
  return String(Math.round(x * 100) / 100);
}

/** "Nov 30, 2026". */
function dateText(iso: string): string {
  return /^\d{4}-\d{2}-\d{2}/.test(iso) ? `${shortDate(iso.slice(0, 10))}, ${iso.slice(0, 4)}` : iso;
}

/** `date` (YYYY-MM-DD) moved back `n` months, the day clamped to the month's last. */
function monthsBefore(date: string, n: number): string {
  const [y, m, d] = date.split('-').map(Number);
  const months = y * 12 + (m - 1) - n;
  const yy = Math.floor(months / 12);
  const mm = months - yy * 12;
  const last = new Date(Date.UTC(yy, mm + 1, 0)).getUTCDate();
  const pad = (x: number) => String(x).padStart(2, '0');
  return `${yy}-${pad(mm + 1)}-${pad(Math.min(d, last))}`;
}

/**
 * The date checked is more than 12 months before today (COLLEGE_PREP §4.4): the engine's `stale`
 * rule, worked out here from today in the household's time zone.
 */
export function isStale(checkedOn: string, today: string): boolean {
  return /^\d{4}-\d{2}-\d{2}$/.test(today) && checkedOn < monthsBefore(today, 12);
}

/** The address as the column head and drawer show it: no scheme, no trailing slash. */
function shortUrl(url: string): string {
  return url.replace(/^https?:\/\//i, '').replace(/\/$/, '');
}

const isWebUrl = (url: string) => /^https?:\/\//i.test(url);

/** A row of the grid: one requirement, a cell per target that names it. */
interface GridRow {
  key: string;
  label: string;
  sub: boolean;
  order: number;
  cells: Map<string, GapCell>;
}

interface Group {
  key: 'areas' | 'courses' | 'tests' | 'documents' | 'notes';
  rows: GridRow[];
}

const GROUP_OF: Record<GapCell['kind'], Group['key']> = {
  area: 'areas',
  total: 'areas',
  course: 'courses',
  test: 'tests',
  document: 'documents',
  notes: 'notes',
};

/**
 * The grid's rows, grouped Areas · Courses · Tests · Documents · Notes. Areas: one row per area any
 * target names, in area order, Lab science under Science, the total last. Courses, tests and
 * documents: one row per name, in the order they first appear.
 */
function buildGroups(gaps: TargetGaps[], reqs: Map<string, Requirement>): Group[] {
  const groups: Record<Group['key'], Map<string, GridRow>> = {
    areas: new Map(),
    courses: new Map(),
    tests: new Map(),
    documents: new Map(),
    notes: new Map(),
  };
  let seen = 0;
  for (const tg of gaps) {
    const counts = new Map<string, number>();
    for (const c of [...tg.cells, ...(tg.notes ? [tg.notes] : [])]) {
      let key: string;
      let order: number;
      let sub = false;
      if (c.kind === 'area') {
        const r = c.requirementId ? reqs.get(c.requirementId) : undefined;
        const at = r?.area ? (AREAS as readonly string[]).indexOf(r.area) : -1;
        sub = !!r?.lab;
        key = r ? `area:${r.area}:${sub ? 'lab' : ''}` : `area:${c.label}`;
        order = at < 0 ? 50 : at + (sub ? 0.5 : 0);
      } else if (c.kind === 'total') {
        key = 'total';
        order = 100;
      } else if (c.kind === 'notes') {
        key = 'notes';
        order = 0;
      } else {
        const name = `${c.kind}:${c.label.trim().toLowerCase()}`;
        const n = counts.get(name) ?? 0;
        counts.set(name, n + 1);
        key = `${name}#${n}`;
        order = seen++;
      }
      const group = groups[GROUP_OF[c.kind]];
      let row = group.get(key);
      if (!row) {
        row = { key, label: c.label, sub, order, cells: new Map() };
        group.set(key, row);
      }
      row.cells.set(tg.targetId, c);
    }
  }
  return (Object.keys(groups) as Group['key'][])
    .map((key) => ({ key, rows: [...groups[key].values()].sort((a, b) => a.order - b.order) }))
    .filter((g) => g.rows.length > 0);
}

/** The requirement as the guardian entered it, for the drawer. */
function asEntered(cell: GapCell, req: Requirement | undefined, target: TargetRecord | undefined): string {
  if (cell.kind === 'notes') return target?.notes ?? '';
  if (!req) return '';
  let s: string;
  if (cell.kind === 'area' || cell.kind === 'total') {
    const r =
      req.requiredUnits != null
        ? t('college.ev_required', { n: units(req.requiredUnits) })
        : t('college.ev_requiredNone');
    const rec =
      req.recommendedUnits != null
        ? t('college.ev_recommended', { n: units(req.recommendedUnits) })
        : t('college.ev_recommendedNone');
    s = `${r} ${rec}`;
  } else if (cell.kind === 'course') {
    s = t(`college.ev_course_${req.policy === 'recommended' ? 'recommended' : 'required'}`);
  } else if (cell.kind === 'test') {
    s = t(`college.ev_test_${req.policy ?? 'required'}`);
  } else {
    s = t('college.ev_document');
  }
  return req.note.trim() ? `${s} ${t('college.ev_note', { note: req.note.trim() })}` : s;
}

function creditsText(n: number): string {
  return n === 1 ? t('college.ev_credit') : t('college.ev_credits', { n: units(n) });
}

/** A test cell's linked results (Unlink) and the **Link a result** select: name and date, never a score. */
function ResultLinks({ cell, all, childName }: { cell: GapCell; all: ResultRef[]; childName: string }) {
  const toast = useToast();
  const selectId = useId();
  const link = useMutationCommand('college.link', ['college.']);
  const unlink = useMutationCommand('college.unlink', ['college.']);
  const fail = (err: unknown) => toast.show((err as ApiError).message, { tone: 'error' });
  const linked = cell.evidence.results;
  const linkedIds = new Set(linked.map((r) => r.id));
  const open = all.filter((r) => !linkedIds.has(r.id));
  const name = (r: ResultRef) => `${r.testName} · ${dateText(r.takenOn)}`;
  const requirementId = cell.requirementId ?? '';
  return (
    <div className="ev-results">
      {linked.length > 0 && (
        <>
          <h4 className="ev-label">{t('college.ev_linkedResults')}</h4>
          <ul className="ev-list">
            {linked.map((r) => (
              <li key={r.id} className="ev-item">
                <span>{name(r)}</span>
                <Button
                  size="small"
                  disabled={unlink.isPending}
                  aria-label={t('college.ev_unlinkResult', { result: name(r) })}
                  onClick={() => unlink.mutate({ requirementId, externalResultId: r.id }, { onError: fail })}
                >
                  {t('college.ev_unlink')}
                </Button>
              </li>
            ))}
          </ul>
        </>
      )}
      {all.length === 0 ? (
        <p className="muted small">{t('college.ev_noResults', { name: childName })}</p>
      ) : (
        <div className="field ev-link">
          <label htmlFor={selectId}>{t('college.ev_linkResult')}</label>
          <select
            id={selectId}
            value=""
            disabled={link.isPending}
            aria-describedby={`${selectId}-hint`}
            onChange={(e) => {
              const externalResultId = e.target.value;
              if (externalResultId) link.mutate({ requirementId, externalResultId }, { onError: fail });
            }}
          >
            <option value="">{t('college.ev_chooseResult')}</option>
            {open.map((r) => (
              <option key={r.id} value={r.id}>
                {name(r)}
              </option>
            ))}
          </select>
          <span id={`${selectId}-hint`} className="muted small">
            {t('college.ev_resultsHint', { name: childName })}
          </span>
        </div>
      )}
    </div>
  );
}

/** The evidence drawer of one cell (COLLEGE_PREP §4.4); Esc closes it. */
function EvidenceDrawer({
  cell,
  target,
  req,
  results,
  prepLines,
  towardOf,
  childName,
  onClose,
}: {
  cell: GapCell;
  target: TargetRecord | undefined;
  req: Requirement | undefined;
  results: ResultRef[];
  prepLines: Set<string>;
  /** Each counted line's "Counts toward" rows, its own and through its course. */
  towardOf: (lineId: string) => TowardRow[];
  childName: string;
  onClose: () => void;
}) {
  const headingId = useId();
  const closeRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    closeRef.current?.focus();
    const onKey = (k: KeyboardEvent) => {
      if (k.key === 'Escape') onClose();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [onClose]);
  const ev = cell.evidence;
  const lists = cell.kind === 'area' || cell.kind === 'total' || cell.kind === 'course';
  const via = (c: Counted) =>
    c.via === 'line' ? t('college.ev_viaLine') : c.via === 'course' ? t('college.ev_viaCourse') : null;
  return (
    <aside className="card ev-drawer" aria-labelledby={headingId}>
      <div className="line-drawer-head">
        <div className="titles">
          <span className="muted small">{target?.name}</span>
          <h3 id={headingId}>{cell.label}</h3>
        </div>
        <button ref={closeRef} type="button" className="btn btn-small" aria-label={t('common.close')} onClick={onClose}>
          ×
        </button>
      </div>
      <div className="ev-entered">
        <div>{asEntered(cell, req, target)}</div>
        <div className="muted">
          {t('college.ev_source')}{' '}
          {isWebUrl(ev.sourceUrl) ? (
            <a href={ev.sourceUrl} target="_blank" rel="noreferrer">
              {shortUrl(ev.sourceUrl)}
            </a>
          ) : (
            shortUrl(ev.sourceUrl)
          )}{' '}
          · {t('college.ev_checked', { date: dateText(ev.checkedOn) })}
        </div>
      </div>
      {lists && (
        <>
          <h4 className="ev-label">{t('college.ev_counted')}</h4>
          {ev.counted.length === 0 ? (
            <p className="muted small">{t('college.ev_nothingCounted')}</p>
          ) : (
            <ul className="ev-list">
              {ev.counted.map((c) => (
                <li key={c.lineId} className="ev-item">
                  <span>
                    {[c.title, c.schoolYear, creditsText(c.credits), via(c)].filter(Boolean).join(' · ')}
                    {prepLines.has(c.lineId) && (
                      <>
                        {' '}
                        <CollegePrepBadge />
                      </>
                    )}
                    {towardOf(c.lineId).length > 0 && (
                      <>
                        {' '}
                        <CountsTowardChips links={towardOf(c.lineId)} />
                      </>
                    )}
                  </span>
                  <span className={c.completed ? 'ev-done' : 'ev-going'}>
                    {c.completed ? t('college.ev_completed') : t('college.ev_inProgress')}
                  </span>
                </li>
              ))}
            </ul>
          )}
          {ev.notCounted.length > 0 && (
            <>
              <h4 className="ev-label">{t('college.ev_notCounted')}</h4>
              <ul className="ev-list">
                {ev.notCounted.map((n) => (
                  <li key={n.lineId ?? n.courseId ?? n.title} className="ev-item ev-not">
                    {[n.title, n.schoolYear].filter(Boolean).join(' · ')}: {n.reason}
                  </li>
                ))}
              </ul>
            </>
          )}
        </>
      )}
      {cell.kind === 'test' && <ResultLinks cell={cell} all={results} childName={childName} />}
      <p className="ev-sentence">{ev.sentence}</p>
    </aside>
  );
}

/**
 * The gap view (COLLEGE_PREP §4.4, UI_SPEC_ADDENDUM_2 §4, `CollegeTargets.dc.html` grid): a column per
 * target, rows grouped Areas · Courses · Tests · Documents · Notes, each cell in the one palette and
 * opening its evidence drawer; under the grid, the still-to-go facts. Facts only.
 */
export function TargetGrid({
  studentId,
  name,
  listing,
  add,
  onEdit,
}: {
  studentId: string;
  name: string;
  listing: CollegeListing;
  add: ReactNode;
  onEdit: (target: TargetRecord) => void;
}) {
  const headingId = useId();
  const today = useHouseholdToday();
  const q = useCommand<{ targets: TargetGaps[] }>('college.gaps', { studentId });
  // The record's lines, for the College prep badge in the evidence (UI_SPEC_ADDENDUM_2 §5).
  const record = useCommand<{ entries: { id: string; collegePrep: boolean; courseId: string | null }[] }>(
    'transcript.list',
    { studentId },
  );
  const entries = record.data?.entries ?? [];
  const prepLines = new Set(entries.filter((e) => e.collegePrep).map((e) => e.id));
  // "Counts toward" chips on counted lines (UI_SPEC_ADDENDUM_2 §5): the line's links and its course's.
  const rowsById = new Map(towardRows(listing.targets).map((r) => [r.requirementId, r]));
  const towardOf = (lineId: string): TowardRow[] => {
    const courseId = entries.find((e) => e.id === lineId)?.courseId ?? null;
    return listing.links
      .filter((l) => l.transcriptEntryId === lineId || (!!courseId && l.courseId === courseId))
      .flatMap((l) => rowsById.get(l.requirementId) ?? []);
  };
  const [picked, setPicked] = useState<{ target: string; row: string } | null>(null);
  const close = useCallback(() => setPicked(null), []);
  const gaps = q.data?.targets ?? [];
  const targets = new Map(listing.targets.map((x) => [x.id, x]));
  const reqs = new Map(listing.targets.flatMap((x) => x.requirements.map((r) => [r.id, r] as const)));
  const groups = buildGroups(gaps, reqs);
  const open = picked
    ? groups
        .flatMap((g) => g.rows)
        .find((r) => r.key === picked.row)
        ?.cells.get(picked.target)
    : undefined;
  const short = gaps.filter((g) => g.stillToGo.length > 0);
  // A column per target, in order; the cells come from `college.gaps`.
  const columns = listing.targets;
  const cols = columns.length + 1;
  return (
    <div className="targets-layout">
      <section className="card targets-grid" aria-labelledby={headingId}>
        <div className="card-head">
          <h2 id={headingId}>{t('college.targetsTitle', { name })}</h2>
          {add}
        </div>
        <div className="table-wrap" tabIndex={0} role="region" aria-label={t('college.gridLabel')}>
          <table className="gap-table">
            <thead>
              <tr>
                <th scope="col" className="gap-req">
                  {t('college.colRequirement')}
                </th>
                {columns.map((tg) => {
                  const term = [tg.entryTerm, tg.cdsYear ? t('college.cds', { year: tg.cdsYear }) : '']
                    .filter(Boolean)
                    .join(' · ');
                  const src = tg.sourceUrl;
                  return (
                    <th key={tg.id} scope="col" className="gap-head">
                      <span className="gap-name">{tg.name}</span>
                      {term && <span className="muted small">{term}</span>}
                      <span className="muted small">
                        {t('college.checked', { date: dateText(tg.checkedOn) })}
                        {isWebUrl(src) && (
                          <>
                            {' · '}
                            <a
                              href={src}
                              target="_blank"
                              rel="noreferrer"
                              aria-label={`${t('college.source')} ${tg.name}`}
                            >
                              {t('college.source')}
                            </a>
                          </>
                        )}
                        {' · '}
                        <Button
                          variant="link"
                          size="small"
                          aria-label={`${t('college.edit')} ${tg.name}`}
                          onClick={() => onEdit(tg)}
                        >
                          {t('college.edit')}
                        </Button>
                      </span>
                      {isStale(tg.checkedOn, today) && <span className="gap-stale">{t('college.stale')}</span>}
                    </th>
                  );
                })}
              </tr>
            </thead>
            {groups.map((group) => (
              <tbody key={group.key}>
                <tr className="gap-group">
                  <th scope="rowgroup" colSpan={cols}>
                    {t(`college.group_${group.key}`)}
                  </th>
                </tr>
                {group.rows.map((row) => (
                  <tr key={row.key}>
                    <th scope="row" className={row.sub ? 'gap-label gap-sub' : 'gap-label'}>
                      {row.label}
                    </th>
                    {columns.map((tg) => {
                      const c = row.cells.get(tg.id);
                      if (!c) {
                        return (
                          <td key={tg.id}>
                            <span className="gap-none">—</span>
                          </td>
                        );
                      }
                      const [bg, fg] = PALETTE[toneOf(c.state, c.required)];
                      const selected = picked?.row === row.key && picked.target === tg.id;
                      return (
                        <td key={tg.id}>
                          <button
                            type="button"
                            className={selected ? 'gap-cell selected' : 'gap-cell'}
                            data-state={c.state}
                            aria-expanded={selected}
                            style={{ background: bg, color: fg }}
                            onClick={() => setPicked(selected ? null : { target: tg.id, row: row.key })}
                          >
                            <span>{c.text}</span>
                            {c.recommended && <span className="gap-rec">{c.recommended}</span>}
                          </button>
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            ))}
          </table>
        </div>
        {short.length > 0 && (
          <div className="gap-facts">
            {short.map((g) => (
              <p key={g.targetId}>
                {t('college.stillToGo', {
                  target: g.name,
                  items: g.stillToGo.map((s) => `${s.label} ${units(s.amount)}`).join(', '),
                })}
              </p>
            ))}
          </div>
        )}
      </section>
      {open && picked && (
        <EvidenceDrawer
          key={`${picked.target}:${picked.row}`}
          cell={open}
          target={targets.get(picked.target)}
          req={open.requirementId ? reqs.get(open.requirementId) : undefined}
          results={listing.results}
          prepLines={prepLines}
          towardOf={towardOf}
          childName={name}
          onClose={close}
        />
      )}
    </div>
  );
}
