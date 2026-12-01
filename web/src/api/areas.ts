import { t } from '../i18n';

/** The fixed subject-area vocabulary (COLLEGE_PREP §2.1), in the order every view uses. Labels only. */
export const AREAS = [
  'english',
  'mathematics',
  'science',
  'social_studies',
  'world_language',
  'computer_science',
  'arts',
  'pe_health',
  'electives',
  'other',
] as const;

export type Area = (typeof AREAS)[number];

export function areaLabel(key: string): string {
  return (AREAS as readonly string[]).includes(key) ? t(`areas.${key}`) : key;
}
