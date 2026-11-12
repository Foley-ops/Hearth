import { expect, test } from './fixtures';

test('setup wizard, add two students, both appear in the sidebar', async ({ page, server }) => {
  await page.goto(server.url + '/');
  await expect(page).toHaveURL(/\/setup$/);
  await page.getByLabel('Your name').fill('Nick');
  await page.getByLabel('Login').fill('nick');
  await page.getByLabel('Password').fill('a long password');
  await page.getByLabel('Household name').fill('Foley Homeschool');
  await page.getByLabel('Time zone').selectOption('America/Chicago');
  await page.getByRole('button', { name: 'Create household' }).click();
  await expect(page).toHaveURL(/\/today$/);
  const nav = page.getByRole('navigation', { name: 'Main' });
  await expect(nav.getByText('Foley Homeschool')).toBeVisible();

  await page.goto(server.url + '/settings/students');
  const year = new Date().getFullYear();
  for (const [name, age] of [
    ['Eli', 11],
    ['June', 6],
  ] as const) {
    await page.getByRole('button', { name: 'Add a student' }).click();
    const dialog = page.getByRole('dialog', { name: 'Add a student' });
    await dialog.getByLabel('Name').fill(name);
    await dialog.getByLabel('Birthdate').fill(`${year - age - 1}-12-31`);
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toBeHidden();
  }
  await expect(nav.getByText('Eli', { exact: true })).toBeVisible();
  await expect(nav.getByText('June', { exact: true })).toBeVisible();
  await expect(nav.getByText(/^11/)).toBeVisible();
});
