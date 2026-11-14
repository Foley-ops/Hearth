import { createContext, useCallback, useContext, useEffect, useState } from 'react';
import { useLocation } from 'react-router';
import { Pill } from '../../../components';
import { ReadAloudButton } from '../../../components/ReadAloudButton';
import { t } from '../../../i18n';
import { readableText, selectionText } from '../../../lib/readable';
import { useA11y } from '../../a11y/A11yProvider';
import { useStudent } from '../StudentShell';
import { cleanWord, useHelpers } from './useHelpers';
import { WordCard, inOwnWork, sentenceFor, useWordAsk, useWordTaps } from './WordHelp';
import './helpers.css';

/** A page can turn "Hear it" off while it shows (a reading or ELA check: its questions would be
 * read to the student). */
export const HearOffCtx = createContext<(off: boolean) => void>(() => undefined);

/** Turn "Hear it" off while this page shows, when `off`. */
export function useHearOff(off: boolean) {
  const set = useContext(HearOffCtx);
  useEffect(() => {
    set(off);
    return () => set(false);
  }, [off, set]);
}

const main = () => document.querySelector('.portal-main');

/** A selection on the page (not inside the helper bar), kept when a button takes the focus. */
interface Picked {
  text: string;
  from: 'page' | 'ownWork';
  sentence?: string;
}

function picked(): Picked | null {
  const s = typeof window.getSelection === 'function' ? window.getSelection() : null;
  const text = selectionText();
  const node = s?.anchorNode ?? null;
  if (!text || !node || !main()?.contains(node)) return null;
  const own = inOwnWork(node);
  return { text, from: own ? 'ownWork' : 'page', sentence: own ? undefined : sentenceFor(node, text) };
}

/**
 * The helper row under the portal bar (S352, ADR-152), desktop and tablet, its own wrapping row so
 * nothing overflows at 820 px:
 * - **Hear it** when the student's Read-aloud switch is on, or her "Show the Hear it button"
 *   preference (S355; the device's own voice, no AI): the selection, else the page. It stays
 *   on assessment pages, except reading and ELA checks.
 * - **Word help** when it is on (never on an assessment): with a selection, what that word means
 *   (desktop: "What does “x” mean?"); without one, word mode (`aria-pressed`): tap a word.
 * With every helper off the row isn't shown and only `helper.status` is asked.
 */
export function HelperBar({ hearOff = false }: { hearOff?: boolean }) {
  const { me } = useStudent();
  const loc = useLocation();
  const assessment = loc.pathname.startsWith('/student/assessments');
  const assignmentId = /^\/student\/work\/([^/?#]+)/.exec(loc.pathname)?.[1];
  const helpers = useHelpers(undefined, me.role === 'student');
  const word = helpers.entry('word_help');
  // Hear it: the Read-aloud switch, or the student's own "Show the Hear it button" (S355).
  const { prefs } = useA11y();
  const hear = (!!word || prefs.showReadAloud) && !(assessment && hearOff);
  const wordOn = !!word?.on && !assessment;
  const asker = useWordAsk(assignmentId);
  const [mode, setMode] = useState(false);
  const [sel, setSel] = useState<Picked | null>(null);

  useEffect(() => {
    if (!wordOn) return;
    const on = () => setSel(picked());
    document.addEventListener('selectionchange', on);
    document.addEventListener('mouseup', on);
    return () => {
      document.removeEventListener('selectionchange', on);
      document.removeEventListener('mouseup', on);
    };
  }, [wordOn]);
  useEffect(() => {
    if (!wordOn) setMode(false);
  }, [wordOn]);
  const root = useCallback(() => main(), []);
  useWordTaps(mode && wordOn, root, (w, node) => {
    const own = inOwnWork(node);
    void asker.ask(w, own ? 'ownWork' : 'page', own ? undefined : sentenceFor(node, w));
  });

  if (!hear && !wordOn) return null;
  const askSelection = () => sel && void asker.ask(sel.text, sel.from, sel.sentence);
  return (
    <>
      <div className="portal-helpers" role="toolbar" aria-label={t('helper.toolbar')} data-no-read>
        {hear && (
          <ReadAloudButton
            className="btn helper-btn"
            ariaLabel={t('young.hear')}
            text={() => selectionText() ?? readableText(main() ?? document.body)}
          />
        )}
        {wordOn && (
          <>
            <Pill tone="primary">{t('helper.label')}</Pill>
            <button
              type="button"
              className="btn helper-btn"
              aria-pressed={mode}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => (sel ? askSelection() : setMode((m) => !m))}
            >
              {t('helper.wordHelp')}
            </button>
            {sel && cleanWord(sel.text) && (
              <button
                type="button"
                className="btn helper-btn"
                onMouseDown={(e) => e.preventDefault()}
                onClick={askSelection}
              >
                {t('helper.wordAsk', { word: sel.text })}
              </button>
            )}
            {mode && (
              <span className="small muted" role="status">
                {t('helper.wordModeOn')}
              </span>
            )}
          </>
        )}
      </div>
      {wordOn && (
        <div className="portal-word">
          <WordCard
            result={asker.result}
            error={asker.error}
            pending={asker.pending}
            onClose={() => {
              asker.clear();
              setMode(false);
            }}
          />
        </div>
      )}
    </>
  );
}
