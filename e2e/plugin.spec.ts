// S255: the v1 example code plugin installs through the install screen and runs its action.
// (Its report shows on the Progress screen, which arrives in Phase 21.)
import path from 'node:path';
import { expect, root, signInDemo, test } from './fixtures';

test.use({ demo: true });

test('reading report plugin: review permissions, install, export', async ({ page, server }) => {
  await signInDemo(page, server);
  await page.goto(`${server.url}/plugins`);
  await page
    .getByLabel('Install from file')
    .setInputFiles(path.join(root, 'packs', 'plugins', 'reading-report.hpack'));
  const dialog = page.getByRole('dialog', { name: 'Install Reading minutes report?' });
  await expect(dialog.getByText('Signed by Hearth maintainers. Hearth knows this key.')).toBeVisible();
  await expect(dialog.getByRole('checkbox', { name: /See reading logs/ })).toBeChecked();
  await expect(dialog.getByRole('checkbox', { name: /See your children's names/ })).toBeChecked();
  await dialog.getByRole('button', { name: 'Install' }).click();
  const card = page.getByRole('region', { name: 'Reading minutes report' });
  // Installing compiles the plugin's WebAssembly, which takes a few seconds on a slow CI runner.
  await expect(card).toBeVisible({ timeout: 20_000 });
  const download = page.waitForEvent('download');
  await card.getByRole('button', { name: 'Export reading minutes (CSV)' }).click();
  expect((await download).suggestedFilename()).toBe('reading-minutes.csv');
  await expect(page.getByText(/Exported 6 weeks of reading minutes/)).toBeVisible();
});
