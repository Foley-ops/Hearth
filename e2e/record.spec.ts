// S374: the high-school record. Add a student Rowan, give Rowan a past course with a syllabus and
// a file, tick High school and College prep, then build the transcript PDF and export the record.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { api, expect, root, signInDemo, test } from './fixtures';

test.use({ demo: true });

test('record: a past course with a syllabus and a file, the transcript PDF and the record export', async ({
  page,
  server,
}) => {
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

  // Rowan's transcript: add a past course with a syllabus and tiny.pdf, High school and College prep ticked.
  await page.goto(`${server.url}/transcript/${rowan}`);
  await expect(page.getByRole('heading', { name: 'Rowan’s transcript' })).toBeVisible();
  await page.getByRole('button', { name: 'Add a past course' }).click();
  const past = page.getByRole('dialog', { name: 'Add a past course' });
  await past.getByLabel('Course', { exact: true }).fill('Biology/Chemistry');
  await past.getByLabel('School year', { exact: true }).fill('2025–26');
  await past.getByLabel('Area', { exact: true }).selectOption({ label: 'Science' });
  await past.getByLabel('Credits', { exact: true }).fill('1');
  await past.getByLabel('Counts for high school').check();
  await past.getByLabel('College prep').check();
  await past.getByLabel('Syllabus', { exact: true }).fill('Unit 1: cells, "the basics"\nUnit 2: atoms');
  await past
    .getByLabel('Add a file (PDF, image or text)')
    .setInputFiles(path.join(root, 'fixtures', 'uploads', 'tiny.pdf'));
  await expect(past.getByText('tiny.pdf')).toBeVisible();
  await past.getByRole('button', { name: 'Add to transcript' }).click();
  await expect(past).toBeHidden();
  const year = page.getByRole('region', { name: 'Courses for 2025–26' });
  await expect(year.getByRole('button', { name: /Biology\/Chemistry/ })).toBeVisible();
  await expect(year.getByText('Syllabus')).toBeVisible();

  // With a high-school line, "High-school courses only" is on.
  await expect(page.getByRole('checkbox', { name: 'High-school courses only' })).toBeChecked();

  // Build the transcript PDF: a download starts.
  const pdf = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Build transcript PDF' }).click();
  const pdfFile = await pdf;
  expect(pdfFile.suggestedFilename()).toBe('rowan-transcript.pdf');
  expect(readFileSync((await pdfFile.path())!).subarray(0, 4).toString()).toBe('%PDF');

  // Export the record: a zip whose entry names (stored uncompressed) include the files folder.
  const zip = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Export record' }).click();
  const zipFile = await zip;
  expect(zipFile.suggestedFilename()).toBe('rowan-high-school-record.zip');
  const bytes = readFileSync((await zipFile.path())!);
  expect(bytes.subarray(0, 2).toString()).toBe('PK');
  const text = bytes.toString('utf8');
  for (const name of ['transcript.pdf', 'course-descriptions.pdf', 'record.json', 'record.csv', 'files/']) {
    expect(text).toContain(name);
  }
  expect(text).toContain('files/2025–26 Biology-Chemistry/tiny.pdf');
});
