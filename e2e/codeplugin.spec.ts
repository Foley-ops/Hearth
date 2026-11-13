// S226: the example code plugin installs through the approval dialog and renders its report.
import path from 'node:path';
import { expect, root, signInDemo, test } from './fixtures';

test.use({ demo: true });

test('reading minutes plugin: approve, install, run', async ({ page, server }) => {
  await signInDemo(page, server);
  await page.goto(`${server.url}/plugins`);
  await page
    .locator('label', { hasText: 'Install code plugin' })
    .locator('input[type=file]')
    .setInputFiles(path.join(root, 'plugins', 'reading-minutes.hplugin'));
  const dialog = page.getByRole('dialog', { name: 'Install Reading minutes by week?' });
  await expect(dialog.getByLabel('See reading log sessions (dates, minutes, pages, book titles)')).toBeChecked();
  await dialog.getByRole('button', { name: 'Install with 3 permissions' }).click();
  await expect(page.getByText(/Allowed: Add reports to Hearth/)).toBeVisible();
  await page.getByRole('button', { name: 'Run Reading minutes by week' }).click();
  const table = page.getByRole('region', { name: 'Reading minutes by week' });
  await expect(table.getByRole('columnheader', { name: 'Week of' })).toBeVisible();
  await expect(table.getByRole('columnheader', { name: 'Eli' })).toBeVisible();
  await expect(table.getByRole('row')).toHaveCount(9);
});
