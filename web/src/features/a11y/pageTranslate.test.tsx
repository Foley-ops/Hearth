import { render } from '@testing-library/react';
import { afterEach, expect, test } from 'vitest';
import { applyTranslations, batches, collectSegments, isTranslated, restore, watch } from './pageTranslate';

afterEach(() => {
  document.body.innerHTML = '';
});

function page(html: string): HTMLElement {
  const main = document.createElement('main');
  main.innerHTML = html;
  document.body.append(main);
  return main;
}

test('collects visible guardian text once, and never student work, notes, the community or fields', () => {
  const main = page(`
    <h1>Today</h1>
    <p>Math 5 · due Nov 14</p>
    <p>  Today  </p>
    <p>3</p><p>·</p>
    <div data-student-work><p>My dog Rex runs fast</p></div>
    <p data-sensitive>ADHD meds 10mg</p>
    <section data-no-translate><p>Hi from the Lopez family</p></section>
    <input value="typed answer"><textarea>essay text</textarea>
    <select><option>Option text</option></select>
    <div contenteditable="true">Editable words</div>
    <svg><text>Chart label</text></svg>
    <span aria-hidden="true">Hidden words</span>
    <code>let x</code><pre>Preformatted</pre>
    <button>Save draft</button>
  `);
  expect(collectSegments(main)).toEqual(['Today', 'Math 5 · due Nov 14', 'Save draft']);
});

test('batches by count and by characters, as the server takes them', () => {
  const many = Array.from({ length: 130 }, (_, i) => `Item ${i}`);
  const b = batches(many);
  expect(b.map((x) => x.length)).toEqual([60, 60, 10]);
  const long = Array.from({ length: 7 }, () => 'a'.repeat(500));
  expect(batches(long).map((x) => x.length)).toEqual([6, 1]);
  expect(batches(long).every((x) => x.join('').length <= 3000)).toBe(true);
  expect(batches([])).toEqual([]);
});

test('apply then restore gives back exactly the original text, spaces included', () => {
  const main = page('<h1> Today </h1><p>3 of 6 done</p><p data-student-work>Today</p><p>Unknown words</p>');
  const before = main.innerHTML;
  const n = applyTranslations(
    main,
    new Map([
      ['Today', 'Hoy'],
      ['3 of 6 done', '3 de 6 hechas'],
    ]),
  );
  expect(n).toBe(2);
  expect(main.querySelector('h1')!.textContent).toBe(' Hoy ');
  expect(main.querySelector('[data-student-work]')!.textContent).toBe('Today');
  expect(main.textContent).toContain('Unknown words');
  expect(isTranslated(main)).toBe(true);
  restore(main);
  expect(main.innerHTML).toBe(before);
  expect(isTranslated(main)).toBe(false);
});

test('new text gets cached translations without a call, other new text is reported, student work is never written', async () => {
  const main = page('<p>Today</p><ul></ul>');
  const map = new Map([
    ['Today', 'Hoy'],
    ['Good job', 'Buen trabajo'],
  ]);
  applyTranslations(main, map);
  const reported: string[][] = [];
  const stop = watch(main, map, (p) => reported.push(p));
  const ul = main.querySelector('ul')!;
  ul.insertAdjacentHTML('beforeend', '<li>Today</li><li>Brand new line</li><li data-student-work>Good job</li>');
  await new Promise((r) => setTimeout(r, 0));
  const items = [...ul.querySelectorAll('li')].map((li) => li.textContent);
  expect(items).toEqual(['Hoy', 'Brand new line', 'Good job']);
  expect(reported.at(-1)).toEqual(['Brand new line']);
  stop();
  restore(main);
  expect([...ul.querySelectorAll('li')].map((li) => li.textContent)).toEqual(['Today', 'Brand new line', 'Good job']);
});

function Counter({ n }: { n: number }) {
  return (
    <main>
      <h1>Today</h1>
      <p>{`Done: ${n}`}</p>
      {n > 1 && <p>Well done</p>}
    </main>
  );
}

test('React re-renders after translation without throwing, and its new text is translated from the cache', async () => {
  const { container, rerender } = render(<Counter n={1} />);
  const main = container.querySelector('main')!;
  const map = new Map([
    ['Today', 'Hoy'],
    ['Done: 2', 'Hecho: 2'],
    ['Well done', 'Muy bien'],
  ]);
  applyTranslations(main, map);
  const stop = watch(main, map, () => undefined);
  expect(main.querySelector('h1')!.textContent).toBe('Hoy');
  expect(() => rerender(<Counter n={2} />)).not.toThrow();
  await new Promise((r) => setTimeout(r, 0));
  expect(main.textContent).toBe('HoyHecho: 2Muy bien');
  expect(() => rerender(<Counter n={1} />)).not.toThrow();
  stop();
  restore(main);
  expect(main.textContent).toBe('TodayDone: 1');
});
