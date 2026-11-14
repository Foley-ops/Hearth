/**
 * Translating a guardian page in place (S355, ADR-155). Only the values of text nodes change, never
 * the DOM's structure, so React keeps working; the originals are kept so "Show original" puts back
 * exactly what was there.
 *
 * Never collected, and never written into: student work (`[data-student-work]`), sensitive notes
 * (`[data-sensitive]`), the community and the banner (`[data-no-translate]`), anything typed into
 * (inputs, text areas, selects, editable text), code, pictures and hidden things. The server drops
 * notes and student text again before anything is sent.
 */

/** What is never translated. */
export const SKIP =
  '[data-no-translate],[data-student-work],[data-sensitive],input,textarea,select,option,[contenteditable],code,pre,script,style,svg,[aria-hidden="true"]';
/** The server's limits for one call (`a11y.translate`). */
export const MAX_SEGMENTS = 60;
export const MAX_CHARS = 3000;
export const MAX_SEGMENT = 600;

/** Whether this text node may be translated: it is under no excluded element. */
export function translatable(node: Node): boolean {
  const el = node.nodeType === Node.TEXT_NODE ? node.parentElement : (node as Element);
  return !!el && !el.closest(SKIP);
}

/** Text worth translating: two or more characters with a letter, short enough for one segment. */
function worth(text: string): boolean {
  return text.length >= 2 && text.length <= MAX_SEGMENT && /\p{L}/u.test(text);
}

function textNodes(root: Node): Text[] {
  const out: Text[] = [];
  if (root.nodeType === Node.TEXT_NODE) return [root as Text];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode(); n; n = walker.nextNode()) out.push(n as Text);
  return out;
}

/** The page's text to translate: each text node's trimmed text, once, in reading order. */
export function collectSegments(root: Node): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const n of textNodes(root)) {
    if (!translatable(n)) continue;
    const text = (originalOf(root, n) ?? n.nodeValue ?? '').trim();
    if (!worth(text) || seen.has(text)) continue;
    seen.add(text);
    out.push(text);
  }
  return out;
}

/** Split segments into calls the server takes: at most 60 segments and 3,000 characters each. */
export function batches(segments: string[], maxCount = MAX_SEGMENTS, maxChars = MAX_CHARS): string[][] {
  const out: string[][] = [];
  let cur: string[] = [];
  let chars = 0;
  for (const s of segments) {
    if (cur.length > 0 && (cur.length >= maxCount || chars + s.length > maxChars)) {
      out.push(cur);
      cur = [];
      chars = 0;
    }
    cur.push(s);
    chars += s.length;
  }
  if (cur.length > 0) out.push(cur);
  return out;
}

interface Shown {
  original: string;
  shown: string;
}

/** Per root: every text node changed, with its original and what it shows now. */
const applied = new WeakMap<Node, Map<Text, Shown>>();

function state(root: Node): Map<Text, Shown> {
  let m = applied.get(root);
  if (!m) {
    m = new Map();
    applied.set(root, m);
  }
  return m;
}

function originalOf(root: Node, n: Text): string | undefined {
  const s = applied.get(root)?.get(n);
  return s && n.nodeValue === s.shown ? s.original : undefined;
}

/** Show `node`'s translation, keeping its spaces; false when there is none. */
function show(root: Node, node: Text, map: Map<string, string>): boolean {
  if (!translatable(node)) return false;
  const st = state(root);
  const prev = st.get(node);
  // React may have changed the text since: what it shows now is the new original.
  const original = prev && node.nodeValue === prev.shown ? prev.original : (node.nodeValue ?? '');
  const key = original.trim();
  const tr = map.get(key);
  if (tr === undefined) {
    if (prev) st.delete(node);
    return false;
  }
  const shown = original.replace(key, tr);
  st.set(node, { original, shown });
  if (node.nodeValue !== shown) node.nodeValue = shown;
  return true;
}

/** Put the translations of `map` (original → translation) into `root`'s text. */
export function applyTranslations(root: Node, map: Map<string, string>): number {
  let n = 0;
  for (const node of textNodes(root)) if (show(root, node, map)) n++;
  return n;
}

/** Put back exactly the original text everywhere in `root`. */
export function restore(root: Node) {
  const st = applied.get(root);
  if (!st) return;
  for (const [node, s] of st) {
    if (node.nodeValue === s.shown) node.nodeValue = s.original;
  }
  st.clear();
}

/** Whether `root` shows any translation now. */
export function isTranslated(root: Node): boolean {
  return (applied.get(root)?.size ?? 0) > 0;
}

/**
 * Keep a translated page translated as it changes: new or changed text that was translated before
 * gets its translation again (no new call), and other new text is reported (`onNew` with the
 * strings not yet translated) so the person can choose "Translate new text".
 */
export function watch(root: Node, map: Map<string, string>, onNew: (pending: string[]) => void): () => void {
  const pending = new Set<string>();
  const handle = (nodes: Text[]) => {
    let changed = false;
    for (const node of nodes) {
      if (!node.isConnected || !translatable(node)) continue;
      const s = state(root).get(node);
      if (s && node.nodeValue === s.shown) continue;
      if (show(root, node, map)) continue;
      const text = (node.nodeValue ?? '').trim();
      if (worth(text) && !pending.has(text)) {
        pending.add(text);
        changed = true;
      }
    }
    if (changed) onNew([...pending].filter((p) => !map.has(p)));
  };
  const observer = new MutationObserver((records) => {
    const nodes: Text[] = [];
    for (const r of records) {
      if (r.type === 'characterData' && r.target.nodeType === Node.TEXT_NODE) nodes.push(r.target as Text);
      r.addedNodes.forEach((a) => nodes.push(...textNodes(a)));
    }
    handle(nodes);
  });
  observer.observe(root, { subtree: true, childList: true, characterData: true });
  return () => observer.disconnect();
}
