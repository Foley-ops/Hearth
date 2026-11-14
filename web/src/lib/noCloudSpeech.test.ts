import { expect, test } from 'vitest';

// Local-first: the browser's speech recognition sends the child's voice to a vendor's server, so
// Hearth never uses it. Dictation and voice logs go through speech-to-text on this computer.
const sources = import.meta.glob('../**/*.{ts,tsx}', { query: '?raw', import: 'default', eager: true }) as Record<
  string,
  string
>;
const FORBIDDEN = 'Speech' + 'Recognition';

test('no browser speech recognition anywhere in the web app', () => {
  const files = Object.entries(sources).filter(([path]) => !/\.test\.tsx?$/.test(path));
  expect(files.length).toBeGreaterThan(50);
  const offenders = files.filter(([, text]) => text.includes(FORBIDDEN)).map(([path]) => path);
  expect(offenders).toEqual([]);
});
