export interface Course {
  id: string;
  title: string;
  subjectId: string | null;
  gradeBand: string | null;
  gradingScheme: 'weighted' | 'points' | 'letter' | 'mastery4' | 'complete';
  weights: Record<string, number>;
  textbookId: string | null;
  studentIds: string[];
  /** The R31 college-prep tag (COLLEGE_PREP §4.5). */
  collegePrep?: boolean;
  /** standard, honors, ap, ib, college, other, or null (the guardian's choice). */
  level?: string | null;
}

/** `course.get` (guardians only): the course row with the three record texts list rows never carry. */
export interface CourseRecord {
  id: string;
  title: string;
  collegePrep: boolean;
  level: string | null;
  description: string;
  syllabus: string;
  materials: string;
}

export interface Item {
  id: string;
  position: number;
  label: string;
  answerMode: string;
  points: number | null;
}

export interface Assignment {
  id: string;
  courseId: string;
  studentId: string;
  lessonId: string | null;
  templateKey: string | null;
  /** The part of a textbook this work comes from, if any. */
  structureNodeId?: string | null;
  title: string;
  steps: { id: string; label: string }[];
  answerMode: string;
  gradingMode: 'auto' | 'parent' | 'self';
  category: string | null;
  pointsPossible: number | null;
  dueDate: string | null;
  status: 'todo' | 'in_progress' | 'submitted' | 'graded' | 'returned';
  items: Item[];
  courseTitle: string;
  /** The reusable rubric attached to it (S330), if any. */
  rubricId?: string | null;
}

/** A reusable rubric (`rubric.list`, adults): levels best first, points descending. */
export interface Rubric {
  id: string;
  title: string;
  criteria: { label: string; levels: { label: string; points: number; descriptor: string }[] }[];
  createdAt: string;
  updatedAt: string;
}

export interface Grade {
  score: number | null;
  maxScore: number | null;
  masteryLevel: number | null;
  complete: boolean | null;
  feedback: string | null;
}

export interface Gradebook {
  course: Course;
  rows: { assignment: Assignment; grade: Grade | null; chip: 'done' | 'in_progress' | 'todo' | 'needs_grading' }[];
  average: { percent: number | null; letter: string | null; mastery: number | null; display: string };
}

export interface LessonView {
  id: string;
  title: string;
  status: string;
  unitId: string;
  unitTitle: string;
  courseId: string;
  courseTitle: string;
  studentId: string | null;
  position: number;
  estMinutes: number | null;
}

export interface Board {
  todo: LessonView[];
  inProgress: LessonView[];
  done: LessonView[];
}
