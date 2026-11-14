/** What "Hear it" reads on a page (S352): the visible text, in reading order. */

/** Never read: code, pictures, hidden things and anything marked `data-no-read`. */
const SKIP = 'script,style,svg,template,noscript,[hidden],[aria-hidden="true"],[data-no-read]';
/** Elements that end a sentence when read. */
const BLOCK = new Set([
  'P',
  'DIV',
  'LI',
  'H1',
  'H2',
  'H3',
  'H4',
  'H5',
  'H6',
  'SECTION',
  'ARTICLE',
  'HEADER',
  'FOOTER',
  'MAIN',
  'TR',
  'TD',
  'TH',
  'TABLE',
  'UL',
  'OL',
  'LABEL',
  'BUTTON',
  'FIGCAPTION',
  'BLOCKQUOTE',
  'DT',
  'DD',
  'LEGEND',
  'FIELDSET',
]);
const TEXT_INPUTS = new Set(['text', 'number', 'search', '']);

/** An input's label: its `<label>`, else `aria-label`, else the element it is labelled by. */
function labelOf(el: HTMLElement): string {
  const own = (el as HTMLInputElement).labels?.[0]?.textContent?.trim();
  if (own) return own;
  const aria = el.getAttribute('aria-label')?.trim();
  if (aria) return aria;
  const by = el.getAttribute('aria-labelledby');
  if (by)
    return by
      .split(/\s+/)
      .map((id) => el.ownerDocument.getElementById(id)?.textContent?.trim() ?? '')
      .filter(Boolean)
      .join(' ');
  return '';
}

function said(label: string, value: string): string {
  const v = value.replace(/\s+/g, ' ').trim();
  if (!v) return '';
  return label ? `${label}: ${v}` : v;
}

/**
 * The text of `root` as it should be read aloud: hidden things, pictures and `[data-no-read]`
 * skipped; an icon-only button by its `aria-label`; the student's own fields as "label: value"
 * (children like to hear their own writing); each block its own sentence; spaces collapsed.
 */
export function readableText(root: Element): string {
  const lines: string[] = [];
  let cur = '';
  const flush = () => {
    const s = cur.replace(/\s+/g, ' ').trim();
    if (s) lines.push(/[.!?:…]$/.test(s) ? s : `${s}.`);
    cur = '';
  };
  const walk = (n: Node) => {
    if (n.nodeType === Node.TEXT_NODE) {
      cur += n.textContent ?? '';
      return;
    }
    if (n.nodeType !== Node.ELEMENT_NODE) return;
    const el = n as HTMLElement;
    if (el.matches(SKIP)) return;
    // A field's own label is read with its value.
    if (el instanceof HTMLLabelElement) {
      const c = el.control;
      if (c instanceof HTMLTextAreaElement || (c instanceof HTMLInputElement && TEXT_INPUTS.has(c.type))) return;
    }
    if (el instanceof HTMLInputElement) {
      if (TEXT_INPUTS.has(el.type)) {
        flush();
        cur = said(labelOf(el), el.value);
        flush();
      }
      return;
    }
    if (el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement) {
      flush();
      cur = said(labelOf(el), el instanceof HTMLSelectElement ? (el.selectedOptions[0]?.textContent ?? '') : el.value);
      flush();
      return;
    }
    if (el.getAttribute('contenteditable') === 'true' || el.getAttribute('contenteditable') === '') {
      flush();
      cur = said(labelOf(el), el.innerText ?? el.textContent ?? '');
      flush();
      return;
    }
    const block = BLOCK.has(el.tagName);
    if (block) flush();
    if (el.tagName === 'BUTTON' && !el.textContent?.trim()) cur += el.getAttribute('aria-label') ?? '';
    else el.childNodes.forEach(walk);
    if (block) flush();
  };
  walk(root);
  flush();
  return lines.join(' ');
}

/** The text the person selected, or null. */
export function selectionText(): string | null {
  const s = typeof window.getSelection === 'function' ? window.getSelection()?.toString() : '';
  const v = (s ?? '').replace(/\s+/g, ' ').trim();
  return v ? v : null;
}
