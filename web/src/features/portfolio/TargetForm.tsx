import { useId, useState, type ReactNode } from 'react';
import { AREAS, areaLabel } from '../../api/areas';
import type { ApiError } from '../../api/call';
import { useHouseholdToday, useMutationCommand } from '../../api/hooks';
import { Button, Checkbox, Field, TextAreaField, useToast } from '../../components';
import { t } from '../../i18n';

/** One requirement row as `college.list` returns it (COLLEGE_PREP §4.2). */
export interface Requirement {
  id: string;
  targetId: string;
  kind: 'area' | 'total' | 'course' | 'test' | 'document';
  area: string | null;
  lab: boolean;
  label: string;
  requiredUnits: number | null;
  recommendedUnits: number | null;
  policy: string | null;
  ready: boolean;
  note: string;
  sourceUrl: string | null;
  checkedOn: string | null;
  position: number;
}

/** A target with its rows, as `college.list` returns it. */
export interface TargetRecord {
  id: string;
  studentId: string;
  name: string;
  entryTerm: string;
  sourceUrl: string;
  checkedOn: string;
  cdsYear: string;
  notes: string;
  position: number;
  updatedAt: string;
  requirements: Requirement[];
}

/** The units an area row of C5 (the Lab science row too) can hold (COLLEGE_PREP §4.2). */
const MAX_UNITS = 8;
/** The units the Total academic units row can hold (COLLEGE_PREP §4.2, ADR-191). */
const MAX_TOTAL_UNITS = 40;
const COURSE_POLICIES = ['required', 'recommended'] as const;
const TEST_POLICIES = ['required', 'optional', 'not_considered'] as const;
/** Typing aids for a document row's name; not a list of what colleges ask for (COLLEGE_PREP §4.2). */
export const NAME_SHORTCUTS = [
  'Transcript',
  'Course descriptions',
  'School profile',
  'Counselor letter',
  'Portfolio',
  'Reading list',
  'Transcripts from outside courses',
  'Diploma',
];

/** A row's own source; `open` false is "Same source" (the target's, sent as nothing). */
interface RowSource {
  open: boolean;
  url: string;
  date: string;
}

/** One row of the C5 table: an area, the lab row under Science, or the total. */
interface UnitsRow {
  key: string;
  label: string;
  kind: 'area' | 'total';
  area?: string;
  lab: boolean;
  id?: string;
  req: string;
  rec: string;
  src: RowSource;
}

interface ListRow {
  /** Local key for React; the stored id, when there is one, is `id`. */
  key: string;
  id?: string;
  label: string;
  policy: string;
  note: string;
  ready: boolean;
  src: RowSource;
}

type ListKind = 'course' | 'test' | 'document';

let nextKey = 0;
const newKey = () => `n${nextKey++}`;

function sourceOf(r?: Requirement): RowSource {
  const url = r?.sourceUrl ?? '';
  const date = r?.checkedOn ?? '';
  return { open: Boolean(url || date), url, date };
}

const units = (v: number | null | undefined) => (v === null || v === undefined ? '' : String(v));

/** The C5 rows in area order, the lab row under Science and the total last. */
function unitsRows(reqs: Requirement[]): UnitsRow[] {
  const find = (kind: string, area: string | null, lab: boolean) =>
    reqs.find((r) => r.kind === kind && (kind === 'total' || (r.area === area && r.lab === lab)));
  const row = (key: string, label: string, kind: 'area' | 'total', area: string | undefined, lab: boolean) => {
    const r = find(kind, area ?? null, lab);
    return {
      key,
      label,
      kind,
      area,
      lab,
      id: r?.id,
      req: units(r?.requiredUnits),
      rec: units(r?.recommendedUnits),
      src: sourceOf(r),
    };
  };
  const rows: UnitsRow[] = [];
  for (const a of AREAS) {
    rows.push(row(a, areaLabel(a), 'area', a, false));
    if (a === 'science') rows.push(row('lab', t('college.labRow'), 'area', 'science', true));
  }
  rows.push(row('total', t('college.totalRow'), 'total', undefined, false));
  return rows;
}

function listRows(reqs: Requirement[], kind: ListKind): ListRow[] {
  return reqs
    .filter((r) => r.kind === kind)
    .map((r) => ({
      key: r.id,
      id: r.id,
      label: r.label,
      policy: r.policy ?? 'required',
      note: r.note,
      ready: r.ready,
      src: sourceOf(r),
    }));
}

/** The most a row can hold: 40 on the total row, 8 on an area or the Lab science row. */
const maxUnits = (kind: UnitsRow['kind']) => (kind === 'total' ? MAX_TOTAL_UNITS : MAX_UNITS);

