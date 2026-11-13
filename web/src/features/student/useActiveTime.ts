import { useEffect } from 'react';
import { call } from '../../api/call';

/** How often the portal tells Hearth the student is working (PROGRESS_ANALYTICS §2). */
export const BEAT_MS = 30_000;
/** Beats stop when nothing was typed, clicked, touched or scrolled for this long. */
export const IDLE_MS = 120_000;

const INPUT = ['keydown', 'pointerdown', 'input', 'scroll', 'wheel', 'touchstart'] as const;

/**
 * While `assignmentId` is on screen and the student did something in the last two minutes, send a
 * heartbeat every 30 seconds. Hearth adds up about how long the student actively worked; a hidden
 * tab or an idle student adds nothing.
 */
export function useActiveTime(assignmentId: string | undefined) {
  useEffect(() => {
    if (!assignmentId) return;
    let lastInput = Number.NEGATIVE_INFINITY;
    const mark = () => {
      lastInput = Date.now();
    };
    for (const e of INPUT) window.addEventListener(e, mark, { capture: true, passive: true });
    const timer = window.setInterval(() => {
      if (document.visibilityState !== 'visible') return;
      if (Date.now() - lastInput > IDLE_MS) return;
      call('work.heartbeat', { assignmentId }).catch(() => undefined);
    }, BEAT_MS);
    return () => {
      window.clearInterval(timer);
      for (const e of INPUT) window.removeEventListener(e, mark, { capture: true });
    };
  }, [assignmentId]);
}
