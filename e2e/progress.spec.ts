// S284: Progress end to end on the demo household: flags, switching student, dismissing a flag
// and exporting a chart's numbers.
import { expect, signInDemo, test } from './fixtures';

test.use({ demo: true });

test('progress: flags, switch student, dismiss, export CSV', async ({ page, server }) => {
  await signInDemo(page, server);
  await page.getByRole('navigation', { name: 'Main' }).getByRole('link', { name: 'Progress' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Progress' })).toBeVisible();
  await expect(page.getByText('Charts are computed on this computer from your own records.')).toBeVisible();

  // Eli's demo history raises flags; at most three are shown.
  const flags = page.getByRole('region', { name: 'Worth a look' });
  const cards = flags.getByRole('article');
  await expect(cards).toHaveCount(3);
  await expect(flags.getByRole('heading', { name: /took about .* times as long as usual/ })).toBeVisible();
  for (const name of ['Reading', 'Textbooks', 'Grades', 'Habits']) {
    await expect(page.getByRole('heading', { level: 2, name })).toBeVisible();
  }

  // Dismiss the first flag: it goes away (another waiting one may take its place).
  const first = cards.first();
  const title = await first.getByRole('heading').innerText();
  await first.getByRole('button', { name: /^Dismiss/ }).click();
  await expect(flags.getByRole('heading', { name: title, exact: true })).toHaveCount(0);

  // Export a chart's numbers.
  const reading = page.getByRole('region', { name: 'Reading' });
  const download = page.waitForEvent('download');
  await reading.getByRole('button', { name: /^Download CSV/ }).first().click();
  expect((await download).suggestedFilename()).toMatch(/\.csv$/);

  // Switch to June: her page has no flags.
  await page.getByRole('button', { name: /June/ }).click();
  await expect(page).toHaveURL(/student=/);
  await expect(page.getByText('Nothing unusual for June. Everything is within their usual range.')).toBeVisible();
});
