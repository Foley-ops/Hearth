export interface Occurrence {
  blockId: string;
  occurrenceStart: string;
  start: string;
  end: string;
  durationMin: number;
  title: string;
  categoryId: string | null;
  studentIds: string[];
  together: boolean;
  status: 'planned' | 'now' | 'done' | 'skipped';
  source: 'local' | 'program' | 'external';
  pinned: boolean;
  recurring: boolean;
  lessonId: string | null;
  assignmentId: string | null;
  notes: string | null;
}

export interface Conflict {
  a: { blockId: string; occurrenceStart: string; title: string };
  b: { blockId: string; occurrenceStart: string; title: string };
  studentId: string | null;
}

export interface Household {
  id: string;
  name: string;
  timezone: string;
  dayStart: string;
  dayEnd: string;
}

export interface Totals {
  done: number;
  total: number;
  students: { studentId: string; academicMin: number; done: number; total: number }[];
  togetherMin: number;
  lifeMin: number;
  mealMin: number;
  otherMin: number;
}

export interface Rhythm {
  id: string;
  name: string;
  blocks: {
    id: string;
    title: string;
    categoryId: string;
    startTime: string;
    durationMin: number;
    lanesJson: string;
  }[];
  span: [string, string] | null;
}

export interface ShiftMove {
  blockId: string;
  occurrenceStart: string;
  recurring: boolean;
  title: string;
  from: string;
  to: string;
}

export const occKey = (o: { blockId: string; occurrenceStart: string }) => `${o.blockId}@${o.occurrenceStart}`;
