import { expect, test } from 'vitest';

// The bundled dyslexia-friendly font (ADR-169): Atkinson Hyperlegible ships in `web/public`, which
// Vite copies into `web/dist` (served by hearth-server, copied into the Docker image, embedded by
// the desktop app), and nothing loads a font from a CDN.

type Fs = {
  readFileSync(p: string, enc?: string): string | Uint8Array;
  existsSync(p: string): boolean;
  readdirSync(p: string, o: { recursive: true }): string[];
};

/** Node's `fs` and the web/ folder (the app's types don't include node). */
async function disk(): Promise<{ fs: Fs; web: string }> {
  const fs = (await import(/* @vite-ignore */ 'node:' + 'fs')) as unknown as Fs;
  // Tests run from web/ (`npm --prefix web test`).
  const web = (globalThis as unknown as { process: { cwd(): string } }).process.cwd();
  return { fs, web };
}

const FACES = [
  { file: 'AtkinsonHyperlegible-Regular.ttf', style: 'normal', weight: '400' },
  { file: 'AtkinsonHyperlegible-Italic.ttf', style: 'italic', weight: '400' },
  { file: 'AtkinsonHyperlegible-Bold.ttf', style: 'normal', weight: '700' },
  { file: 'AtkinsonHyperlegible-BoldItalic.ttf', style: 'italic', weight: '700' },
];

test('a11y.css declares the four bundled faces: installed copy first, then this Hearth, swap', async () => {
  const { fs, web } = await disk();
  const css = String(fs.readFileSync(`${web}/src/styles/a11y.css`, 'utf8'));
  const blocks = [...css.matchAll(/@font-face\s*\{([^}]*)\}/g)].map((m) => m[1]);
  expect(blocks).toHaveLength(FACES.length);
  for (const face of FACES) {
    const block = blocks.find((b) => b.includes(`/fonts/atkinson-hyperlegible/${face.file}`));
    expect(block, face.file).toBeDefined();
    const b = block as string;
    expect(b).toMatch(/font-family:\s*'Atkinson Hyperlegible';/);
    expect(b).toContain(`font-style: ${face.style};`);
    expect(b).toContain(`font-weight: ${face.weight};`);
    expect(b).toContain('font-display: swap;');
    // local() before url(): an installed Atkinson Hyperlegible wins over the download.
    expect(b.indexOf('local(')).toBeGreaterThan(-1);
    expect(b.indexOf('local(')).toBeLessThan(b.indexOf('url('));
    // The url is this Hearth's own path, never another host.
    expect(b).toMatch(new RegExp(`url\\('/fonts/atkinson-hyperlegible/${face.file}'\\) format\\('truetype'\\)`));
  }
  // The easier display names the font first and keeps the fallbacks for a missing file.
  expect(css).toMatch(/--font-body: 'Atkinson Hyperlegible', 'Lexend', Verdana, Tahoma, 'DejaVu Sans', sans-serif;/);
});

test('the font files and their OFL license are in web/public, so the build ships them', async () => {
  const { fs, web } = await disk();
  const dir = `${web}/public/fonts/atkinson-hyperlegible`;
  for (const face of FACES) {
    const bytes = fs.readFileSync(`${dir}/${face.file}`) as Uint8Array;
    // A TrueType file (sfnt version 1.0), not an HTML error page saved under the font's name.
    expect([...bytes.slice(0, 4)], face.file).toEqual([0, 1, 0, 0]);
    expect(bytes.length, face.file).toBeGreaterThan(40_000);
  }
  const ofl = String(fs.readFileSync(`${dir}/OFL.txt`, 'utf8'));
  expect(ofl).toContain('Copyright 2020 Braille Institute of America, Inc.');
  expect(ofl).toContain('SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007');
  // Only the four faces and the license ship.
  expect(fs.readdirSync(dir, { recursive: true }).sort()).toEqual([...FACES.map((f) => f.file), 'OFL.txt'].sort());
});

test('no stylesheet or page loads a font or stylesheet from another host', async () => {
  const { fs, web } = await disk();
  const files = fs
    .readdirSync(`${web}/src`, { recursive: true })
    .filter((f) => f.endsWith('.css'))
    .map((f) => `${web}/src/${f}`);
  files.push(`${web}/index.html`);
  expect(files.length).toBeGreaterThan(1);
  for (const f of files) {
    const text = String(fs.readFileSync(f, 'utf8'));
    expect(text, f).not.toMatch(/url\(\s*['"]?(https?:)?\/\//i);
    expect(text, f).not.toMatch(/@import\s+(url\()?\s*['"]?(https?:)?\/\//i);
    expect(text, f).not.toMatch(/fonts\.(googleapis|gstatic)\.com|<link[^>]+href=['"]?(https?:)?\/\//i);
  }
});
