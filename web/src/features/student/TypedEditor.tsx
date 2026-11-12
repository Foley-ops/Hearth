import { useEffect, useRef, useState } from 'react';
import { call, upload, type ApiError } from '../../api/call';
import { useToast } from '../../components';
import { t } from '../../i18n';

const ALLOWED = new Set(['B', 'STRONG', 'I', 'EM', 'OL', 'UL', 'LI', 'P', 'BR', 'DIV', 'SPAN']);

/** Keep only simple formatting tags; drop scripts, styles, attributes and everything else. */
export function sanitize(html: string): string {
  const doc = new DOMParser().parseFromString(`<div>${html}</div>`, 'text/html');
  const root = doc.body.firstElementChild as HTMLElement;
  const walk = (el: Element) => {
    for (const child of Array.from(el.children)) {
      if (child.tagName === 'SCRIPT' || child.tagName === 'STYLE' || child.tagName === 'IFRAME') {
        child.remove();
        continue;
      }
      walk(child);
      if (!ALLOWED.has(child.tagName)) {
        child.replaceWith(...Array.from(child.childNodes));
        continue;
      }
      for (const a of Array.from(child.attributes)) child.removeAttribute(a.name);
    }
  };
  walk(root);
  return root.innerHTML;
}

export function wordCount(html: string): number {
  const text = html.replace(/<[^>]+>/g, ' ').replace(/&nbsp;/g, ' ');
  return text.split(/\s+/).filter(Boolean).length;
}

function exec(cmd: string) {
  if (typeof document.execCommand === 'function') document.execCommand(cmd);
}

/** Rich-text editor for typed work: bold, italic, numbered list; autosaves. */
export function TypedEditor({
  submissionId,
  initial,
  disabled,
}: {
  submissionId: string;
  initial: string;
  disabled?: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const toast = useToast();
  const [words, setWords] = useState(wordCount(initial));
  const [state, setState] = useState<'idle' | 'dirty' | 'saving' | 'saved'>('idle');
  const lastSaved = useRef(initial);
  useEffect(() => {
    if (ref.current) ref.current.innerHTML = sanitize(initial);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [submissionId]);
  const save = async () => {
    const html = sanitize(ref.current?.innerHTML ?? '');
    if (html === lastSaved.current) return;
    setState('saving');
    try {
      await call('submission.saveDraft', { id: submissionId, textBody: html });
      lastSaved.current = html;
      setState('saved');
    } catch (err) {
      setState('dirty');
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  useEffect(() => {
    if (state !== 'dirty') return;
    const h = setTimeout(() => void save(), 3000);
    return () => clearTimeout(h);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state, words]);
  return (
    <div className="typed-editor">
      <div role="toolbar" aria-label={t('typed.formatting')} className="row">
        <button
          type="button"
          className="btn btn-small"
          aria-label={t('typed.bold')}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => exec('bold')}
          disabled={disabled}
        >
          <b>B</b>
        </button>
        <button
          type="button"
          className="btn btn-small"
          aria-label={t('typed.italic')}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => exec('italic')}
          disabled={disabled}
        >
          <i>I</i>
        </button>
        <button
          type="button"
          className="btn btn-small"
          aria-label={t('typed.numbered')}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => exec('insertOrderedList')}
          disabled={disabled}
        >
          1.
        </button>
        <label className="btn btn-small">
          {t('typed.attach')}
          <input
            className="visually-hidden"
            type="file"
            disabled={disabled}
            onChange={async (e) => {
              const f = e.target.files?.[0];
              if (f)
                await upload('submission', submissionId, f, f.name).catch((err: ApiError) =>
                  toast.show(err.message, { tone: 'error' }),
                );
            }}
          />
        </label>
      </div>
      <span id="typed-label" className="field-label">
        {t('student.typedLabel')}
      </span>
      <div
        ref={ref}
        className="editor-area"
        role="textbox"
        aria-multiline="true"
        aria-labelledby="typed-label"
        contentEditable={!disabled}
        suppressContentEditableWarning
        tabIndex={0}
        onInput={() => {
          setWords(wordCount(sanitize(ref.current?.innerHTML ?? '')));
          setState('dirty');
        }}
        onBlur={() => void save()}
      />
      <div className="row small muted">
        <span>{t('typed.words', { n: words })}</span>
        <span role="status">
          {state === 'saving' ? t('typed.saving') : state === 'saved' ? t('typed.savedNow') : ''}
        </span>
      </div>
    </div>
  );
}
