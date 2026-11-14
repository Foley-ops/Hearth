import { useCommand } from '../../../api/hooks';
import type { HelperWhy } from './useTutor';

/** Every student helper (`STUDENT_HELPERS`). */
export type HelperKey = 'hint_tutor' | 'writing_coach' | 'word_help' | 'dictation' | 'practice_quiz';

/** One helper as the portal shows it. A helper that is off for the student, isn't set up here, or
 * doesn't fit this work isn't listed at all. */
export interface HelperEntry {
  key: HelperKey;
  on: boolean;
  why: HelperWhy;
  minutesLeft?: number;
  left?: number;
}

/** `helper.status {assignmentId?}`. */
export interface HelperStatus {
  helpers: HelperEntry[];
  /** She is taking an assessment now (content helpers are off). */
  assessment: boolean;
  /** With an assignment: its part of the book can have a practice quiz. */
  quizReady?: boolean;
}

/** `helper.wordHelp`: the meaning and an example, or `message` when there is none. */
export interface WordHelpResult {
  word: string;
  meaning: string | null;
  example: string | null;
  message: string | null;
  sessionId: string;
  turn: number;
}

export interface QuizQuestion {
  index: number;
  kind: 'choice' | 'short';
  text: string;
  choices?: string[];
}

/** `helper.quiz.start`: the questions, never their answers. */
export interface QuizStart {
  sessionId: string;
  title: string;
  questions: QuizQuestion[];
  turn: number;
}

/** `helper.quiz.answer`: checked in code on the server. */
export interface QuizAnswerResult {
  index: number;
  correct: boolean;
  answer: string;
  why: string;
  score: { right: number; answered: number; total: number };
  done: boolean;
}

/** The signed-in student's helpers (S352). With every helper off nothing else is called. */
export function useHelpers(assignmentId?: string, enabled = true) {
  const q = useCommand<HelperStatus>('helper.status', assignmentId ? { assignmentId } : {}, {
    enabled,
    staleTime: 30_000,
    retry: false,
  });
  const entry = (key: HelperKey) => q.data?.helpers.find((h) => h.key === key);
  return {
    status: q.data,
    entry,
    on: (key: HelperKey) => entry(key)?.on === true,
    loading: q.isLoading,
  };
}

/** A word the helper can explain: 1 to 3 words of letters, apostrophes and hyphens, at most 40
 * characters (the server checks the same). */
export function cleanWord(s: string): string | null {
  const w = s.replace(/\s+/g, ' ').trim();
  if (!w || w.length > 40) return null;
  const parts = w.split(' ');
  if (parts.length > 3) return null;
  return parts.every((p) => /^[\p{L}'’-]+$/u.test(p) && /\p{L}/u.test(p)) ? w : null;
}
