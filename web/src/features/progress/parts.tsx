import { FlagCards } from './FlagCards';
import type { ProgressParts } from './ProgressPage';
import { GradeCharts } from './GradeCharts';
import { HabitsChart } from './HabitsChart';
import { ReadingCharts } from './ReadingCharts';
import { SubjectBalance } from './SubjectBalance';
import { TextbookCharts } from './TextbookCharts';

/** What each Progress section shows. */
export const DEFAULT_PARTS: ProgressParts = {
  flags: (s, student) => <FlagCards flags={s.flags} student={student} />,
  balance: (_s, student) => <SubjectBalance key={student.id} student={student} />,
  reading: (s, student) => <ReadingCharts s={s} student={student} />,
  textbooks: (s, student) => <TextbookCharts s={s} student={student} />,
  grades: (s, student) => <GradeCharts s={s} student={student} />,
  habits: (s, student) => <HabitsChart s={s} student={student} />,
};
