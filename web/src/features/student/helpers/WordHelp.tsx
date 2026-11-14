import { useEffect, useId, useRef, useState } from 'react';
import { call, type ApiError } from '../../../api/call';
import { Button, Pill } from '../../../components';
import { ReadAloudButton } from '../../../components/ReadAloudButton';
import { t } from '../../../i18n';
import { cleanWord, type WordHelpResult } from './useHelpers';

type Caret = { offsetNode: Node; offset: number };
type CaretDoc = Document & {
  caretRangeFromPoint?: (x: number, y: number) => Range | null;
  caretPositionFromPoint?: (x: number, y: number) => Caret | null;
};

const LETTER = /[\p{L}'’-]/u;

/** The word under a point on the page, without changing the page: the caret position there
 * (`caretRangeFromPoint`, or `caretPositionFromPoint` in Firefox), widened to letters,
 * apostrophes and hyphens. */
export function wordAt(x: number, y: number): { word: string; node: Node } | null {
  const d = document as CaretDoc;
  let node: Node | null = null;
  let offset = 0;
  if (typeof d.caretRangeFromPoint === 'function') {
    const r = d.caretRangeFromPoint(x, y);
    if (r) [node, offset] = [r.startContainer, r.startOffset];
  } else if (typeof d.caretPositionFromPoint === 'function') {
    const p = d.caretPositionFromPoint(x, y);
    if (p) [node, offset] = [p.offsetNode, p.offset];
  }
  if (!node || node.nodeType !== Node.TEXT_NODE) return null;
  const text = node.textContent ?? '';
  let a = Math.min(offset, text.length);
  let b = a;
  while (a > 0 && LETTER.test(text[a - 1])) a--;
  while (b < text.length && LETTER.test(text[b])) b++;
  const word = text.slice(a, b).replace(/^['’-]+|['’-]+$/g, '');
  return word ? { word, node } : null;
}

/** Inside the student's own writing (an input, a text box or the typed editor)? */
export function inOwnWork(node: Node | null): boolean {
  const el = node instanceof Element ? node : node?.parentElement;
  return !!el?.closest('input, textarea, [contenteditable="true"], [contenteditable=""]');
}

/** The sentence a word came from on the page: its block's text, cut to the sentence holding the
 * word, at most 200 characters. The server sends it only if it finds it in what the guardian wrote. */
export function sentenceFor(node: Node | null, word: string): string | undefined {
  const el = node instanceof Element ? node : node?.parentElement;
  const block = el?.closest('p, li, h1, h2, h3, h4, td, th, label, legend, .step-btn, button, div');
  const text = (block?.textContent ?? '').replace(/\s+/g, ' ').trim();
  if (!text) return undefined;
  // No lookbehind: older iPads can't parse it (see `chunks` in lib/speech/readAloud.ts).
  const sentences = text.replace(/([.!?]) /g, '$1\n').split('\n');
  const hit = sentences.find((s) => s.toLowerCase().includes(word.toLowerCase())) ?? text;
  return hit.length <= 200 ? hit : undefined;
}

/** Ask word help about a word (or say why it can't be asked). */
export function useWordAsk(assignmentId?: string) {
  const [pending, setPending] = useState(false);
  const [result, setResult] = useState<WordHelpResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const ask = async (raw: string, from: 'page' | 'ownWork', sentence?: string) => {
    const word = cleanWord(raw);
    setResult(null);
    if (!word) {
      setError(t('helper.wordPick'));
      return;
    }
    setError(null);
    setPending(true);
    try {
      const payload: Record<string, unknown> = { word, from };
      if (from === 'page' && sentence) payload.sentence = sentence;
      if (assignmentId) payload.assignmentId = assignmentId;
      setResult(await call<WordHelpResult>('helper.wordHelp', payload));
    } catch (err) {
      setError((err as ApiError).message);
    } finally {
      setPending(false);
    }
  };
  const clear = () => {
    setResult(null);
    setError(null);
  };
  return { ask, pending, result, error, clear };
}

/** While `active`, a tap on a word inside `root` asks about it (the tap does nothing else). */
export function useWordTaps(active: boolean, root: () => Element | null, onWord: (word: string, node: Node) => void) {
  const latest = useRef(onWord);
  useEffect(() => {
    latest.current = onWord;
  });
  useEffect(() => {
    if (!active) return;
    const tap = (e: MouseEvent) => {
      const r = root();
      if (!r || !(e.target instanceof Node) || !r.contains(e.target)) return;
      const hit = wordAt(e.clientX, e.clientY);
      if (!hit) return;
      e.preventDefault();
      e.stopPropagation();
      latest.current(hit.word, hit.node);
    };
    document.addEventListener('click', tap, true);
    return () => document.removeEventListener('click', tap, true);
  }, [active, root]);
}

/** What word help said, under the "AI helper" label: the meaning, an example, "Hear it" and
 * "This looks wrong". */
export function WordCard({
  result,
  error,
  pending,
  onClose,
  className,
}: {
  result: WordHelpResult | null;
  error: string | null;
  pending: boolean;
  onClose(): void;
  className?: string;
}) {
  const titleId = useId();
  const [flagged, setFlagged] = useState(false);
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    setFlagged(false);
    panel.current?.scrollIntoView?.({ block: 'nearest' });
  }, [result?.sessionId, result?.turn]);
  if (!result && !error && !pending) return null;
  const flag = async () => {
    if (!result) return;
    try {
      await call('helper.flag', { sessionId: result.sessionId, turn: result.turn });
      setFlagged(true);
    } catch {
      setFlagged(false);
    }
  };
  return (
    <section
      className={['card', 'helper-panel', 'word-card', className].filter(Boolean).join(' ')}
      aria-labelledby={titleId}
      ref={panel}
    >
      <div className="card-head">
        <div className="helper-title">
          <Pill tone="primary">{t('helper.label')}</Pill>
          <h2 id={titleId}>{result ? t('helper.wordTitle', { word: result.word }) : t('helper.wordHelp')}</h2>
        </div>
        <Button onClick={onClose}>{t('helper.close')}</Button>
      </div>
      {result?.meaning ? (
        <>
          <p className="word-meaning">{result.meaning}</p>
          {result.example && <p className="muted">{t('helper.example', { sentence: result.example })}</p>}
        </>
      ) : (
        result?.message && <p>{result.message}</p>
      )}
      <div className="row wrap">
        {result?.meaning && (
          <ReadAloudButton
            className="btn helper-btn"
            text={() => [result.meaning, result.example].filter(Boolean).join(' ')}
            ariaLabel={t('helper.hearWord', { word: result.word })}
          />
        )}
        {result && (
          <Button className="helper-btn" onClick={() => void flag()} disabled={flagged}>
            {t('helper.looksWrong')}
          </Button>
        )}
      </div>
      <p className="small muted" role="status">
        {pending ? t('helper.thinking') : (error ?? (flagged ? t('helper.flagged') : t('helper.mayBeWrong')))}
      </p>
    </section>
  );
}
