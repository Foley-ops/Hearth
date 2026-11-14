import { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useLocation } from 'react-router';
import { call, type ApiError } from '../../api/call';
import { Button } from '../../components';
import { t } from '../../i18n';
import { useA11y } from './A11yProvider';
import { applyTranslations, batches, collectSegments, restore, watch } from './pageTranslate';

interface Answer {
  segments: { i: number; text: string; kept: boolean }[];
}

type Step =
  | { kind: 'idle' }
  | { kind: 'running'; done: number; total: number }
  | { kind: 'done'; kept: number }
  | { kind: 'error'; message: string };

const page = () => document.querySelector('main');

/**
 * "Translate" in the guardian sidebar (S355, ADR-155): translates the text of the page in view
 * into the language this adult chose, through `a11y.translate` (the guardian's model for it, local
 * unless they allowed cloud). The page shows "Translated by AI into …" with "Show original"; going
 * to another page puts the English back. Hidden unless translation can run and a language is
 * chosen; on community pages it says why they aren't translated. Never in the student portal.
 */
export function TranslateControl() {
  const { info, prefs } = useA11y();
  const loc = useLocation();
  const [step, setStep] = useState<Step>({ kind: 'idle' });
  const [pending, setPending] = useState<string[]>([]);
  const [banner, setBanner] = useState<HTMLElement | null>(null);
  const map = useRef(new Map<string, string>());
  const root = useRef<HTMLElement | null>(null);
  const stopWatch = useRef<(() => void) | null>(null);
  const cancelled = useRef(false);

  const language = info?.languages?.find((l) => l.code === prefs.translateTo);
  const community = loc.pathname === '/community' || loc.pathname.startsWith('/community/');

  const showOriginal = useCallback(() => {
    cancelled.current = true;
    stopWatch.current?.();
    stopWatch.current = null;
    const r = root.current;
    if (r) {
      restore(r);
      r.removeAttribute('lang');
      r.removeAttribute('dir');
    }
    root.current = null;
    setBanner((b) => {
      b?.remove();
      return null;
    });
    setPending([]);
    setStep({ kind: 'idle' });
  }, []);

  // Another page, or another language: the English comes back.
  useEffect(() => showOriginal, [loc.pathname, prefs.translateTo, showOriginal]);

  if (!info?.translate?.available || !language) return null;
  if (community) {
    return <p className="small muted a11y-note">{t('a11y.translateCommunity')}</p>;
  }

  /** Translate `segments` (those not yet translated), in calls the server takes. */
  const translate = async (segments: string[]): Promise<number> => {
    const todo = segments.filter((s) => !map.current.has(s));
    const parts = batches(todo);
    let kept = 0;
    setStep({ kind: 'running', done: 0, total: parts.length });
    for (let n = 0; n < parts.length; n++) {
      if (cancelled.current) return kept;
      const r = await call<Answer>('a11y.translate', { language: language.code, segments: parts[n] });
      for (const s of r.segments) {
        if (s.kept) kept++;
        else map.current.set(parts[n][s.i], s.text);
      }
      setStep({ kind: 'running', done: n + 1, total: parts.length });
    }
    return kept;
  };

  const start = async () => {
    const main = page();
    if (!main) return;
    cancelled.current = false;
    try {
      const kept = await translate(collectSegments(main));
      if (cancelled.current) return;
      root.current = main;
      applyTranslations(main, map.current);
      main.setAttribute('lang', language.code);
      main.setAttribute('dir', language.rtl ? 'rtl' : 'ltr');
      stopWatch.current?.();
      stopWatch.current = watch(main, map.current, setPending);
      const holder = document.createElement('div');
      holder.setAttribute('data-no-translate', '');
      holder.setAttribute('dir', 'ltr');
      holder.setAttribute('lang', 'en');
      main.prepend(holder);
      setBanner(holder);
      setStep({ kind: 'done', kept });
    } catch (err) {
      setStep({ kind: 'error', message: (err as ApiError).message ?? String(err) });
    }
  };

  const more = async () => {
    const main = root.current;
    if (!main) return;
    cancelled.current = false;
    try {
      const kept = await translate(pending);
      applyTranslations(main, map.current);
      setPending([]);
      setStep({ kind: 'done', kept });
    } catch (err) {
      setStep({ kind: 'error', message: (err as ApiError).message ?? String(err) });
    }
  };

  return (
    <div className="a11y-translate">
      {step.kind === 'running' ? (
        <div className="row wrap">
          <span className="small" role="status">
            {t('a11y.translating', { done: step.done, total: step.total })}
          </span>
          <Button size="small" onClick={showOriginal}>
            {t('a11y.stop')}
          </Button>
        </div>
      ) : (
        step.kind !== 'done' && (
          <Button size="small" onClick={() => void start()}>
            {t('a11y.translate')}
          </Button>
        )
      )}
      {step.kind === 'error' && (
        <p className="small error" role="alert">
          {t('a11y.translateFailed', { message: step.message })}
        </p>
      )}
      {banner &&
        step.kind !== 'idle' &&
        createPortal(
          <div className="a11y-banner" role="status">
            <span>{t('a11y.translated', { language: language.name })}</span>
            {step.kind === 'done' && step.kept > 0 && (
              <span className="small muted">{t('a11y.keptEnglish', { n: step.kept })}</span>
            )}
            <Button size="small" onClick={showOriginal}>
              {t('a11y.showOriginal')}
            </Button>
            {pending.length > 0 && step.kind === 'done' && (
              <Button size="small" onClick={() => void more()}>
                {t('a11y.translateNew')}
              </Button>
            )}
          </div>,
          banner,
        )}
    </div>
  );
}
