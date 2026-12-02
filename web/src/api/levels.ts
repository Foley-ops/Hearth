import { t } from '../i18n';

/** A course's or transcript line's level (COLLEGE_PREP §3.1): the guardian's choice, never inferred. */
export const LEVELS = ['standard', 'honors', 'ap', 'ib', 'college', 'other'] as const;

export type Level = (typeof LEVELS)[number];

export function levelLabel(key: string): string {
  return (LEVELS as readonly string[]).includes(key) ? t(`courses.level_${key}`) : key;
}

/** "412 / 4,000": a record text's length against its limit, in characters. */
export function counterText(text: string, max: number): string {
  return t('courses.counter', { n: [...text].length.toLocaleString('en-US'), max: max.toLocaleString('en-US') });
}

/** Character limits of the record texts (COLLEGE_PREP §3.1, §3.2). */
export const DESCRIPTION_MAX = 4000;
export const SYLLABUS_MAX = 20000;
export const MATERIALS_MAX = 4000;

/** A file size for a Files list: "812 B", "14 KB", "2.1 MB". */
export function sizeText(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}
