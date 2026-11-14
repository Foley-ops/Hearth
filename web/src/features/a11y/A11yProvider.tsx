import { useQueryClient } from '@tanstack/react-query';
import { createContext, useCallback, useContext, useEffect, useMemo, type ReactNode } from 'react';
import { call } from '../../api/call';
import { useCommand } from '../../api/hooks';
import { useSession } from '../../app/session';

/** One person's accessibility preferences (`hearth_core::a11y::Prefs`, S355). */
export interface A11yPrefs {
  display: 'standard' | 'easier';
  /** Show a Read aloud (guardian sidebar) or Hear it (student portal) button. */
  showReadAloud: boolean;
  /** Adults: a microphone on text boxes. */
  voiceTyping: boolean;
  /** Adults: the language guardian pages are translated into. */
  translateTo: string | null;
}

export interface Language {
  code: string;
  /** Its own name ("Español"). */
  name: string;
  rtl: boolean;
}

/** `a11y.get`. Students get only `prefs` and `voice`. */
export interface A11yInfo {
  prefs: A11yPrefs;
  voice: 'kokoro' | 'device';
  languages?: Language[];
  translate?: { available: boolean };
  voiceTyping?: { featureOn: boolean; speechReady: boolean; available: boolean; on: boolean };
}

export const STANDARD: A11yPrefs = { display: 'standard', showReadAloud: false, voiceTyping: false, translateTo: null };

interface A11yCtx {
  info: A11yInfo | null;
  prefs: A11yPrefs;
  /** Change this person's own preferences (`a11y.set`). */
  set(patch: Partial<A11yPrefs>): Promise<void>;
}

const Ctx = createContext<A11yCtx>({ info: null, prefs: STANDARD, set: async () => undefined });

/** The current person's preferences; standard ones outside the provider or when signed out. */
export function useA11y(): A11yCtx {
  return useContext(Ctx);
}

/** Show the page the way this person reads best: `data-display` on `<html>` drives the easier
 * display (`styles/a11y.css`). */
export function applyDisplay(display: A11yPrefs['display']) {
  document.documentElement.dataset.display = display;
}

/**
 * Loads `a11y.get` once someone is signed in and applies their display to the whole page (S355,
 * ADR-155). Mounted by the guardian and student shells, so every signed-in page has it; signed out
 * the page is standard.
 */
export function A11yProvider({ children }: { children: ReactNode }) {
  const session = useSession();
  const signedIn = !!session.data?.signedIn;
  const qc = useQueryClient();
  const q = useCommand<A11yInfo>('a11y.get', {}, { enabled: signedIn, staleTime: 60_000, retry: false });
  const info = signedIn ? (q.data ?? null) : null;
  const prefs = info?.prefs ?? STANDARD;

  useEffect(() => {
    applyDisplay(prefs.display);
  }, [prefs.display]);
  useEffect(() => () => applyDisplay('standard'), []);

  const set = useCallback(
    async (patch: Partial<A11yPrefs>) => {
      const r = await call<{ prefs: A11yPrefs }>('a11y.set', patch);
      qc.setQueryData<A11yInfo>(['a11y.get', {}], (old) => (old ? { ...old, prefs: r.prefs } : old));
      await qc.invalidateQueries({ queryKey: ['a11y.get'] });
    },
    [qc],
  );
  const value = useMemo(() => ({ info, prefs, set }), [info, prefs, set]);
  return <Ctx.Provider value={value}>{children}</Ctx.Provider>;
}