/** Plain decimal digits with an optional fraction ("4", "0.5", ".5", "3.0"): no sign, exponent or hex. */
const PLAIN_DECIMAL = /^(\d+(\.\d+)?|\.\d+)$/;

/** Empty is fine; otherwise a plain decimal from 0 to `max` in steps of 0.5. */
function unitsError(v: string, max: number): string | undefined {
  const s = v.trim();
  if (s === '') return undefined;
  const n = Number(s);
  const halfStep = Math.abs(n * 2 - Math.round(n * 2)) < 1e-9;
  return PLAIN_DECIMAL.test(s) && n <= max && halfStep ? undefined : t('college.unitsRange', { max });
}

const parseUnits = (v: string) => (v.trim() === '' ? null : Number(v.trim()));

/** A row's own source, or nothing when it is the target's ("Same source"). */
function sentSource(src: RowSource, targetUrl: string, targetDate: string) {
  const url = src.url.trim();
  const date = src.date.trim();
  if (!src.open || ((url === '' || url === targetUrl.trim()) && (date === '' || date === targetDate.trim()))) {
    return {};
  }
  return { sourceUrl: url || null, checkedOn: date || null };
}

/** "Same source" until opened, then the row's own source address and date checked. */
function SourceCell({
  row,
  src,
  targetUrl,
  targetDate,
  onChange,
}: {
  row: string;
  src: RowSource;
  targetUrl: string;
  targetDate: string;
  onChange: (src: RowSource) => void;
}) {
  if (!src.open) {
    return (
      <Button
        variant="link"
        size="small"
        className="same-source"
        aria-label={`${t('college.sameSource')}: ${row}`}
        onClick={() => onChange({ open: true, url: targetUrl, date: targetDate })}
      >
        {t('college.sameSource')}
      </Button>
    );
  }
  return (
    <div className="row-source">
      <input
        aria-label={t('college.rowSource', { row })}
        type="url"
        value={src.url}
        onChange={(e) => onChange({ ...src, url: e.target.value })}
      />
      <input
        aria-label={t('college.rowChecked', { row })}
        type="date"
        value={src.date}
        onChange={(e) => onChange({ ...src, date: e.target.value })}
      />
      <Button variant="link" size="small" onClick={() => onChange({ open: false, url: '', date: '' })}>
        {t('college.useTargetSource')}
      </Button>
    </div>
  );
}

/** A units input with its inline error. */
function UnitsInput({
  label,
  value,
  max,
  onChange,
}: {
  label: string;
  value: string;
  max: number;
  onChange: (v: string) => void;
}) {
  const errId = useId();
  const error = unitsError(value, max);
  return (
    <>
      <input
        className="units-input"
        aria-label={label}
        inputMode="decimal"
        value={value}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? errId : undefined}
        onChange={(e) => onChange(e.target.value)}
      />
      {error && (
        <span id={errId} className="units-error" role="alert">
          {error}
        </span>
      )}
    </>
  );
}

/**
 * Add or edit a college target (COLLEGE_PREP §4.2, UI_SPEC_ADDENDUM_2 §4, `CollegeTargets.dc.html`
 * `panel = form`): the target's fields, the units table shaped like C5, the specific courses, tests
 * and documents, notes, and each row's "Same source". Everything here is what the guardian copied
 * from the college's own pages; Hearth fills in nothing.
 */
