import { useId } from 'react';
import { useCommand } from '../api/hooks';
import { areaLabel } from '../api/areas';
import { useSession } from '../app/session';
import { t } from '../i18n';

/**
 * "Counts toward" (COLLEGE_PREP §4.5, UI_SPEC_ADDENDUM_2 §5): a link from a college target's
 * requirement row to a course or a transcript line. Guardians only: the chips never show on a
 * student screen or for a co-teacher, and only a guardian's web calls `college.courseLinks`.
 */

/** One link from a row to a course, as `college.courseLinks` returns it. */
export interface CourseLink {
  courseId: string;
  studentId: string;
  requirementId: string;
  /** The target's college name. */
  target: string;
  /** The row's name: an area's label, "Lab science" or the course name as typed. */
  row: string;
}

/** A requirement row as `college.list` returns it (the fields a row's name needs). */
interface RowLike {
  id: string;
  kind: string;
  area: string | null;
  lab: boolean;
  label: string;
}

interface TargetLike {
  name: string;
  studentId: string;
  requirements: RowLike[];
}

/** A row a course or a line can count toward, named "<target> · <row>". */
export interface TowardRow {
  requirementId: string;
  studentId: string;
  target: string;
  row: string;
}

/** A row's name as the grid shows it: the area's label, "Lab science" or the name as typed. */
export function rowName(r: RowLike): string {
  if (r.kind === 'area') return r.lab ? t('transcript.isLab') : areaLabel(r.area ?? 'other');
  if (r.kind === 'total') return t('college.totalRow');
  return r.label;
}

/** The rows of `targets` that a course or a line can count toward: area (with lab) and course rows. */
export function towardRows(targets: TargetLike[]): TowardRow[] {
  return targets.flatMap((tg) =>
    tg.requirements
      .filter((r) => r.kind === 'area' || r.kind === 'course')
      .map((r) => ({ requirementId: r.id, studentId: tg.studentId, target: tg.name, row: rowName(r) })),
  );
}

/** The household's course links for a guardian; for anyone else, none, and no call is made. */
export function useCourseLinks(): CourseLink[] {
  const guardian = useSession().data?.me?.role === 'guardian';
  const q = useCommand<CourseLink[]>('college.courseLinks', {}, { enabled: guardian });
  return guardian ? (q.data ?? []) : [];
}

/** The links of one course, for one child when `studentId` is given. */
export function linksOf(links: CourseLink[], courseId: string | null | undefined, studentId?: string): CourseLink[] {
  if (!courseId) return [];
  return links.filter((l) => l.courseId === courseId && (!studentId || l.studentId === studentId));
}

/** The grey "Counts toward: <target> · <row>" chips, after the College prep badge. */
export function CountsTowardChips({ links }: { links: { requirementId: string; target: string; row: string }[] }) {
  if (links.length === 0) return null;
  // A row linked twice (a line and its course) is one chip.
  const unique = links.filter((l, i) => links.findIndex((x) => x.requirementId === l.requirementId) === i);
  return (
    <>
      {unique.map((l) => (
        <span key={l.requirementId} className="counts-toward-chip">
          {t('college.countsToward', { target: l.target, row: l.row })}
        </span>
      ))}
    </>
  );
}

/**
 * The **Counts toward** multi-select: the chosen rows as removable chips, rows linked another way
 * (a line's links through its course) as fixed chips, and a select to add one of the other rows.
 * Each choice links or unlinks at once.
 */
export function CountsTowardSelect({
  options,
  selected,
  fixed = [],
  disabled = false,
  onAdd,
  onRemove,
}: {
  /** Every row that can be chosen, with its label. */
  options: { requirementId: string; label: string }[];
  /** The ids of the chosen rows. */
  selected: string[];
  /** Fixed chips: "<target> · <row> · through the course". */
  fixed?: { requirementId: string; label: string }[];
  disabled?: boolean;
  onAdd: (requirementId: string) => void;
  onRemove: (requirementId: string) => void;
}) {
  const id = useId();
  const chosen = options.filter((o) => selected.includes(o.requirementId));
  const rest = options.filter((o) => !selected.includes(o.requirementId));
  return (
    <div className="field counts-toward-field">
      <label htmlFor={id}>{t('college.towardLabel')}</label>
      <div className="counts-toward-box">
        {chosen.map((o) => (
          <span key={o.requirementId} className="counts-toward-pick">
            {o.label}
            <button
              type="button"
              className="counts-toward-remove"
              disabled={disabled}
              aria-label={t('college.towardRemove', { name: o.label })}
              onClick={() => onRemove(o.requirementId)}
            >
              ×
            </button>
          </span>
        ))}
        {fixed.map((f) => (
          <span key={`fixed-${f.requirementId}`} className="counts-toward-pick fixed">
            {t('college.throughCourse', { name: f.label })}
          </span>
        ))}
        <select
          id={id}
          value=""
          disabled={disabled || rest.length === 0}
          onChange={(e) => {
            if (e.target.value) onAdd(e.target.value);
          }}
        >
          <option value="">{t('college.towardAdd')}</option>
          {rest.map((o) => (
            <option key={o.requirementId} value={o.requirementId}>
              {o.label}
            </option>
          ))}
        </select>
      </div>
    </div>
  );
}
