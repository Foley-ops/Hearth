import { FlagCards } from './FlagCards';
import type { ProgressParts } from './ProgressPage';
import { ReadingCharts } from './ReadingCharts';

/** What each Progress section shows. */
export const DEFAULT_PARTS: ProgressParts = {
  flags: (s, student) => <FlagCards flags={s.flags} student={student} />,
  reading: (s, student) => <ReadingCharts s={s} student={student} />,
};
