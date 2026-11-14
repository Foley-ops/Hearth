import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { call, type ApiError } from '../../../api/call';
import { useCommand } from '../../../api/hooks';

/** The helpers that answer through `tutor.ask` (S350 the hint tutor; S351 the writing coach). */
export type HelperFeature = 'hint_tutor' | 'writing_coach';

/** A turn as the student saw it (never Hearth's reasons or what it withheld). */
export interface HelperTurn {
  n: number;
  who: 'student' | 'helper';
  text: string;
  itemId?: string;
  itemLabel?: string;
  at: string;
  kind?: string;
}

export interface HelperSession {
  id: string;
  feature: string;
  assignmentId: string | null;
  onDate: string;
  ended: boolean;
  turns: HelperTurn[];
  minutesLeft: number | null;
  /** Hint tutor only: item id → hints left for that problem. */
  hintsLeft: Record<string, number>;
}

/** Why a helper the student has is off for this work (`tutor.status`, `helper.status`). */
export type HelperWhy = 'test' | 'assessment' | 'turnedIn' | 'offHere' | 'limit' | null;

export interface HelperOffer {
  on: boolean;
  why: HelperWhy;
  minutesLeft: number;
}

export interface HintItem {
  itemId: string;
  label: string;
  hasKey: boolean;
  hintsLeft: number;
}

export interface HintOffer extends HelperOffer {
  hintsPerProblem: number;
  items: HintItem[];
}

export interface TutorStatus {
  hintTutor: HintOffer | null;
  writingCoach: HelperOffer | null;
  sessions: HelperSession[];
}

/** `tutor.status` for one assignment. A null helper renders nothing: it is off for this student,
 * isn't set up, or doesn't fit this work. */
export function useTutorStatus(assignmentId: string, enabled = true) {
  return useCommand<TutorStatus>('tutor.status', { assignmentId }, { retry: false, staleTime: 30_000, enabled });
}

/** `tutor.ask`, then `tutor.status` again. The latest session comes back from the ask itself. The
 * hint tutor needs the problem (`itemId`) and a message; the writing coach takes neither problem
 * nor a required message (it reads the last saved draft). */
export function useTutorAsk(assignmentId: string) {
  const qc = useQueryClient();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [latest, setLatest] = useState<HelperSession | null>(null);
  const refresh = () => qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('tutor.') });
  const ask = async (feature: HelperFeature, message: string, itemId?: string): Promise<boolean> => {
    setPending(true);
    setError(null);
    try {
      const s = await call<HelperSession>('tutor.ask', { assignmentId, feature, itemId, message });
      setLatest(s);
      await refresh();
      return true;
    } catch (err) {
      setError((err as ApiError).message);
      return false;
    } finally {
      setPending(false);
    }
  };
  const end = async (sessionId: string) => {
    try {
      const s = await call<HelperSession>('tutor.end', { sessionId });
      setLatest(s);
      await refresh();
    } catch (err) {
      setError((err as ApiError).message);
    }
  };
  return { ask, end, pending, error, latest, clearError: () => setError(null) };
}
