import { api, expect, signInDemo, test } from './fixtures';

test.use({ demo: true });

test('weighted course: enter scores, the average shows the expected value', async ({ page, server }) => {
  await signInDemo(page, server);
  await page.goto(server.url + '/settings/courses');
  await page.getByRole('button', { name: 'New course' }).click();
  const dialog = page.getByRole('dialog', { name: 'New course' });
  await dialog.getByLabel('Course title').fill('Weighted math');
  await dialog.getByLabel('Eli').check();
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toBeHidden();

  const students = await api<{ id: string; displayName: string }[]>(page, 'student.list', {});
  const eli = students.find((s) => s.displayName === 'Eli')!.id;
  const courses = await api<{ id: string; title: string }[]>(page, 'course.list', {});
  const course = courses.find((c) => c.title === 'Weighted math')!.id;
  for (const [title, category, points] of [
    ['Fractions test', 'Test', 50],
    ['Adding unlike denominators', 'Practice', 20],
  ] as const) {
    await api(page, 'assignment.create', { courseId: course, studentId: eli, title, category, pointsPossible: points, dueDate: '2026-11-12' });
  }

  await page.goto(server.url + '/gradebook');
  const card = page.getByRole('button', { name: /Weighted math/ });
  await expect(card).toContainText('–');
  await card.click();
  await page.getByLabel('Fractions test score').fill('45');
  await expect(card).toContainText('90% A-');
  await page.getByLabel('Adding unlike denominators score').fill('15');
  // Test 90% × 40 + Practice 75% × 30, over the 70 points of weight that have scores.
  await expect(card).toContainText('84% B');
  await page.reload();
  await expect(page.getByRole('button', { name: /Weighted math/ })).toContainText('84% B');
});
