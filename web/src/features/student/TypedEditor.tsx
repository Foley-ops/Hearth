import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from 'react';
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

/** Puts text into the typed work (at the caret, else at the end) and saves it. */
const InsertCtx = createContext<((text: string) => void) | null>(null);

/** For controls in the editor's `extra` slot (dictation's "Add it", S352). */
export function useEditorInsert() {
  return useContext(InsertCtx);
}

/** Rich-text editor for typed work: bold, italic, numbered list; autosaves. `extra` adds controls
 * under the toolbar that can put text into the work through `useEditorInsert`. */
export function TypedEditor({
  submissionId,
  initial,
  disabled,
  extra,
}: {
  submissionId: string;
  initial: string;
  disabled?: boolean;
  extra?: ReactNode;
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
  /** Put `text` at the caret when it is in the editor, else at the end, then save. */
  const insert = (text: string) => {
    const el = ref.current;
    if (!el || disabled || !text.trim()) return;
    const sel = typeof window.getSelection === 'function' ? window.getSelection() : null;
    const inside = !!sel?.anchorNode && el.contains(sel.anchorNode);
    const before = el.innerHTML;
    if (inside && typeof document.execCommand === 'function') document.execCommand('insertText', false, text);
    if (el.innerHTML === before) {
      const last = el.lastChild;
      const sep = (el.textContent ?? '').trim() && !/\s$/.test(el.textContent ?? '') ? ' ' : '';
      if (last && last.nodeType === Node.ELEMENT_NODE) (last as HTMLElement).append(sep + text);
      else el.append(sep + text);
    }
    setWords(wordCount(sanitize(el.innerHTML)));
    void save();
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
      {extra && <InsertCtx.Provider value={insert}>{extra}</InsertCtx.Provider>}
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
