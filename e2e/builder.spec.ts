import { readFileSync } from 'node:fs';
import path from 'node:path';
import { api, expect, root, signInDemo, test } from './fixtures';

test.use({ demo: true });

function iso(d: Date) {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

/** The Thursday before Thanksgiving week of the current school year (the demo term's break). */
function thursdayBeforeThanksgiving(): Date {
  const now = new Date();
  const year = now.getMonth() >= 6 ? now.getFullYear() : now.getFullYear() - 1;
  const nov1 = new Date(year, 10, 1);
  const firstThu = 1 + ((4 - nov1.getDay() + 7) % 7);
  return new Date(year, 10, firstThu + 21 - 7);
}

test('three sections paced Mon–Thu across the break land on the right days', async ({ page, server }) => {
  await signInDemo(page, server);
  const students = await api<{ id: string; displayName: string }[]>(page, 'student.list', {});
  const eli = students.find((s) => s.displayName === 'Eli')!.id;
  const courses = await api<{ id: string; title: string }[]>(page, 'course.list', {});
  const math5 = courses.find((c) => c.title === 'Math 5')!.id;
  const tb = await api<{ id: string }>(page, 'textbook.add', {
    book: { title: 'Sample Math 5', publisher: 'Example Press', kind: 'textbook' },
    studentId: eli,
    courseId: math5,
    status: 'in_use',
  });
  const pack = JSON.parse(readFileSync(path.join(root, 'fixtures', 'structure', 'sample-math-5.structure.json'), 'utf8'));
  await api(page, 'structure.importPack', { textbookId: tb.id, pack });

  await page.goto(`${server.url}/books/textbooks/${tb.id}/builder`);
  const preview = page.getByRole('region', { name: 'What Eli sees' });
  await expect(preview.getByText('Sample Math 5 1.1', { exact: true })).toBeVisible();
  const start = thursdayBeforeThanksgiving();
  await page.getByLabel('Start on').fill(iso(start));
  await expect(page.getByText(/next 3 sections/)).toBeVisible();
  await page.getByRole('button', { name: 'Generate and schedule' }).click();
  await expect(page.getByRole('link', { name: '3 assignments added to the week planner · view' })).toBeVisible();

  // Grid column of a block: day × 2 lanes, Eli is lane 0 (Monday = 0, Tuesday = 2, Thursday = 6).
  const col = (title: string) =>
    page.locator('.block', { hasText: title }).getAttribute('data-col');
  const monday = (d: Date) => iso(new Date(d.getFullYear(), d.getMonth(), d.getDate() - ((d.getDay() + 6) % 7)));
  // Week before the break: 1.1 on Thursday.
  await page.goto(`${server.url}/week?week=${monday(start)}`);
  await expect(page.locator('.block', { hasText: 'Sample Math 5 1.1' })).toHaveCount(1);
  expect(await col('Sample Math 5 1.1')).toBe('6');
  // Thanksgiving week: nothing generated.
  const breakWeek = new Date(start.getFullYear(), start.getMonth(), start.getDate() + 4);
  await page.goto(`${server.url}/week?week=${iso(breakWeek)}`);
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Week of');
  await expect(page.locator('.block', { hasText: 'Sample Math 5' })).toHaveCount(0);
  // The week after: 1.2 on Monday, 1.3 on Tuesday.
  const after = new Date(start.getFullYear(), start.getMonth(), start.getDate() + 11);
  await page.goto(`${server.url}/week?week=${iso(after)}`);
  await expect(page.locator('.block', { hasText: 'Sample Math 5 1.2' })).toHaveCount(1);
  await expect(page.locator('.block', { hasText: 'Sample Math 5 1.3' })).toHaveCount(1);
  // Columns: day × 2 lanes, Eli is lane 0 (Monday = col 0, Tuesday = col 2, Thursday = col 6).
  expect(await col('Sample Math 5 1.2')).toBe('0');
  expect(await col('Sample Math 5 1.3')).toBe('2');
});
