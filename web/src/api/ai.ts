import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { call, type ApiError } from './call';
import { useCommand } from './hooks';

export interface AiFeatureOn {
  key: string;
  label: string;
  /** A feature that listens (S348): whether speech-to-text can hear a recording now. */
  listen?: boolean;
}

export interface AiFeaturesResult {
  features: AiFeatureOn[];
  /** Whether this person has the drafts inbox (guardians). */
  inbox: boolean;
}

/** Which AI features this person may run right now (shipped, on, a model set up). Students and a
 * household without AI get none, so every AI entry point stays hidden. */
export function useAiFeatures() {
  const q = useCommand<AiFeaturesResult>('ai.features', {}, { staleTime: 60_000, retry: false });
  const list = q.data?.features ?? [];
  const on = new Set(list.map((f) => f.key));
  const hears = new Set(list.filter((f) => f.listen).map((f) => f.key));
  return {
    isOn: (key: string) => on.has(key),
    /** On, and speech-to-text is ready to hear a recording for it. */
    listens: (key: string) => hears.has(key),
    inbox: q.data?.inbox ?? false,
    loading: q.isPending,
  };
}

/** What a finished run gives a guardian (anyone else gets only a count). */
export interface AiRunResult {
  draftIds?: string[];
  summary?: string;
  count?: number;
  status: 'pending';
}

export interface AiRunState {
  status: 'idle' | 'running' | 'done' | 'error';
  result?: AiRunResult;
  error?: string;
}

interface Poll {
  seq: number;
  done: boolean;
  result: AiRunResult | null;
  error: { message?: string } | null;
}

/** Start a feature run and follow it: `ai.run`, then `ai.run.poll` (long-poll, 2 s) until done.
 * Leaving the page stops following but never cancels: the drafts are still stored. Only Stop
 * cancels. */
export function useAiRun(onDone?: (r: AiRunResult) => void) {
  const qc = useQueryClient();
  const [state, setState] = useState<AiRunState>({ status: 'idle' });
  const [runId, setRunId] = useState<string | null>(null);
  const done = useRef(onDone);
  useEffect(() => {
    done.current = onDone;
  });

  useEffect(() => {
    if (!runId) return;
    let live = true;
    let after = 0;
    const loop = async () => {
      while (live) {
        let s: Poll;
        try {
          s = await call<Poll>('ai.run.poll', { runId, after, waitMs: 2000 });
        } catch (e) {
          if (live) setState({ status: 'error', error: (e as ApiError).message });
          return;
        }
        if (!live) return;
        after = s.seq;
        if (s.done) {
          if (s.error) {
            setState({ status: 'error', error: s.error.message ?? '' });
          } else {
            const result = s.result ?? { status: 'pending' as const };
            await qc.invalidateQueries({
              predicate: (q) => typeof q.queryKey[0] === 'string' && (q.queryKey[0] as string).startsWith('draft.'),
            });
            if (!live) return;
            setState({ status: 'done', result });
            done.current?.(result);
          }
          return;
        }
      }
    };
    void loop();
    return () => {
      live = false;
    };
  }, [runId, qc]);

  // Which start is current: Stop pressed before `ai.run` answers cancels that run as soon as its
  // id arrives, and a later start never picks up an earlier one's answer.
  const attempt = useRef(0);

  /** `input` may be a function that builds it (a recording converted first, S348): what it throws
   * is shown as the error, and no run starts. */
  const start = (feature: string, input: unknown | (() => Promise<unknown>)) => {
    const mine = ++attempt.current;
    setState({ status: 'running' });
    setRunId(null);
    const launch = (i: unknown) =>
      call<{ runId: string }>('ai.run', { feature, input: i }).then(
        (r) => {
          if (attempt.current === mine) setRunId(r.runId);
          else call('ai.run.cancel', { runId: r.runId }).catch(() => undefined);
        },
        (e) => {
          if (attempt.current === mine) setState({ status: 'error', error: (e as ApiError).message });
        },
      );
    if (typeof input !== 'function') {
      void launch(input);
      return;
    }
    (input as () => Promise<unknown>)().then(
      (i) => {
        if (attempt.current === mine) void launch(i);
      },
      (e: unknown) => {
        if (attempt.current === mine) setState({ status: 'error', error: (e as Error).message });
      },
    );
  };

  const cancel = () => {
    attempt.current++;
    const id = runId;
    setRunId(null);
    setState({ status: 'idle' });
    if (id) call('ai.run.cancel', { runId: id }).catch(() => undefined);
  };

  return { start, cancel, state };
}

/** The longest text the check reads (the server's `sensitive::MAX_CHARS`). */
const SENSITIVE_MAX = 4000;
/** Shorter than this is never checked. */
const SENSITIVE_MIN = 3;

/** Data classes ('D2' grades or behavior, 'D3' health or learning details) that what an adult is
 * typing for an AI feature looks like it holds (ADR-179): `ai.sensitiveCheck` on this Hearth, a
 * moment after typing stops. Warn-only: it changes nothing about the request. The words go only
 * to that check, never into the query cache; a failed check (a student, an older server) shows
 * no warning. */
export function useSensitiveCheck(text: string, delayMs = 400): string[] {
  const words = text.trim().slice(0, SENSITIVE_MAX);
  const short = words.length < SENSITIVE_MIN;
  // The last result, with the exact text it was for: it is shown only while it still describes
  // what is in the field (`sensitiveFor`), so a cleared or rewritten field never shows an old one.
  const [found, setFound] = useState<{ text: string; classes: string[] } | null>(null);
  useEffect(() => {
    if (short) return;
    let live = true;
    const timer = setTimeout(() => {
      call<{ classes?: unknown }>('ai.sensitiveCheck', { text: words }).then(
        (r) => {
          if (!live) return;
          const classes = Array.isArray(r?.classes) ? r.classes.filter((c): c is string => typeof c === 'string') : [];
          setFound({ text: words, classes });
        },
        () => {
          if (live) setFound({ text: words, classes: [] });
        },
      );
    }, delayMs);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [words, short, delayMs]);
  return short || !found ? [] : sensitiveFor(words, found);
}

/** A check's classes, if they still describe `words`: the exact text checked, or that text with
 * more typed after a whole word (so the warning does not flicker while typing on). Anything else
 * (a deletion, a cleared field, a word still being typed) shows nothing until its own check. */
export function sensitiveFor(words: string, found: { text: string; classes: string[] }): string[] {
  if (words === found.text) return found.classes;
  const extends_ = words.startsWith(found.text) && !/[\p{L}\p{N}'’]/u.test(words.charAt(found.text.length));
  return extends_ ? found.classes : [];
}
