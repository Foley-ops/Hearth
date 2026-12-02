/** `progress.summary` (PROGRESS_ANALYTICS §3–§5), as the server sends it. Dates are YYYY-MM-DD. */
export type Range = 'weeks4' | 'term' | 'year';

export interface Scope {
  studentId: string;
  range: Range;
  from: string;
  to: string;
  term: string | null;
}

export interface StoredFlag {
  id: string;
  studentId: string;
  status: 'active' | 'snoozed' | 'dismissed' | 'resolved';
  raisedAt: string;
  snoozedUntil: string | null;
  rule: string;
  /** The chart it belongs to: A1 … E1. */
  metric: string;
  subject: string;
  title: string;
  detail: string;
  ruleText: string;
  severity: number;
  numbers: Record<string, unknown>;
  thresholds: Record<string, unknown>;
  from: string;
  to: string;
}

export interface FlagList {
  shown: StoredFlag[];
  waiting: StoredFlag[];
}

export interface FinishedBook {
  entryId: string;
  title: string;
  finishedOn: string;
  days: number;
  readTogether: boolean;
  rollingMedian: number;
}

export interface WeekValue {
  weekStart: string;
  value: number;
}

export interface MinutesWeek {
  weekStart: string;
  independent: number;
  together: number;
}

export interface SectionTime {
  nodeId: string;
  label: string;
  done: boolean;
  activeMinutes: number | null;
  calendarDays: number | null;
}

export interface TextbookCharts {
  textbookId: string;
  title: string;
  b1: {
    textbookId: string;
    title: string;
    sections: SectionTime[];
    median: number | null;
    p25: number | null;
    p75: number | null;
    sample: number;
  };
  b2: {
    textbookId: string;
    unitKind: string;
    total: number;
    weeks: string[];
    planned: number[];
    done: number[];
    plannedNow: number;
    doneNow: number;
    behindBy: number;
    behindWeeks: number;
    projection: { likely: string; early: string; late: string | null; pace: number } | null;
    finished: boolean;
  };
  b3: { nodeId: string; label: string; firstTryPct: number | null; band: string; problems: number }[];
}

export interface GradedItem {
  assignmentId: string;
  courseId: string;
  title: string;
  kind: 'test' | 'practice' | 'project';
  percent: number;
  mapped: boolean;
  on: string;
}

export interface CourseCharts {
  courseId: string;
  title: string;
  c1: {
    courseId: string;
    items: GradedItem[];
    ewma: number[];
    baseline: { mean: number; sd: number; low: number; high: number; items: number } | null;
  };
  /** C2: weekly means; `mapped` when a week's practice or test mean counts a mastery level as percent. */
  c2: { weekStart: string; practice: number | null; test: number | null; mapped: boolean }[];
  /** C2's headline: every practice and test item in the same 8 weeks, each counted once. */
  c2Mean: { practice: number | null; practiceN: number; test: number | null; testN: number };
  c3: {
    courseId: string;
    assistedPct: number | null;
    assistedN: number;
    unassistedPct: number | null;
    unassistedN: number;
  } | null;
}

export interface AdherenceWeek {
  weekStart: string;
  plannedHours: number;
  doneHours: number;
  carryOvers: number;
}

export interface Summary {
  scope: Scope;
  flags: FlagList;
  a1: { books: FinishedBook[]; median: number | null };
  a2: { unit: 'chapters' | 'pages'; weeks: WeekValue[]; recent: number };
  a3: MinutesWeek[];
  textbooks: TextbookCharts[];
  courses: CourseCharts[];
  d1: { subject: string; weeks: AdherenceWeek[] }[];
  d2: { weekStart: string; minutes: Record<string, number> }[];
  e1: { testName: string; subject: string | null; points: { takenOn: string; scaleScore: number }[] }[];
  tutorUsed: boolean;
}

/** "Nov 9" from 2026-11-09 (no time zone shift: dates are already the household's). */
export function shortDate(iso: string): string {
  const [y, m, d] = iso.split('-').map(Number);
  return new Date(y, m - 1, d).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
}

/** `progress.balance` (COLLEGE_PREP §2.4), as the server sends it. Facts only: no target or flag. */
export interface BalanceCourse {
  id: string;
  title: string;
  subject: string | null;
  /** The course carries the college-prep tag (COLLEGE_PREP §4.5): badge only. */
  collegePrep?: boolean;
}

export interface BalanceEvidence {
  kind: 'course' | 'lesson' | 'assignment' | 'time' | 'line';
  id: string;
  title: string;
  courseId: string | null;
  subject: string | null;
  enrolled: boolean;
  /** YYYY-MM-DD in the household's time zone. */
  on: string | null;
  minutes: number | null;
  credits: number | null;
}

export interface BalanceRow {
  area: string;
  label: string;
  courses: BalanceCourse[];
  lessonsDone: number;
  assignmentsDone: number;
  minutes: number;
  credits: number;
  evidence: BalanceEvidence[];
}

export interface Balance {
  schoolYear: string;
  /** Areas with anything this year, in vocabulary order (never by size). */
  rows: BalanceRow[];
  emptyAreas: string[];
  noArea: {
    subjects: string[];
    courses: {
      id: string;
      title: string;
      subject: string | null;
      lessonsDone: number;
      assignmentsDone: number;
      minutes: number;
    }[];
  };
  unlinkedMinutes: number;
}
