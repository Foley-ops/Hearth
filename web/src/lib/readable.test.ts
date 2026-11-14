import { afterEach, expect, test } from 'vitest';
import { readableText, selectionText } from './readable';

afterEach(() => {
  document.body.innerHTML = '';
  window.getSelection()?.removeAllRanges();
});

function html(s: string): HTMLElement {
  const el = document.createElement('main');
  el.innerHTML = s;
  document.body.append(el);
  return el;
}

test('reads blocks as sentences and skips what is hidden, pictures and data-no-read', () => {
  const el = html(`
    <h1>Section 4.3</h1>
    <p>Add the fractions</p>
    <p hidden>Secret note</p>
    <div aria-hidden="true">Decoration</div>
    <svg><text>Chart label</text></svg>
    <script>var x = 1;</script>
    <div data-no-read>Hear it Word help</div>
    <ul><li>First step</li><li>Second step!</li></ul>
    <button aria-label="Close the panel"><svg></svg></button>
  `);
  expect(readableText(el)).toBe('Section 4.3. Add the fractions. First step. Second step! Close the panel.');
});

test('reads her own fields as "label: value"', () => {
  const el = html(`
    <label for="a">Answer for 4.3.1</label><input id="a" value="7/12" />
    <input aria-label="Empty one" value="" />
    <textarea aria-label="Notes">I liked it</textarea>
    <span id="t">Your work</span><div contenteditable="true" aria-labelledby="t">The storm came.</div>
    <input type="checkbox" aria-label="Done" checked />
  `);
  (el.querySelector('textarea') as HTMLTextAreaElement).value = 'I liked it';
  expect(readableText(el)).toBe('Answer for 4.3.1: 7/12. Notes: I liked it. Your work. Your work: The storm came.');
});

test('collapses spaces and keeps inline text together', () => {
  const el = html('<p>One   <b>bold</b>\n word</p><p>Two?</p>');
  expect(readableText(el)).toBe('One bold word. Two?');
});

test('the selection, if any', () => {
  const el = html('<p>Pick a fraction here</p>');
  expect(selectionText()).toBeNull();
  const node = el.querySelector('p')!.firstChild!;
  const r = document.createRange();
  r.setStart(node, 7);
  r.setEnd(node, 15);
  window.getSelection()!.addRange(r);
  expect(selectionText()).toBe('fraction');
});
