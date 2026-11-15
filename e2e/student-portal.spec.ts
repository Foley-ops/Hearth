import path from 'node:path';
import { api, expect, root, signInDemo, test } from './fixtures';
import { setupEliSection, signInEli, signOut } from './setup';

test.use({
  demo: true,
  viewport: { width: 820, height: 1180 },
  hasTouch: true,
});

test('student answers, adds a photo, turns in; guardian grades; student sees the grade', async ({ page, server }) => {
  // Guardian: an auto-checked section for Eli with a private answer key.
  await signInDemo(page, server);
  const { assignment } = await setupEliSection(page);
  await signOut(page);

  // Student on a tablet: PIN sign-in, two answers (one right, one wrong), a photo, turn in.
  await signInEli(page, server);
  await page.goto(`${server.url}/student/work/${assignment.id}`);
  await page.getByLabel('Answer for 1.1.1').fill('0.75');
  await page.getByLabel('Answer for 1.1.2').fill('13');
  await page.getByLabel(/Add photo.*1\.1\.1/).setInputFiles(path.join(root, 'fixtures', 'uploads', 'tiny.png'));
  await expect(page.getByRole('list', { name: 'Attached files' }).getByRole('img')).toHaveCount(1);
  await page.getByRole('button', { name: 'Turn in' }).click();
  await expect(page.getByText('Turned in')).toBeVisible();
  await signOut(page);

  // Guardian: auto-check results on the review page, then a grade.
  await signInDemo(page, server);
  const subs = await api<{ id: string; assignmentId: string }[]>(page, 'submission.list', { status: 'submitted' });
  const sub = subs.find((s) => s.assignmentId === assignment.id)!;
  await page.goto(`${server.url}/review/${sub.id}`);
  const rows = page.getByRole('table').getByRole('row');
  await expect(rows.filter({ hasText: '1.1.1' })).toContainText('Correct');
  await expect(rows.filter({ hasText: '1.1.2' })).toContainText('Check this');
  await expect(page.getByRole('button', { name: /Zoom in on/ })).toHaveCount(1);
  await page.getByLabel('Score').fill('5');
  await page.getByLabel('Out of').fill('6');
  await page.getByRole('button', { name: 'Save grade' }).click();
  await expect(page).toHaveURL(/\/gradebook/);
  await signOut(page);

  // Student sees the grade (permission on in the demo).
  await signInEli(page, server);
  await page.getByRole('link', { name: 'My grades' }).click();
  const card = page.locator('.card', { hasText: 'Math 5' });
  await expect(card.getByText(assignment.title)).toBeVisible();
  await expect(card.getByText('83%', { exact: true })).toBeVisible();
});
