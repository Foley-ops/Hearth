// S191: a heavy week (3 students, 200+ occurrences): the week view renders in under 1 s and a drag
// commits (drop → server confirmed) in under 150 ms. Numbers are written to test-results/perf.json.
import { mkdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { api, expect, root, signInDemo, test } from './fixtures';

test.use({ demo: true, viewport: { width: 1280, height: 1000 } });
test.setTimeout(120_000);

test('heavy week: render and drag commit times', async ({ page, server }) => {
  await signInDemo(page, server);
  const sam = await api<{ id: string }>(page, 'student.create', {
    displayName: 'Sam',
    birthdate: '2017-05-01',
    color: 'teal',
  });
  const students = await api<{ id: string; displayName: string }[]>(page, 'student.list', {});
  const cats = await api<{ id: string; studentId: string | null; kind: string }[]>(page, 'category.list', {});
  const monday = (() => {
    const d = new Date();
    d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
    return d;
  })();
  const ymd = `${monday.getFullYear()}-${String(monday.getMonth() + 1).padStart(2, '0')}-${String(monday.getDate()).padStart(2, '0')}`;
  /** Household time (America/Chicago, CST in November). */
  const ct = (h: number, m: number) =>
    new Date(`${ymd}T${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:00-06:00`)
      .toISOString()
      .replace(/\.\d{3}Z$/, 'Z');
  // 39 recurring weekday blocks (13 per student) → 195 occurrences on top of the demo rhythms.
  let made = 0;
  for (const s of students) {
    const cat = cats.find((c) => c.studentId === s.id && c.kind === 'academic')!;
    for (let i = 0; i < 13; i++) {
      await api(page, 'schedule.createBlock', {
        title: `${s.displayName} block ${i + 1}`,
        categoryId: cat.id,
        startAt: ct(8 + Math.floor(i / 2), (i % 2) * 30),
        durationMin: 30,
        rrule: 'FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR',
        studentIds: [s.id],
      });
      made++;
    }
  }
  expect(made).toBe(39);
  // A one-off block in an empty spot, to drag.
  const samCat = cats.find((c) => c.studentId === sam.id && c.kind === 'academic')!;
  await api(page, 'schedule.createBlock', {
    title: 'Perf drag',
    categoryId: samCat.id,
    startAt: ct(14, 30),
    durationMin: 30,
    studentIds: [sam.id],
  });
  expect(students.some((s) => s.id === sam.id)).toBe(true);

  // Initial render: navigation start → every block on screen.
  await page.goto(`${server.url}/week`);
  await page.waitForFunction(() => document.querySelectorAll('.block').length >= 200, undefined, { timeout: 15_000 });
  const renderMs = await page.evaluate(() => performance.now());
  const blocks = await page.locator('.block').count();

  // Drag commit: drop → the server confirmed the move.
  const first = page.locator('.block', { hasText: 'Perf drag' }).first();
  await first.scrollIntoViewIfNeeded();
  const box = (await first.boundingBox())!;
  const cx = box.x + box.width / 2;
  const cy = box.y + box.height / 2;
  await page.mouse.move(cx, cy);
  await page.mouse.down();
  await page.mouse.move(cx + 8, cy + 4, { steps: 2 });
  await page.mouse.move(cx, cy - 68, { steps: 6 });
  const moved = page.waitForResponse((r) => r.url().includes('schedule.moveOccurrence'));
  const t0 = Date.now();
  await page.mouse.up();
  const res = await moved;
  const commitMs = Date.now() - t0;
  expect(res.ok()).toBe(true);

  // Where the render time went: page load milestones and every API call the week view made.
  const timing = await page.evaluate(() => {
    const nav = performance.getEntriesByType('navigation')[0] as PerformanceNavigationTiming | undefined;
    const calls = (performance.getEntriesByType('resource') as PerformanceResourceTiming[])
      .filter((r) => r.initiatorType === 'fetch' || r.initiatorType === 'xmlhttprequest' || r.name.includes('/assets/'))
      .map((r) => ({
        name: r.name.replace(/^https?:\/\/[^/]+/, ''),
        start: Math.round(r.startTime),
        ms: Math.round(r.duration),
      }));
    return {
      domContentLoaded: nav ? Math.round(nav.domContentLoadedEventEnd) : null,
      load: nav ? Math.round(nav.loadEventEnd) : null,
      calls,
    };
  });
  const out = { blocks, renderMs: Math.round(renderMs), commitMs, at: new Date().toISOString(), timing };
  mkdirSync(path.join(root, 'e2e', 'test-results'), { recursive: true });
  writeFileSync(path.join(root, 'e2e', 'test-results', 'perf.json'), JSON.stringify(out, null, 2));
  console.log(`perf: ${JSON.stringify(out)}`);
  expect(renderMs).toBeLessThan(1000);
  expect(commitMs).toBeLessThan(150);
});
