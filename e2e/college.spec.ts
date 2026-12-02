// S380: the College targets gap view. Rowan (created here, never in the demo seed) has three past
// English lines and this year's Algebra II; a target asks for 4 English units, the course Algebra II
// and "SAT or ACT". The grid shows the facts; linking the SAT result records the test, and the page
// never shows its score. S381: "Counts toward" links the Algebra II line, then the course instead.
import { api, expect, signInDemo, test } from './fixtures';

test.use({ demo: true });

test('college targets: the gap view and linking a result', async ({ page, server }) => {
  await signInDemo(page, server);

  // Settings → Students: add Rowan.
  await page.goto(server.url + '/settings/students');
  await page.getByRole('button', { name: 'Add a student' }).click();
  const add = page.getByRole('dialog', { name: 'Add a student' });
  await add.getByLabel('Name').fill('Rowan');
  await add.getByLabel('Birthdate').fill(`${new Date().getFullYear() - 16}-03-14`);
  await add.getByRole('button', { name: 'Save' }).click();
  await expect(add).toBeHidden();
  const students = await api<{ id: string; displayName: string }[]>(page, 'student.list', {});
  const rowan = students.find((s) => s.displayName === 'Rowan')!.id;

  // Settings → Courses: Mathematics gets the area Math; a new course Algebra II with Rowan enrolled.
  await page.goto(server.url + '/settings/courses');
  const areaSaved = page.waitForResponse((r) => r.url().endsWith('/api/subject.update') && r.ok());
  await page.getByLabel('Area for Mathematics').selectOption({ label: 'Math' });
  await areaSaved;
  await page.getByRole('button', { name: 'New course' }).click();
  const course = page.getByRole('dialog', { name: 'New course' });
  await course.getByLabel('Course title').fill('Algebra II');
  await course.getByLabel('Subject', { exact: true }).selectOption({ label: 'Mathematics' });
  await course.getByRole('checkbox', { name: 'Rowan' }).check();
  await course.getByRole('button', { name: 'Save' }).click();
  await expect(course).toBeHidden();

  // Rowan's transcript: three past English lines of 1 credit, all High school; English 11 not completed.
  await page.goto(`${server.url}/transcript/${rowan}`);
  await expect(page.getByRole('heading', { name: 'Rowan’s transcript' })).toBeVisible();
  for (const [title, year, completed] of [
    ['English 9', '2023–24', true],
    ['English 10', '2024–25', true],
    ['English 11', '2025–26', false],
  ] as const) {
    await page.getByRole('button', { name: 'Add a past course' }).click();
    const past = page.getByRole('dialog', { name: 'Add a past course' });
    await past.getByLabel('Course', { exact: true }).fill(title);
    await past.getByLabel('School year', { exact: true }).fill(year);
    await past.getByLabel('Area', { exact: true }).selectOption({ label: 'English' });
    await past.getByLabel('Credits', { exact: true }).fill('1');
    await past.getByLabel('Counts for high school').check();
    const done = past.getByRole('checkbox', { name: 'Completed', exact: true });
    await expect(done).toBeChecked();
    if (!completed) await done.uncheck();
    await past.getByRole('button', { name: 'Add to transcript' }).click();
    await expect(past).toBeHidden();
    await expect(page.getByRole('button', { name: title, exact: true })).toBeVisible();
  }

  // "Add this year's courses" adds Algebra II, in progress; tick High school.
  await page.getByRole('button', { name: /^Add this year’s courses/ }).click();
  const hs = page.getByRole('checkbox', { name: 'Counts for high school: Algebra II' });
  await expect(hs).not.toBeChecked();
  await expect(page.getByRole('checkbox', { name: 'Completed: Algebra II' })).not.toBeChecked();
  const ticked = page.waitForResponse((r) => r.url().endsWith('/api/transcript.upsert') && r.ok());
  await hs.click();
  await ticked;
  await expect(hs).toBeChecked();

  // A SAT result with a score, recorded through the API.
  await api(page, 'result.create', { studentId: rowan, testName: 'SAT', takenOn: '2026-10-04', scaleScore: 1400 });

  // College targets: add a target with English required 4, the course Algebra II and "SAT or ACT".
  await page.getByRole('tab', { name: 'College targets' }).click();
  await page.getByRole('button', { name: 'Add a target' }).click();
  const form = page.getByRole('region', { name: 'Add a target' });
  await form.getByLabel('College name *').fill('Sample State University');
  await form.getByLabel('Source address *').fill('https://admissions.example.edu/homeschool');
  await expect(form.getByLabel('Date checked *')).not.toHaveValue('');
  await form.getByLabel('English required').fill('4');
  await form.getByRole('button', { name: 'Add a course' }).click();
  await form.getByLabel('Course 1 name').fill('Algebra II');
  await expect(form.getByLabel('Course 1 policy')).toHaveValue('required');
  await form.getByRole('button', { name: 'Add a test' }).click();
  await form.getByLabel('Test 1 name').fill('SAT or ACT');
  await expect(form.getByLabel('Test 1 policy')).toHaveValue('required');
  await form.getByRole('button', { name: 'Save target' }).click();
  await expect(form).toBeHidden();

  // The grid: English short 1 (2 earned + 1 in progress of 4), Algebra II not linked, the test none recorded.
  const grid = page.getByRole('region', { name: 'Rowan’s targets' });
  await expect(grid.getByRole('columnheader', { name: /^Sample State University/ })).toBeVisible();
  const cell = (row: string) =>
    grid
      .getByRole('row')
      .filter({ has: page.getByRole('rowheader', { name: row, exact: true }) })
      .getByRole('button');
  await expect(cell('English')).toContainText('Short 1');
  await expect(cell('English')).toContainText('Short 1 · 2 + 1 in progress of 4');
  await expect(cell('Algebra II')).toHaveText('Not linked yet');
  await expect(cell('SAT or ACT')).toHaveText('Required · none recorded');
  await expect(
    grid.getByText('Still to go after in-progress courses, for Sample State University: English 1.'),
  ).toBeVisible();

  // The test cell's drawer: link the SAT result → Recorded; the score never shows.
  await cell('SAT or ACT').click();
  const drawer = page.getByRole('complementary', { name: 'SAT or ACT' });
  await expect(drawer).toBeVisible();
  const select = drawer.getByLabel('Link a result');
  await expect(select.locator('option')).toHaveText(['Choose a result…', 'SAT · Oct 4, 2026']);
  await expect(page.locator('body')).not.toContainText('1400');
  const linked = page.waitForResponse((r) => r.url().endsWith('/api/college.link') && r.ok());
  await select.selectOption({ label: 'SAT · Oct 4, 2026' });
  await linked;
  await expect(cell('SAT or ACT')).toContainText('Recorded');
  await expect(cell('SAT or ACT')).toHaveText('Recorded · SAT Oct 4, 2026');
  await expect(drawer.getByRole('button', { name: 'Unlink SAT · Oct 4, 2026' })).toBeVisible();
  await expect(page.locator('body')).not.toContainText('1400');

  // S381 · Counts toward. Link the Algebra II line in its drawer → the course cell is in progress.
  await page.getByRole('tab', { name: 'Record' }).click();
  await page.getByRole('button', { name: 'Algebra II', exact: true }).click();
  const line = page.getByRole('complementary', { name: 'Algebra II' });
  const toward = line.getByLabel('Counts toward');
  await expect(toward).toBeVisible();
  const lineLinked = page.waitForResponse((r) => r.url().endsWith('/api/college.link') && r.ok());
  await toward.selectOption({ label: 'Sample State University · Algebra II' });
  await lineLinked;
  await expect(line.getByRole('button', { name: 'Remove Sample State University · Algebra II' })).toBeVisible();
  const lineRow = page.getByRole('row').filter({ has: page.getByRole('button', { name: 'Algebra II', exact: true }) });
  await expect(lineRow).toContainText('Counts toward: Sample State University · Algebra II');
  await page.getByRole('tab', { name: 'College targets' }).click();
  await expect(cell('Algebra II')).toContainText('In progress');

  // Unlink it, and link the Algebra II course in Settings → Courses instead.
  await page.getByRole('tab', { name: 'Record' }).click();
  await page.getByRole('button', { name: 'Algebra II', exact: true }).click();
  const unlinked = page.waitForResponse((r) => r.url().endsWith('/api/college.unlink') && r.ok());
  await line.getByRole('button', { name: 'Remove Sample State University · Algebra II' }).click();
  await unlinked;
  await expect(line.getByRole('button', { name: 'Remove Sample State University · Algebra II' })).toBeHidden();
  await page.getByRole('tab', { name: 'College targets' }).click();
  await expect(cell('Algebra II')).toHaveText('Not linked yet');

  await page.goto(server.url + '/settings/courses');
  await page.getByRole('button', { name: 'Edit Algebra II' }).click();
  const editCourse = page.getByRole('dialog', { name: 'Edit Algebra II' });
  const courseToward = editCourse.getByLabel('Counts toward');
  await expect(courseToward).toBeVisible();
  const courseLinked = page.waitForResponse((r) => r.url().endsWith('/api/college.link') && r.ok());
  await courseToward.selectOption({ label: 'Rowan · Sample State University · Algebra II' });
  await courseLinked;
  await expect(
    editCourse.getByRole('button', { name: 'Remove Rowan · Sample State University · Algebra II' }),
  ).toBeVisible();
  await editCourse.getByRole('button', { name: 'Cancel' }).click();
  await expect(editCourse).toBeHidden();
  await expect(page.getByText('Counts toward: Sample State University · Algebra II')).toBeVisible();

  // The cell is in progress again, linked through the course.
  await page.goto(`${server.url}/transcript/${rowan}?tab=targets`);
  await expect(cell('Algebra II')).toContainText('In progress');
  await cell('Algebra II').click();
  const evidence = page.getByRole('complementary', { name: 'Algebra II' });
  await expect(evidence).toContainText('linked by you, through the course');

  // The Gradebook shows the chip next to the course.
  await page.goto(server.url + '/gradebook');
  await page.getByRole('button', { name: /^Rowan/ }).click();
  await expect(page.getByRole('button', { name: /^Algebra II/ })).toContainText(
    'Counts toward: Sample State University · Algebra II',
  );
});
