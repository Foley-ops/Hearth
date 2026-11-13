export interface Book {
  id: string;
  isbn: string | null;
  title: string;
  authors: string | null;
  publisher: string | null;
  pages: number | null;
  kind: 'reading' | 'textbook';
}

export interface Textbook {
  id: string;
  bookId: string;
  studentId: string;
  courseId: string | null;
  series: string | null;
  seriesPosition: number | null;
  status: 'in_use' | 'finished' | 'queued';
  startedOn: string | null;
  finishedOn: string | null;
  paceUnitsPerWeek: number;
  book: Book;
  companions: string[];
  courseTitle: string | null;
  /** "review:<status>" once a shared structure pack was imported. */
  structurePackId?: string | null;
}

export interface StructureNode {
  id: string;
  textbookId: string;
  parentId: string | null;
  kind: 'part' | 'chapter' | 'section' | 'problem_set' | 'page_range' | 'lesson_step';
  position: number;
  number: string | null;
  title: string | null;
  numbering: string | null;
  problemCount: number | null;
  pageFrom: number | null;
  pageTo: number | null;
  status: 'todo' | 'in_progress' | 'done';
  children: StructureNode[];
}

export interface Projection {
  done: number;
  total: number;
  unitKind: string;
  pace: number;
  currentChapter: string | null;
  projectedFinish: string | null;
}

export interface ReadingSession {
  id: string;
  onDate: string;
  minutes: number | null;
  pages: number | null;
  chapters: number | null;
}

export interface ReadingEntry {
  id: string;
  studentId: string;
  bookId: string;
  status: 'reading' | 'finished' | 'abandoned';
  startedOn: string;
  finishedOn: string | null;
  rating: number | null;
  readTogether: boolean;
  book: Book;
  minutes: number;
  pagesRead: number;
  chaptersRead: number;
  daysToFinish: number | null;
  sessions: ReadingSession[];
}

export interface Check {
  id: string;
  readingEntryId: string;
  kind: 'questions' | 'narration_audio' | 'narration_text' | 'report';
  prompt: string | null;
  status: 'waiting' | 'submitted' | 'checked';
}
