// S383: a child's own goals (COLLEGE_PREP §5, UI_SPEC_ADDENDUM_2 §6–7). Eli writes and saves his
// goals on About me at a desktop size and again on a tablet; the guardian reads them, read-only, in
// Settings → Students; June's About me is empty.
import type { Page } from '@playwright/test';
import { expect, signInDemo, test, type HearthServer } from './fixtures';
import { signOut } from './setup';

test.use({ demo: true });

async function signInStudent(page: Page, server: HearthServer, name: string, pin: string) {
  await page.goto(`${server.url}/login?student=1`);
  await page.getByRole('group', { name: 'Pick your name' }).getByRole('button', { name }).click();
  for (const d of pin) await page.getByRole('button', { name: d, exact: true }).click();
  await page.getByRole('button', { name: 'Go' }).click();
  await page.waitForURL(/\/student\//);
}

const COLLEGES = 'Somewhere with a good robotics team. Not sure yet!';
const AFTER = 'Build robots, or fix cars like Grandpa. Maybe a trade school first.';

test('Eli writes his goals on a desktop and a tablet; the guardian reads them; June’s are empty', async ({
  page,
  server,
}) => {
  // Desktop: the About me tab, two empty fields, Save.
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInStudent(page, server, 'Eli', '1111');
  await expect(page.locator('[data-layout="desktop"]')).toBeVisible();
  await page.getByRole('navigation', { name: 'Student portal' }).getByRole('link', { name: 'About me' }).click();
  await expect(page).toHaveURL(/\/student\/me$/);
  await expect(page.getByRole('heading', { level: 1, name: 'About me' })).toBeVisible();
  const card = page.getByRole('region', { name: 'My goals' });
  const colleges = card.getByLabel('Colleges I’m hoping for');
  const after = card.getByLabel('After school, I’d like to…');
  await expect(colleges).toHaveValue('');
  await expect(after).toHaveValue('');
  await colleges.fill(COLLEGES);
  await expect(card.getByText(`${COLLEGES.length} / 1,000`)).toBeVisible();
  await card.getByRole('button', { name: 'Save' }).click();
  await expect(card.getByRole('status')).toHaveText('Saved just now');

  // Tablet: the same page, his saved words, then the second field too.
  await page.setViewportSize({ width: 820, height: 1180 });
  await page.reload();
  await expect(page.locator('[data-layout="tablet"]')).toBeVisible();
  await expect(colleges).toHaveValue(COLLEGES);
  await after.fill(AFTER);
  await card.getByRole('button', { name: 'Save' }).click();
  await expect(card.getByRole('status')).toHaveText('Saved just now');
  await page.reload();
  await expect(colleges).toHaveValue(COLLEGES);
  await expect(after).toHaveValue(AFTER);
  await signOut(page);

  // June (the younger layout) finds her own About me empty: nothing of Eli's.
  await signInStudent(page, server, 'June', '2222');
  await expect(page.locator('[data-layout="young"]')).toBeVisible();
  await page.getByRole('link', { name: 'About me' }).click();
  await expect(page).toHaveURL(/\/student\/me$/);
  await expect(page.getByLabel('Colleges I’m hoping for')).toHaveValue('');
  await expect(page.getByLabel('After school, I’d like to…')).toHaveValue('');
  await expect(page.getByText(COLLEGES)).toHaveCount(0);
  await expect(page.getByRole('link', { name: 'Back to my day' })).toBeVisible();
  await signOut(page);

  // The guardian reads both children's, read-only, in Settings → Students.
  await page.setViewportSize({ width: 1440, height: 900 });
  await signInDemo(page, server);
  await page.goto(`${server.url}/settings/students`);
  const eli = page.getByRole('region', { name: 'Goals, in Eli’s words' });
  await expect(eli.locator('q', { hasText: COLLEGES })).toBeVisible();
  await expect(eli.locator('q', { hasText: AFTER })).toBeVisible();
  await expect(eli.getByText(/^Written .* · only Eli can change this$/)).toBeVisible();
  await expect(eli.getByRole('textbox')).toHaveCount(0);
  await expect(eli.getByRole('button')).toHaveCount(0);
  const june = page.getByRole('region', { name: 'Goals, in June’s words' });
  await expect(june.getByText('June hasn’t written any goals yet.')).toBeVisible();
});
