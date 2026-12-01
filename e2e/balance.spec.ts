// S366: Progress → Subject balance on the demo household (which has no lessons): set subject areas in
// Settings → Courses, finish a Math 5 lesson on the Lessons page, then read Eli's and June's balance
// and the evidence drawer.
import { api, expect, signInDemo, test } from './fixtures';

test.use({ demo: true });

/** The school year today is in (August–July), as Hearth labels it: "2026–27". */
function schoolYearOf(d: Date): string {
  const y = d.getMonth() >= 7 ? d.getFullYear() : d.getFullYear() - 1;
  return `${y}–${String((y + 1) % 100).padStart(2, '0')}`;
}

test('subject balance: areas, a done lesson, empty areas and the evidence drawer', async ({ page, server }) => {
  // The specs run in the household's zone (playwright.config.ts), so this is the household's year.
  const year = schoolYearOf(new Date());
  await signInDemo(page, server);

  // Settings → Courses → Subjects: the guardian sets three areas.
  await page.goto(server.url + '/settings/courses');
  for (const [subject, area] of [
    ['Mathematics', 'Math'],
    ['Language Arts', 'English'],
    ['History & civics', 'Social studies & history'],
  ]) {
    const saved = page.waitForResponse((r) => r.url().endsWith('/api/subject.update') && r.ok());
    await page.getByLabel(`Area for ${subject}`).selectOption({ label: area });
    await saved;
  }

  // A lesson in Math 5 for Eli, marked done on the Lessons page.
  const students = await api<{ id: string; displayName: string }[]>(page, 'student.list', {});
  const eli = students.find((s) => s.displayName === 'Eli')!.id;
  const courses = await api<{ id: string; title: string }[]>(page, 'course.list', {});
  const math5 = courses.find((c) => c.title === 'Math 5')!.id;
  const unit = await api<{ id: string }>(page, 'unit.create', { courseId: math5, title: 'Fractions' });
  await api(page, 'lesson.create', { unitId: unit.id, title: 'Comparing fractions', studentId: eli });
  await page.goto(server.url + '/lessons');
  await page.getByRole('button', { name: 'Eli', exact: true }).click();
  await page.getByRole('button', { name: 'Move Comparing fractions to Done' }).click();
  await expect(
    page.getByRole('region', { name: 'Done' }).getByRole('group', { name: 'Comparing fractions' }),
  ).toBeVisible();

  // Progress: Eli's balance has Math 5 under Math with the done lesson.
  await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Progress' }).click();
  const section = page.getByRole('region', { name: 'Subject balance' });
  await expect(section.getByText('Eli · whole school year', { exact: false })).toBeVisible();
  await expect(section.getByRole('combobox', { name: 'School year' })).toHaveValue(year);
  const math = section.getByRole('row').filter({ has: page.getByRole('button', { name: 'Show what counts for Math' }) });
  await expect(math).toHaveCount(1);
  const cells = math.getByRole('cell');
  await expect(cells.nth(1)).toContainText('Math 5');
  expect(Number(await cells.nth(2).innerText())).toBeGreaterThanOrEqual(1);
  const empty = section.getByText(`Nothing recorded in ${year} for:`, { exact: false });
  await expect(empty).toBeVisible();
  await expect(empty).toContainText('Science');
  await expect(empty).not.toContainText('Math,');

  // June: her section, and the evidence drawer opens and closes with Esc.
  await page.getByRole('button', { name: 'June', exact: true }).click();
  await expect(section.getByText('June · whole school year', { exact: false })).toBeVisible();
  // Reading has no area yet: the note says so and links to the setting.
  await expect(section.getByText(/1 subject has no area yet: Reading \(Reading 1\)/)).toBeVisible();
  await section.getByRole('button', { name: 'Show what counts for Math' }).click();
  const drawer = page.getByRole('complementary', { name: `Math · ${year}` });
  await expect(drawer).toBeVisible();
  await expect(drawer).toContainText('Math 1 · subject Mathematics');
  await page.keyboard.press('Escape');
  await expect(drawer).toBeHidden();
});
