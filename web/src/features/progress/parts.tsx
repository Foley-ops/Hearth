import { FlagCards } from './FlagCards';
import type { ProgressParts } from './ProgressPage';

/** What each Progress section shows. */
export const DEFAULT_PARTS: ProgressParts = {
  flags: (s, student) => <FlagCards flags={s.flags} student={student} />,
};
