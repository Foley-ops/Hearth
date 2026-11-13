// S216/S219: the demo assessment pack installs and runs end to end in the browser.
import fs from 'node:fs';
import path from 'node:path';
import { api, expect, root, signInDemo, test } from './fixtures';

test.use({ demo: true });
test.setTimeout(120_000);

test('demo pack: install, give, answer on a tablet, score, place', async ({ page, server }) => {
  await page.setViewportSize({ width: 820, height: 1180 });
  await signInDemo(page, server);
  const hpack = fs.readFileSync(path.join(root, 'packs', 'assessments', 'demo-math.hpack')).toString('base64');
  await api(page, 'pack.install', { dataBase64: hpack });
  const eli = (await api<{ id: string; displayName: string }[]>(page, 'student.list', {})).find(
    (s) => s.displayName === 'Eli',
  )!;

  await page.goto(`${server.url}/assessments?student=${eli.id}`);
  await expect(page.getByText('Demo only, not for placement').first()).toBeVisible();
  await page.getByRole('button', { name: /^Give to Eli ?: Demo Math Check$/ }).click();
  await expect(page.getByRole('link', { name: /Demo Math Check · / })).toBeVisible();

  // Eli answers in the student portal.
  await page.evaluate(async () => {
    const st = await fetch('/api/auth.status', { method: 'POST', body: '{}' }).then((r) => r.json());
    await fetch('/api/auth.logout', {
      method: 'POST',
      body: '{}',
      headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': st.me?.csrfToken ?? '' },
    });
  });
  await page.goto(`${server.url}/login?student=1`);
  await page.getByRole('group', { name: 'Pick your name' }).getByRole('button', { name: 'Eli' }).click();
  for (const d of '1111') await page.getByRole('button', { name: d, exact: true }).click();
  await page.getByRole('button', { name: 'Go' }).click();
  await page.waitForURL(/\/student\//);
  await page.goto(`${server.url}/student/work`);
  await page.getByRole('link', { name: 'Demo Math Check' }).click();
  await expect(page.getByText('Part 1')).toBeVisible();
  await page.getByRole('radio', { name: '4' }).check();
  await page.getByRole('button', { name: 'Save answer Question 1' }).click();
  await page.getByLabel('What number comes after 5?').fill('6');
  await page.getByRole('button', { name: 'Save answer Question 2' }).click();
  await page.getByLabel('How many sides does a triangle have?').fill('3');
  await page.getByRole('button', { name: 'Save answer Question 3' }).click();
  await expect(page.getByText('Part 2')).toBeVisible();
  await page.getByLabel('2 + 3 = ?').fill('5');
  await page.getByRole('button', { name: 'Save answer Question 1' }).click();
  await page.getByLabel('Tell how you would add 4 and 4.').fill('Doubles: 4 and 4 is 8');
  await page.getByRole('button', { name: 'Save answer Question 2' }).click();
  await expect(page.getByText('Your parent will look at this part next.')).toBeVisible();

  // The parent scores the written answer; the report places.
  await page.evaluate(async () => {
    const st = await fetch('/api/auth.status', { method: 'POST', body: '{}' }).then((r) => r.json());
    await fetch('/api/auth.logout', {
      method: 'POST',
      body: '{}',
      headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': st.me?.csrfToken ?? '' },
    });
  });
  await signInDemo(page, server);
  await page.goto(`${server.url}/assessments?student=${eli.id}`);
  await page.getByRole('link', { name: /Demo Math Check · / }).click();
  await expect(page.getByText('Doubles: 4 and 4 is 8')).toBeVisible();
  await page.getByLabel('Points (out of 1)').fill('1');
  await page.getByRole('button', { name: /^Save score ?: Tell how/ }).click();
  await expect(page.getByText('Demo result: finished the stretch')).toBeVisible();
  await expect(page.getByText('Secure').first()).toBeVisible();
});