export function TargetForm({
  studentId,
  target,
  onDone,
}: {
  studentId: string;
  target?: TargetRecord;
  onDone: () => void;
}) {
  const toast = useToast();
  const today = useHouseholdToday();
  const headingId = useId();
  const reqs = target?.requirements ?? [];
  const [name, setName] = useState(target?.name ?? '');
  const [entryTerm, setEntryTerm] = useState(target?.entryTerm ?? '');
  const [sourceUrl, setSourceUrl] = useState(target?.sourceUrl ?? '');
  // Date checked defaults to today (COLLEGE_PREP §4.2); `null` until the guardian changes it.
  const [checkedOnEdit, setCheckedOn] = useState<string | null>(target?.checkedOn ?? null);
  const checkedOn = checkedOnEdit ?? today;
  const [cdsYear, setCdsYear] = useState(target?.cdsYear ?? '');
  const [notes, setNotes] = useState(target?.notes ?? '');
  const [rows, setRows] = useState<UnitsRow[]>(() => unitsRows(reqs));
  const [lists, setLists] = useState<Record<ListKind, ListRow[]>>(() => ({
    course: listRows(reqs, 'course'),
    test: listRows(reqs, 'test'),
    document: listRows(reqs, 'document'),
  }));
  const [nameError, setNameError] = useState<string | undefined>();
  const [error, setError] = useState<string | undefined>();
  const save = useMutationCommand('college.save', ['college.']);
  const remove = useMutationCommand('college.delete', ['college.']);
  const busy = save.isPending || remove.isPending;

  const setRow = (key: string, patch: Partial<UnitsRow>) =>
    setRows((rs) => rs.map((r) => (r.key === key ? { ...r, ...patch } : r)));
  const setItem = (kind: ListKind, key: string, patch: Partial<ListRow>) =>
    setLists((l) => ({ ...l, [kind]: l[kind].map((r) => (r.key === key ? { ...r, ...patch } : r)) }));
  const addItem = (kind: ListKind, label = '') =>
    setLists((l) => ({
      ...l,
      [kind]: [
        ...l[kind],
        { key: newKey(), label, policy: 'required', note: '', ready: false, src: { open: false, url: '', date: '' } },
      ],
    }));
  const removeItem = (kind: ListKind, key: string) =>
    setLists((l) => ({ ...l, [kind]: l[kind].filter((r) => r.key !== key) }));

  const submit = async () => {
    setError(undefined);
    setNameError(undefined);
    if (!name.trim()) {
      setNameError(t('college.needName'));
      return;
    }
    if (!sourceUrl.trim() || !checkedOn.trim()) {
      setError(t('college.needSource'));
      return;
    }
    if (rows.some((r) => unitsError(r.req, maxUnits(r.kind)) || unitsError(r.rec, maxUnits(r.kind)))) return;
    const src = (s: RowSource) => sentSource(s, sourceUrl, checkedOn);
    const requirements = [
      // A C5 row with both columns empty is not saved (COLLEGE_PREP §4.2).
      ...rows
        .filter((r) => r.req.trim() !== '' || r.rec.trim() !== '')
        .map((r) => ({
          ...(r.id ? { id: r.id } : {}),
          kind: r.kind,
          ...(r.kind === 'area' ? { area: r.area, lab: r.lab } : {}),
          requiredUnits: parseUnits(r.req),
          recommendedUnits: parseUnits(r.rec),
          ...src(r.src),
        })),
      ...(['course', 'test', 'document'] as const).flatMap((kind) =>
        lists[kind]
          .filter((r) => r.label.trim() !== '')
          .map((r) => ({
            ...(r.id ? { id: r.id } : {}),
            kind,
            label: r.label.trim(),
            ...(kind === 'document' ? { ready: r.ready } : { policy: r.policy, note: r.note }),
            ...src(r.src),
          })),
      ),
    ];
    try {
      await save.mutateAsync({
        target: {
          ...(target ? { id: target.id } : {}),
          studentId,
          name: name.trim(),
          entryTerm,
          sourceUrl: sourceUrl.trim(),
          checkedOn: checkedOn.trim(),
          cdsYear,
          notes,
        },
        requirements,
      });
      toast.show(t('college.saved'));
      onDone();
    } catch (err) {
      setError((err as ApiError).message);
    }
  };

  const del = async () => {
    if (!target) return;
    try {
      await remove.mutateAsync({ id: target.id });
      toast.show(t('college.deleted'));
      onDone();
    } catch (err) {
      setError((err as ApiError).message);
    }
  };

  const sourceCell = (row: string, s: RowSource, onChange: (s: RowSource) => void) => (
    <SourceCell row={row} src={s} targetUrl={sourceUrl} targetDate={checkedOn} onChange={onChange} />
  );

  const list = (kind: ListKind, title: string, rowKey: string, addWhat: string, extra?: ReactNode) => (
    <div className="target-list">
      <h3>{title}</h3>
      {lists[kind].map((r, i) => {
        const row = t(rowKey, { n: i + 1 });
        return (
          <div key={r.key} className="target-item">
            <input
              aria-label={t('college.rowName', { row })}
              value={r.label}
              onChange={(e) => setItem(kind, r.key, { label: e.target.value })}
            />
            {kind === 'document' ? (
              <Checkbox
                label={t('college.ready')}
                aria-label={t('college.rowReady', { row })}
                checked={r.ready}
                onChange={(e) => setItem(kind, r.key, { ready: e.target.checked })}
              />
            ) : (
              <>
                <select
                  aria-label={t('college.rowPolicy', { row })}
                  value={r.policy}
                  onChange={(e) => setItem(kind, r.key, { policy: e.target.value })}
                >
                  {(kind === 'course' ? COURSE_POLICIES : TEST_POLICIES).map((p) => (
                    <option key={p} value={p}>
                      {t(`college.policy_${p}`)}
                    </option>
                  ))}
                </select>
                <input
                  aria-label={t('college.rowNote', { row })}
                  value={r.note}
                  onChange={(e) => setItem(kind, r.key, { note: e.target.value })}
                />
              </>
            )}
            <div className="target-item-foot">
              {sourceCell(row, r.src, (s) => setItem(kind, r.key, { src: s }))}
              <Button
                variant="link"
                size="small"
                aria-label={t('college.removeRow', { row })}
                onClick={() => removeItem(kind, r.key)}
              >
                {t('college.remove')}
              </Button>
            </div>
          </div>
        );
      })}
      {extra}
      <Button className="target-add" onClick={() => addItem(kind)}>
        <span aria-hidden="true">+ </span>
        {t('college.add')} <span className="visually-hidden">{addWhat}</span>
      </Button>
    </div>
  );

  // The shortcuts not already a row's name, as in the mockup.
  const docNames = new Set(lists.document.map((r) => r.label.trim()));
  const shortcuts = NAME_SHORTCUTS.filter((n) => !docNames.has(n));

  return (
    <section className="card target-form" aria-labelledby={headingId}>
      <div className="card-head">
        <h2 id={headingId}>{target ? t('college.formEditTitle', { name: target.name }) : t('college.formAddTitle')}</h2>
        <Button onClick={onDone}>{t('college.cancel')}</Button>
      </div>
      <div className="target-fields">
        <Field
          label={t('college.fieldName')}
          value={name}
          error={nameError}
          onChange={(e) => setName(e.target.value)}
        />
        <Field label={t('college.fieldTerm')} value={entryTerm} onChange={(e) => setEntryTerm(e.target.value)} />
        <Field
          label={t('college.fieldSource')}
          type="url"
          value={sourceUrl}
          onChange={(e) => setSourceUrl(e.target.value)}
        />
        <Field
          label={t('college.fieldChecked')}
          type="date"
          value={checkedOn}
          max={today}
          onChange={(e) => setCheckedOn(e.target.value)}
        />
        <Field label={t('college.fieldCds')} value={cdsYear} onChange={(e) => setCdsYear(e.target.value)} />
      </div>

      <div className="target-units">
        <h3>{t('college.unitsTitle')}</h3>
        <span className="small muted">{t('college.unitsHelp')}</span>
        <div className="units-scroll">
          <table className="units-table">
            <thead>
              <tr>
                <th scope="col">{t('college.colArea')}</th>
                <th scope="col">{t('college.colRequired')}</th>
                <th scope="col">{t('college.colRecommended')}</th>
                <th scope="col">{t('college.colSource')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.key} data-row={r.key}>
                  <th scope="row" className={r.lab ? 'units-sub' : undefined}>
                    {r.label}
                  </th>
                  <td>
                    <UnitsInput
                      label={t('college.unitsRequired', { row: r.label })}
                      value={r.req}
                      max={maxUnits(r.kind)}
                      onChange={(v) => setRow(r.key, { req: v })}
                    />
                  </td>
                  <td>
                    <UnitsInput
                      label={t('college.unitsRecommended', { row: r.label })}
                      value={r.rec}
                      max={maxUnits(r.kind)}
                      onChange={(v) => setRow(r.key, { rec: v })}
                    />
                  </td>
                  <td>{sourceCell(r.label, r.src, (s) => setRow(r.key, { src: s }))}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>

      <div className="target-lists">
        {list('course', t('college.coursesTitle'), 'college.courseRow', t('college.addCourse'))}
        {list('test', t('college.testsTitle'), 'college.testRow', t('college.addTest'))}
        {list(
          'document',
          t('college.docsTitle'),
          'college.docRow',
          t('college.addDoc'),
          shortcuts.length > 0 && (
            <div className="name-shortcuts" role="group" aria-labelledby={`${headingId}-sc`}>
              <span id={`${headingId}-sc`} className="small muted">
                {t('college.shortcutsLabel')}
              </span>
              <div className="row wrap">
                {shortcuts.map((n) => (
                  <button key={n} type="button" className="shortcut-chip" onClick={() => addItem('document', n)}>
                    <span aria-hidden="true">+ </span>
                    {n}
                  </button>
                ))}
              </div>
            </div>
          ),
        )}
      </div>

      <TextAreaField label={t('college.notes')} value={notes} rows={3} onChange={(e) => setNotes(e.target.value)} />
      {error && (
        <div role="alert" className="target-error">
          {error}
        </div>
      )}
      <div className="row wrap">
        <Button variant="primary" disabled={busy} onClick={() => void submit()}>
          {t('college.saveTarget')}
        </Button>
        {target && (
          <Button className="line-delete" disabled={busy} onClick={() => void del()}>
            {t('college.deleteTarget')}
          </Button>
        )}
      </div>
    </section>
  );
}
