import { t } from '../i18n';

/**
 * The R31 "College prep" pill (COLLEGE_PREP §4.5, UI_SPEC_ADDENDUM_2 §5): blue tint, 11px bold
 * uppercase, after a course title wherever courses are listed. Renders nothing for an untagged
 * course, so callers pass the course's tag straight through.
 */
export function CollegePrepBadge({ show = true }: { show?: boolean }) {
  if (!show) return null;
  return <span className="college-prep-badge">{t('courses.collegePrep')}</span>;
}
