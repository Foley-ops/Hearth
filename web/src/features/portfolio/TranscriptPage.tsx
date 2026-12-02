import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { Link, useParams, useSearchParams } from 'react-router';
import { useSession } from '../../app/session';
import { AREAS, areaLabel } from '../../api/areas';
import { call, upload, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import {
  DESCRIPTION_MAX,
  LEVELS,
  MATERIALS_MAX,
  SYLLABUS_MAX,
  counterText,
  levelLabel,
  sizeText,
} from '../../api/levels';
import type { Student } from '../../api/types';
import {
  Button,
  Card,
  Checkbox,
  Dialog,
  EmptyState,
  Field,
  SelectField,
  TabPanel,
  Tabs,
  TextAreaField,
  useToast,
} from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { CollegePrepBadge } from '../../components/CollegePrepBadge';
import { CountsTowardChips, CountsTowardSelect, towardRows, type TowardRow } from '../../components/CountsToward';
import { AddFileInput, RecordFiles } from '../../components/RecordFiles';
import { FindRequirements } from './FindRequirements';
import { TargetForm, type TargetRecord } from './TargetForm';
import { TargetGrid, type CollegeListing } from './TargetGrid';
import { t } from '../../i18n';
import { saveFile, type FilePayload } from '../../lib/download';
import './portfolio.css';

export interface TranscriptEntry {
  id: string;
  studentId: string;
  courseId: string | null;
  schoolYear: string;
  gradeLabel: string | null;
  title: string;
  finalGrade: string;
  credits: number;
  notes: string;
  area: string | null;
  level: string | null;
  whereTaken: string | null;
  provider: string;
  countsForHs: boolean;
  completed: boolean;
  collegePrep: boolean;
  isLab: boolean;
  description: string;
  syllabus: string;
  materials: string;
}

/** One area's high-school credits (COLLEGE_PREP §3.5); the lab figures are for Science only. */
export interface AreaCredits {
  area: string | null;
  earned: number;
  inProgress: number;
  labEarned: number | null;
  labInProgress: number | null;
}

/** The "High-school credits by area" totals, summed on the server from the guardian's credits. */
export interface CreditsByArea {
  areas: AreaCredits[];
  totalEarned: number;
  totalInProgress: number;
  notHighSchool: number;
}

/** The GPA and grading scale, exactly as the guardian typed them (COLLEGE_PREP §3.4). */
export interface TranscriptMeta {
  gpa: string;
  gpaScale: string;
  gradingScale: string;
}

interface Listing {
  currentYear: string;
  entries: TranscriptEntry[];
  /** Files each line's Files list shows (its own and its course's); lines with none are absent. */
  fileCounts?: Record<string, number>;
  creditsByArea?: CreditsByArea;
  /** Null until the guardian enters a GPA or grading scale. */
  meta?: TranscriptMeta | null;
}

/** Where a course was taken (COLLEGE_PREP §3.1). */
const PLACES = ['home', 'coop', 'online', 'dual_enrollment', 'other'] as const;

type Filter = 'all' | 'hs' | 'prep';
const FILTERS: Filter[] = ['all', 'hs', 'prep'];

function shows(f: Filter, e: TranscriptEntry): boolean {
  return f === 'all' || (f === 'hs' && e.countsForHs) || (f === 'prep' && e.collegePrep);
}

function credits(n: number): string {
  return n === 1 ? t('transcript.credit', { n }) : t('transcript.creditsN', { n });
}

/** "Science · lab", "Math" or "—". */
function areaText(e: TranscriptEntry): string {
  if (!e.area) return '—';
  const label = areaLabel(e.area);
  return e.area === 'science' && e.isLab ? t('transcript.labArea', { area: label }) : label;
}

/** "Co-op · Riverside Co-op", "Home" or "—". */
function whereText(e: TranscriptEntry): string {
  if (!e.whereTaken) return '—';
  const label = t(`transcript.place_${e.whereTaken}`);
  return e.whereTaken !== 'home' && e.provider ? `${label} · ${e.provider}` : label;
}

/** The small "Syllabus · 2 files" markers after a title. */
function marks(e: TranscriptEntry, files: number): string {
  const out: string[] = [];
  if (e.syllabus.trim()) out.push(t('transcript.markSyllabus'));
  if (files === 1) out.push(t('transcript.markFile'));
  else if (files > 1) out.push(t('transcript.markFiles', { n: files }));
  return out.join(' · ');
}

/** The year card's summary: high-school credits earned and in progress, as entered. */
function yearSum(lines: TranscriptEntry[]): string {
  const hs = lines.filter((l) => l.countsForHs);
  const earned = hs.filter((l) => l.completed).reduce((a, l) => a + l.credits, 0);
  const prog = hs.filter((l) => !l.completed).reduce((a, l) => a + l.credits, 0);
  const parts: string[] = [];
  if (earned) parts.push(t('transcript.earned', { credits: credits(earned) }));
  if (prog) parts.push(t('transcript.inProgress', { credits: credits(prog) }));
  return parts.length ? t('transcript.yearSum', { parts: parts.join(' · ') }) : t('transcript.yearNoHs');
}

/** A line's "Counts toward" links (COLLEGE_PREP §4.5): its own, and those through its course. */
interface LineToward {
  own: TowardRow[];
  course: TowardRow[];
}

/** The line's links from `college.list`, each with its row's target and name. */
function towardOf(e: TranscriptEntry, college: CollegeListing | undefined): LineToward {
  if (!college) return { own: [], course: [] };
  const rows = new Map(towardRows(college.targets).map((r) => [r.requirementId, r]));
  const pick = (want: (l: CollegeListing['links'][number]) => boolean) =>
    college.links.filter(want).flatMap((l) => rows.get(l.requirementId) ?? []);
  return {
    own: pick((l) => l.transcriptEntryId === e.id),
    course: e.courseId ? pick((l) => l.courseId === e.courseId) : [],
  };
}

/** The record line's chips: the line's own links and its course's. */
function chipsOf(e: TranscriptEntry, college: CollegeListing | undefined): TowardRow[] {
  const { own, course } = towardOf(e, college);
  return [...own, ...course];
}

const rowText = (r: TowardRow) => t('college.towardRow', { target: r.target, row: r.row });

/** The course drawer's **Counts toward**: the child's target rows; links through the course are fixed. */
function LineTowardField({ e, college }: { e: TranscriptEntry; college: CollegeListing }) {
  const toast = useToast();
  const link = useMutationCommand('college.link', ['college.']);
  const unlink = useMutationCommand('college.unlink', ['college.']);
  const fail = (err: unknown) => toast.show((err as ApiError).message, { tone: 'error' });
  const toward = towardOf(e, college);
  return (
    <CountsTowardSelect
      options={towardRows(college.targets).map((r) => ({ requirementId: r.requirementId, label: rowText(r) }))}
      selected={toward.own.map((r) => r.requirementId)}
      fixed={toward.course.map((r) => ({ requirementId: r.requirementId, label: rowText(r) }))}
      disabled={link.isPending || unlink.isPending}
      onAdd={(requirementId) => link.mutate({ requirementId, transcriptEntryId: e.id }, { onError: fail })}
      onRemove={(requirementId) => unlink.mutate({ requirementId, transcriptEntryId: e.id }, { onError: fail })}
    />
  );
}

/** The editable fields of a line, shared by the course drawer and "Add a past course". */
interface LineDraft {
  area: string;
  level: string;
  whereTaken: string;
  provider: string;
  credits: string;
  finalGrade: string;
  completed: boolean;
  countsForHs: boolean;
  collegePrep: boolean;
  isLab: boolean;
  description: string;
  syllabus: string;
  materials: string;
  notes: string;
}

function draftOf(e: TranscriptEntry | null): LineDraft {
  return {
    area: e?.area ?? '',
    level: e?.level ?? '',
    whereTaken: e?.whereTaken ?? '',
    provider: e?.provider ?? '',
    credits: String(e?.credits ?? 0),
    finalGrade: e?.finalGrade ?? '',
    // A past course is completed by default (UI_SPEC_ADDENDUM_2 §3).
    completed: e?.completed ?? true,
    countsForHs: e?.countsForHs ?? false,
    collegePrep: e?.collegePrep ?? false,
    isLab: e?.isLab ?? false,
    description: e?.description ?? '',
    syllabus: e?.syllabus ?? '',
    materials: e?.materials ?? '',
    notes: e?.notes ?? '',
  };
}

/** The `transcript.upsert` fields of a draft. */
function payloadOf(d: LineDraft) {
  return {
    area: d.area || null,
    level: d.level || null,
    whereTaken: d.whereTaken || null,
    provider: d.whereTaken && d.whereTaken !== 'home' ? d.provider : '',
    credits: Number(d.credits || 0),
    finalGrade: d.finalGrade,
    completed: d.completed,
    countsForHs: d.countsForHs,
    collegePrep: d.collegePrep,
    isLab: d.area === 'science' && d.isLab,
    description: d.description,
    syllabus: d.syllabus,
    materials: d.materials,
    notes: d.notes,
  };
}

/** A line's fields; `disabled` shows them read-only (a co-teacher, UI_SPEC_ADDENDUM_2 §3). */
function LineFields({
  d,
  set,
  files,
  disabled = false,
}: {
  d: LineDraft;
  set: (d: LineDraft) => void;
  files: ReactNode;
  disabled?: boolean;
}) {
  return (
    <>
      <div className="line-grid">
        <SelectField
          label={t('transcript.area')}
          value={d.area}
          disabled={disabled}
          onChange={(e) => set({ ...d, area: e.target.value })}
        >
          <option value="">{t('courses.noArea')}</option>
          {AREAS.map((a) => (
            <option key={a} value={a}>
              {areaLabel(a)}
            </option>
          ))}
        </SelectField>
        <SelectField
          label={t('transcript.level')}
          value={d.level}
          disabled={disabled}
          onChange={(e) => set({ ...d, level: e.target.value })}
        >
          <option value="">{t('courses.levelNone')}</option>
          {LEVELS.map((l) => (
            <option key={l} value={l}>
              {levelLabel(l)}
            </option>
          ))}
        </SelectField>
        <SelectField
          label={t('transcript.whereTaken')}
          value={d.whereTaken}
          disabled={disabled}
          onChange={(e) => set({ ...d, whereTaken: e.target.value })}
        >
          <option value="">{t('transcript.placeNone')}</option>
          {PLACES.map((p) => (
            <option key={p} value={p}>
              {t(`transcript.place_${p}`)}
            </option>
          ))}
        </SelectField>
        {d.whereTaken && d.whereTaken !== 'home' && (
          <Field
            label={t('transcript.provider')}
            value={d.provider}
            disabled={disabled}
            onChange={(e) => set({ ...d, provider: e.target.value })}
          />
        )}
        <Field
          label={t('transcript.credits')}
          type="number"
          min={0}
          max={10}
          step={0.25}
          value={d.credits}
          disabled={disabled}
          onChange={(e) => set({ ...d, credits: e.target.value })}
        />
        <Field
          label={t('transcript.finalGrade')}
          value={d.finalGrade}
          disabled={disabled}
          onChange={(e) => set({ ...d, finalGrade: e.target.value })}
        />
      </div>
      <div className="line-checks">
        <Checkbox
          label={t('transcript.completed')}
          checked={d.completed}
          disabled={disabled}
          onChange={(e) => set({ ...d, completed: e.target.checked })}
        />
        <Checkbox
          label={t('transcript.countsForHs')}
          checked={d.countsForHs}
          disabled={disabled}
          onChange={(e) => set({ ...d, countsForHs: e.target.checked })}
        />
        <Checkbox
          label={t('transcript.collegePrep')}
          checked={d.collegePrep}
          disabled={disabled}
          onChange={(e) => set({ ...d, collegePrep: e.target.checked })}
        />
        {d.area === 'science' && (
          <Checkbox
            label={t('transcript.isLab')}
            checked={d.isLab}
            disabled={disabled}
            onChange={(e) => set({ ...d, isLab: e.target.checked })}
          />
        )}
      </div>
      <TextAreaField
        label={t('courses.description')}
        value={d.description}
        disabled={disabled}
        maxLength={DESCRIPTION_MAX}
        rows={4}
        hint={counterText(d.description, DESCRIPTION_MAX)}
        onChange={(e) => set({ ...d, description: e.target.value })}
      />
      <TextAreaField
        label={t('courses.syllabus')}
        value={d.syllabus}
        disabled={disabled}
        maxLength={SYLLABUS_MAX}
        rows={5}
        hint={counterText(d.syllabus, SYLLABUS_MAX)}
        onChange={(e) => set({ ...d, syllabus: e.target.value })}
      />
      <TextAreaField
        label={t('courses.materials')}
        value={d.materials}
        disabled={disabled}
        maxLength={MATERIALS_MAX}
        rows={3}
        hint={counterText(d.materials, MATERIALS_MAX)}
        onChange={(e) => set({ ...d, materials: e.target.value })}
      />
      {files}
      <TextAreaField
        label={t('transcript.notes')}
        value={d.notes}
        disabled={disabled}
        rows={2}
        onChange={(e) => set({ ...d, notes: e.target.value })}
      />
    </>
  );
}

function EntryRow({
  e,
  files,
  open,
  editable,
  toward,
  onOpen,
  onSaved,
}: {
  e: TranscriptEntry;
  files: number;
  open: boolean;
  /** The line's "Counts toward" rows, its own and through its course (guardians only; else none). */
  toward: TowardRow[];
  /** Guardians edit inline; a co-teacher sees the values as text and the ticks read-only. */
  editable: boolean;
  onOpen: () => void;
  onSaved: () => void;
}) {
  const toast = useToast();
  const [grade, setGrade] = useState(e.finalGrade);
  const [creditText, setCreditText] = useState(String(e.credits));
  const save = async (change: Partial<TranscriptEntry>) => {
    try {
      await call('transcript.upsert', { ...e, ...change });
      onSaved();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const saveInline = () => {
    if (grade === e.finalGrade && Number(creditText) === e.credits) return;
    void save({ finalGrade: grade, credits: Number(creditText) });
  };
  const m = marks(e, files);
  return (
    <tr className={open ? 'line-open' : undefined}>
      <th scope="row">
        <div className="line-title">
          <button type="button" className="line-link" aria-expanded={open} onClick={onOpen}>
            {e.title}
          </button>
          <CollegePrepBadge show={e.collegePrep} />
          <CountsTowardChips links={toward} />
          {m && <span className="line-marks">{m}</span>}
        </div>
      </th>
      <td>{areaText(e)}</td>
      <td>{e.level ? levelLabel(e.level) : '—'}</td>
      <td>{whereText(e)}</td>
      <td>
        {editable ? (
          <input
            aria-label={t('transcript.gradeFor', { course: e.title })}
            value={grade}
            onChange={(x) => setGrade(x.target.value)}
            onBlur={saveInline}
            size={6}
          />
        ) : (
          e.finalGrade || '—'
        )}
      </td>
      <td className="num">
        {editable ? (
          <input
            aria-label={t('transcript.creditsFor', { course: e.title })}
            type="number"
            min={0}
            max={10}
            step={0.25}
            value={creditText}
            onChange={(x) => setCreditText(x.target.value)}
            onBlur={saveInline}
            style={{ width: 72 }}
          />
        ) : (
          num(e.credits)
        )}
      </td>
      <td className="tick">
        <input
          type="checkbox"
          aria-label={t('transcript.completedFor', { course: e.title })}
          checked={e.completed}
          disabled={!editable}
          onChange={(x) => void save({ completed: x.target.checked })}
        />
      </td>
      <td className="tick">
        <input
          type="checkbox"
          aria-label={t('transcript.highSchoolFor', { course: e.title })}
          checked={e.countsForHs}
          disabled={!editable}
          onChange={(x) => void save({ countsForHs: x.target.checked })}
        />
      </td>
    </tr>
  );
}

/** The course drawer: every field of one line, its files and the course's, Save and Delete line;
 * read-only, with no Save, Delete or file upload, unless `editable` (guardians). */
function CourseDrawer({
  e,
  editable,
  college,
  onClose,
  onChanged,
}: {
  e: TranscriptEntry;
  editable: boolean;
  /** The child's targets and links (guardians); **Counts toward** shows when there is a target. */
  college?: CollegeListing;
  onClose: () => void;
  onChanged: () => void;
}) {
  const toast = useToast();
  const [d, setD] = useState<LineDraft>(() => draftOf(e));
  const [busy, setBusy] = useState(false);
  const closeRef = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    closeRef.current?.focus();
    const onKey = (k: KeyboardEvent) => {
      if (k.key === 'Escape') onClose();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [onClose]);
  const fail = (err: unknown) => toast.show((err as ApiError).message, { tone: 'error' });
  const save = async (ev: FormEvent) => {
    ev.preventDefault();
    setBusy(true);
    try {
      await call('transcript.upsert', { ...e, ...payloadOf(d) });
      onChanged();
    } catch (err) {
      fail(err);
    } finally {
      setBusy(false);
    }
  };
  const remove = async () => {
    setBusy(true);
    try {
      await call('transcript.delete', { id: e.id });
      onClose();
      onChanged();
    } catch (err) {
      fail(err);
      setBusy(false);
    }
  };
  return (
    <aside className="card line-drawer" aria-labelledby="line-drawer-h">
      <div className="line-drawer-head">
        <div className="titles">
          <h2 id="line-drawer-h">{e.title}</h2>
          <span className="muted small">
            {e.courseId
              ? t('transcript.gradebookLine', { year: e.schoolYear })
              : t('transcript.pastLine', { year: e.schoolYear })}
          </span>
        </div>
        <button ref={closeRef} type="button" className="btn btn-small" aria-label={t('common.close')} onClick={onClose}>
          ×
        </button>
      </div>
      <form className="line-form" onSubmit={save}>
        <LineFields
          d={d}
          set={setD}
          disabled={!editable}
          files={
            <>
              <RecordFiles ownerType="transcript_entry" ownerId={e.id} readOnly={!editable} />
              {e.courseId && (
                <RecordFiles ownerType="course" ownerId={e.courseId} label={t('transcript.fromCourse')} readOnly />
              )}
              {editable && college && college.targets.length > 0 && <LineTowardField e={e} college={college} />}
            </>
          }
        />
        {editable && (
          <div className="row wrap">
            <Button type="submit" variant="primary" disabled={busy}>
              {t('transcript.save')}
            </Button>
            <Button className="line-delete" disabled={busy} onClick={() => void remove()}>
              {t('transcript.deleteLine')}
            </Button>
          </div>
        )}
      </form>
    </aside>
  );
}

/**
 * The grade label of a line added by "Add a past course". Grade labels are the guardian's entry
 * and Hearth derives none (COLLEGE_PREP §3), so a past year never takes the student's current
 * label (which `transcript.upsert` gives a line sent without one): it takes the label of a line
 * of that year already on the record, or none. The current year keeps the server's default.
 */
function pastGradeLabel(entries: TranscriptEntry[], schoolYear: string, currentYear: string) {
  // The server stores "2024-25" as "2024–25".
  const year = schoolYear.trim().replace(/-/g, '–');
  if (year === currentYear) return {};
  return { gradeLabel: entries.find((x) => x.schoolYear === year && x.gradeLabel)?.gradeLabel ?? '' };
}

/** "Add a past course": the drawer's fields, a free School year, Completed ticked; files go up after the save. */
function PastCourseDialog({
  studentId,
  currentYear,
  entries,
  onClose,
  onAdded,
}: {
  studentId: string;
  currentYear: string;
  entries: TranscriptEntry[];
  onClose: () => void;
  onAdded: () => void;
}) {
  const [title, setTitle] = useState('');
  const [schoolYear, setSchoolYear] = useState('');
  const [d, setD] = useState<LineDraft>(() => draftOf(null));
  const [pending, setPending] = useState<File[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const submit = async (ev: FormEvent) => {
    ev.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const line = await call<TranscriptEntry>('transcript.upsert', {
        studentId,
        courseId: null,
        schoolYear,
        title,
        ...pastGradeLabel(entries, schoolYear, currentYear),
        ...payloadOf(d),
      });
      for (const f of pending) await upload('transcript_entry', line.id, f, f.name);
      onAdded();
      onClose();
    } catch (err) {
      setError((err as ApiError).message);
      setBusy(false);
    }
  };
  return (
    <Dialog open title={t('transcript.addPast')} onClose={onClose}>
      <form className="line-form" onSubmit={submit}>
        <div className="line-grid">
          <Field label={t('transcript.course')} value={title} required onChange={(e) => setTitle(e.target.value)} />
          <Field
            label={t('transcript.schoolYear')}
            value={schoolYear}
            required
            placeholder={currentYear}
            hint={t('transcript.schoolYearHint')}
            onChange={(e) => setSchoolYear(e.target.value)}
          />
        </div>
        <LineFields
          d={d}
          set={setD}
          files={
            <div className="record-files" role="group" aria-label={t('courses.files')}>
              <span className="record-files-label">{t('courses.files')}</span>
              {pending.map((f, i) => (
                <div key={`${f.name}-${i}`} className="record-file">
                  <span>{f.name}</span>
                  <span className="muted small">
                    {sizeText(f.size)} ·{' '}
                    <Button
                      variant="link"
                      size="small"
                      aria-label={t('courses.removeFileNamed', { name: f.name })}
                      onClick={() => setPending(pending.filter((_, j) => j !== i))}
                    >
                      {t('courses.removeFile')}
                    </Button>
                  </span>
                </div>
              ))}
              <AddFileInput onFile={(f) => setPending((p) => [...p, f])} />
            </div>
          }
        />
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={busy}>
            {t('transcript.add')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** A credit amount as entered: "2", "0.5", "1.25". */
function num(n: number): string {
  return String(Number(n.toFixed(2)));
}

/** "High-school credits by area": earned and in progress per area, the lab part of Science, the
 * total and the unticked lines. Facts only: no bars, no targets. */
function CreditsCard({ c }: { c: CreditsByArea }) {
  return (
    <Card title={t('transcript.byAreaTitle')} className="credits-card">
      <ul className="credit-areas">
        {c.areas.map((a) => {
          const lab = (a.labEarned ?? 0) > 0 || (a.labInProgress ?? 0) > 0;
          return (
            <li key={a.area ?? 'none'} className="credit-area">
              <span>{a.area ? areaLabel(a.area) : t('courses.noArea')}</span>
              <span>
                <strong>{num(a.earned)}</strong>
                {a.inProgress > 0 && (
                  <span className="credit-prog"> {t('transcript.plusInProgress', { n: num(a.inProgress) })}</span>
                )}
                {lab && (
                  <span className="muted">
                    {' · '}
                    {t('transcript.ofWhichLab', { n: num(a.labEarned ?? 0) })}
                    {(a.labInProgress ?? 0) > 0 &&
                      ` ${t('transcript.plusInProgress', { n: num(a.labInProgress ?? 0) })}`}
                  </span>
                )}
              </span>
            </li>
          );
        })}
      </ul>
      <div className="credit-total">
        <strong>
          {t('transcript.totalEarned', { n: num(c.totalEarned) })}
          {c.totalInProgress > 0 && (
            <span className="credit-prog"> {t('transcript.totalInProgress', { n: num(c.totalInProgress) })}</span>
          )}
        </strong>
        {c.notHighSchool > 0 && (
          <span className="small muted">
            {c.notHighSchool === 1 ? t('transcript.notHsOne') : t('transcript.notHsMany', { n: c.notHighSchool })}
          </span>
        )}
      </div>
    </Card>
  );
}

/** "GPA and grading scale": three free texts saved as typed when a field loses focus. Hearth
 * calculates nothing; a co-teacher sees them read-only. */
function GpaCard({
  studentId,
  meta,
  editable,
  onSaved,
}: {
  studentId: string;
  meta: TranscriptMeta | null;
  editable: boolean;
  onSaved: () => void;
}) {
  const toast = useToast();
  const [m, setM] = useState<TranscriptMeta>(() => meta ?? { gpa: '', gpaScale: '', gradingScale: '' });
  // What the server holds: a field that leaves focus unchanged saves nothing.
  const saved = useRef(m);
  const save = async () => {
    const was = saved.current;
    if (!editable || (m.gpa === was.gpa && m.gpaScale === was.gpaScale && m.gradingScale === was.gradingScale)) return;
    try {
      await call('transcript.setMeta', { studentId, ...m });
      saved.current = m;
      onSaved();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const field = (key: keyof TranscriptMeta, label: string) => (
    <Field
      label={label}
      value={m[key]}
      readOnly={!editable}
      onChange={(e) => setM({ ...m, [key]: e.target.value })}
      onBlur={() => void save()}
    />
  );
  return (
    <Card title={t('transcript.gpaTitle')} className="gpa-card">
      <div className="gpa-row">
        {field('gpa', t('transcript.gpa'))}
        {field('gpaScale', t('transcript.gpaScale'))}
      </div>
      {field('gradingScale', t('transcript.gradingScale'))}
      <span className="small muted">{t('transcript.gpaNote')}</span>
    </Card>
  );
}

/**
 * The College targets tab (UI_SPEC_ADDENDUM_2 §4, `CollegeTargets.dc.html`), guardians only. With no
 * target yet it shows only the helper, open, and **Add a target**; the helper is collapsed once a
 * target exists, and the targets grid (`TargetGrid`) shows. **Add a target** and a target's **Edit**
 * open the target form in place of the grid, with the helper collapsed.
 */
function TargetsTab({ studentId, name }: { studentId: string; name: string }) {
  const q = useCommand<CollegeListing>('college.list', { studentId });
  // The target being edited, 'new' for Add a target, null for none.
  const [editing, setEditing] = useState<TargetRecord | 'new' | null>(null);
  if (!q.data) return null;
  const none = q.data.targets.length === 0;
  const add = (
    <Button variant="primary" onClick={() => setEditing('new')}>
      {t('college.addTarget')}
    </Button>
  );
  return (
    <div className="targets-tab">
      <FindRequirements
        key={`${studentId}-${editing ? 'form' : 'grid'}`}
        searchUrl={q.data.searchUrl}
        defaultOpen={none && !editing}
      />
      {editing ? (
        <TargetForm
          key={editing === 'new' ? 'new' : editing.id}
          studentId={studentId}
          target={editing === 'new' ? undefined : editing}
          onDone={() => setEditing(null)}
        />
      ) : none ? (
        <div>{add}</div>
      ) : (
        <TargetGrid studentId={studentId} name={name} listing={q.data} add={add} onEdit={setEditing} />
      )}
    </div>
  );
}

/** `/transcript/:studentId`: the high-school record by school year, the course drawer and the PDF. */
export function TranscriptPage() {
  const { studentId = '' } = useParams();
  const toast = useToast();
  const guardian = useSession().data?.me?.role === 'guardian';
  // Guardians have the Record and College targets tabs (`?tab=targets`); `college.*` is guardian-only,
  // so a co-teacher sees the Record with no tab bar.
  const [params, setParams] = useSearchParams();
  const tab: 'record' | 'targets' = guardian && params.get('tab') === 'targets' ? 'targets' : 'record';
  const students = useCommand<Student[]>('student.list', {});
  const student = students.data?.find((s) => s.id === studentId);
  const q = useCommand<Listing>('transcript.list', { studentId });
  // The record's "Counts toward" chips and the drawer's field come from `college.list` (guardians only).
  const college = useCommand<CollegeListing>('college.list', { studentId }, { enabled: guardian && !!studentId });
  const collegeData = guardian ? college.data : undefined;
  const fill = useMutationCommand('transcript.fill', ['transcript.']);
  const [building, setBuilding] = useState(false);
  const [exporting, setExporting] = useState(false);
  // "High-school courses only", for the PDF and the record export: on by default when any line
  // counts for high school, until the guardian changes it.
  const [hsChoice, setHsChoice] = useState<boolean | null>(null);
  const [filter, setFilter] = useState<Filter>('all');
  const [openId, setOpenId] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const entries = q.data?.entries ?? [];
  const hsOnly = hsChoice ?? entries.some((e) => e.countsForHs);
  const fileCounts = q.data?.fileCounts ?? {};
  const shown = entries.filter((e) => shows(filter, e));
  // Newest school year first.
  const years = [...new Set(shown.map((e) => e.schoolYear))].sort().reverse();
  const open = entries.find((e) => e.id === openId) ?? null;
  const latestLabel = [...entries].reverse().find((e) => e.gradeLabel)?.gradeLabel ?? null;
  const refetch = q.refetch;
  const changed = useCallback(() => void refetch(), [refetch]);
  const closeDrawer = useCallback(() => setOpenId(null), []);
  const closeAdd = useCallback(() => setAdding(false), []);
  const build = async () => {
    setBuilding(true);
    try {
      saveFile(await call<FilePayload>('transcript.pdf', { studentId, hsOnly }));
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBuilding(false);
    }
  };
  const exportRecord = async () => {
    setExporting(true);
    try {
      saveFile(await call<FilePayload>('transcript.export', { studentId, hsOnly }));
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setExporting(false);
    }
  };
  const record = (
    <>
      <p className="muted small">{t('transcript.body')}</p>
      {q.data && (
        <div className="record-cards">
          {q.data.creditsByArea && <CreditsCard c={q.data.creditsByArea} />}
          <GpaCard
            key={studentId}
            studentId={studentId}
            meta={q.data.meta ?? null}
            editable={guardian}
            onSaved={changed}
          />
        </div>
      )}
      <div className="row wrap transcript-tools">
        <div role="group" aria-label={t('transcript.show')} className="row wrap">
          {FILTERS.map((f) => (
            <button
              key={f}
              type="button"
              className="pill-toggle filter-pill"
              aria-pressed={filter === f}
              onClick={() => setFilter(f)}
            >
              {t(`transcript.filter_${f}`)}
            </button>
          ))}
        </div>
        {guardian && (
          <div className="row wrap">
            <Button onClick={() => fill.mutate({ studentId })}>
              {t('transcript.fill', { year: q.data?.currentYear ?? '' })}
            </Button>
            <Button onClick={() => setAdding(true)}>{t('transcript.addPast')}</Button>
          </div>
        )}
      </div>
      {q.data && entries.length === 0 && <EmptyState>{t('transcript.none')}</EmptyState>}
      {q.data && entries.length > 0 && shown.length === 0 && <EmptyState>{t('transcript.noneShown')}</EmptyState>}
      <div className="transcript-layout">
        <div className="transcript-years">
          {years.map((y) => {
            const these = shown.filter((e) => e.schoolYear === y);
            const all = entries.filter((e) => e.schoolYear === y);
            const label = all.find((e) => e.gradeLabel)?.gradeLabel;
            return (
              <Card
                key={y}
                title={label ? `${y} · ${label}` : y}
                actions={<span className="muted year-sum">{yearSum(all)}</span>}
              >
                <div
                  className="table-wrap"
                  tabIndex={0}
                  role="region"
                  aria-label={t('transcript.yearTable', { year: y })}
                >
                  <table className="record-table">
                    <thead>
                      <tr>
                        <th scope="col">{t('transcript.course')}</th>
                        <th scope="col">{t('transcript.area')}</th>
                        <th scope="col">{t('transcript.level')}</th>
                        <th scope="col">{t('transcript.where')}</th>
                        <th scope="col">{t('transcript.finalGrade')}</th>
                        <th scope="col" className="num">
                          {t('transcript.credits')}
                        </th>
                        <th scope="col" className="tick">
                          {t('transcript.completed')}
                        </th>
                        <th scope="col" className="tick">
                          {t('transcript.highSchool')}
                        </th>
                      </tr>
                    </thead>
                    <tbody>
                      {these.map((e) => (
                        <EntryRow
                          key={`${e.id}-${e.finalGrade}-${e.credits}`}
                          e={e}
                          files={fileCounts[e.id] ?? 0}
                          open={e.id === openId}
                          editable={guardian}
                          toward={chipsOf(e, collegeData)}
                          onOpen={() => setOpenId(e.id)}
                          onSaved={changed}
                        />
                      ))}
                    </tbody>
                  </table>
                </div>
              </Card>
            );
          })}
        </div>
        {open && (
          <CourseDrawer
            key={open.id}
            e={open}
            editable={guardian}
            college={collegeData}
            onClose={closeDrawer}
            onChanged={changed}
          />
        )}
      </div>
      {guardian && adding && (
        <PastCourseDialog
          studentId={studentId}
          currentYear={q.data?.currentYear ?? ''}
          entries={entries}
          onClose={closeAdd}
          onAdded={changed}
        />
      )}
    </>
  );
  return (
    <main className="page transcript-page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">
            <Link to={`/portfolio/${studentId}`}>{t('transcript.eyebrow')}</Link> › {t('transcript.crumb')}
          </span>
          <h1>{t('transcript.title', { name: student?.displayName ?? '' })}</h1>
          {latestLabel && <span className="small">{latestLabel}</span>}
        </div>
        {tab === 'record' && (
          <div className="row">
            <Checkbox
              label={t('transcript.hsOnly')}
              checked={hsOnly}
              onChange={(ev) => setHsChoice(ev.target.checked)}
            />
            <Button disabled={exporting} onClick={() => void exportRecord()}>
              {exporting ? t('transcript.exporting') : t('transcript.exportRecord')}
            </Button>
            <Button variant="primary" disabled={building} onClick={() => void build()}>
              {building ? t('portfolio.building') : t('transcript.buildPdf')}
            </Button>
            {studentId && q.data && (
              <AiAction
                key={`${studentId}:${q.data.currentYear}`}
                feature="course_descriptions"
                input={{ studentId, schoolYear: q.data.currentYear }}
                label={t('transcript.descriptionsAI')}
                size="normal"
              />
            )}
          </div>
        )}
      </header>
      {guardian ? (
        <>
          <Tabs
            className="tabs-underline"
            idPrefix="transcript-tab"
            label={t('transcript.sections')}
            tabs={[
              { value: 'record', label: t('transcript.tab_record') },
              { value: 'targets', label: t('transcript.tab_targets') },
            ]}
            value={tab}
            onChange={(v) => setParams(v === 'targets' ? { tab: 'targets' } : {})}
          />
          <TabPanel idPrefix="transcript-tab" value={tab}>
            {tab === 'targets' ? <TargetsTab studentId={studentId} name={student?.displayName ?? ''} /> : record}
          </TabPanel>
        </>
      ) : (
        record
      )}
    </main>
  );
}
