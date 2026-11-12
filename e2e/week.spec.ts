import type { Page } from '@playwright/test';
import { expect, signInDemo, test } from './fixtures';

test.use({ demo: true });

async function drag(page: Page, from: { x: number; y: number }, to: { x: number; y: number }) {
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 8, from.y + 4, { steps: 2 });
  await page.mouse.move(to.x, to.y, { steps: 8 });
  await page.mouse.up();
  // dnd-kit ignores clicks for 50 ms after a drop (no person clicks that fast).
  await page.waitForTimeout(120);
}

/** `style.left|style.top` of every block with `title`, in render order. */
async function positions(page: Page, title: string) {
  const blocks = page.locator('.block', { hasText: title });
  await expect(blocks.first()).toBeVisible();
  return blocks.evaluateAll((els) => els.map((e) => `${(e as HTMLElement).style.left}|${(e as HTMLElement).style.top}`));
}

test('drag a block to another day; it stays after reload', async ({ page, server }) => {
  await signInDemo(page, server);
  await page.goto(server.url + '/week');
  const before = await positions(page, 'Yard work');
  expect(before.length).toBeGreaterThan(0);
  const first = page.locator('.block', { hasText: 'Yard work' }).first();
  const box = (await first.boundingBox())!;
  // A together block spans the whole day, so one day is its width (plus margins).
  const dayWidth = box.width + 4;
  const moved = page.waitForResponse((r) => r.url().includes('schedule.moveOccurrence'));
  await drag(page, { x: box.x + 20, y: box.y + 10 }, { x: box.x + 20 + dayWidth * 2, y: box.y + 10 });
  expect((await moved).ok()).toBe(true);
  await page.reload();
  const after = await positions(page, 'Yard work');
  expect(after).toHaveLength(before.length);
  expect(after.filter((p) => !before.includes(p))).toHaveLength(1);
});

test('move one occurrence of a recurring block with "Only this one"', async ({ page, server }) => {
  await signInDemo(page, server);
  await page.goto(server.url + '/week');
  await page.getByRole('button', { name: 'Add block' }).click();
  const dialog = page.getByRole('dialog', { name: 'Add block' });
  await dialog.getByLabel('Title').fill('Piano practice');
  await dialog.getByLabel('Eli').check();
  await dialog.getByLabel('Starts at').fill('08:00');
  await dialog.getByLabel('Minutes').fill('30');
  const monday = await page.evaluate(() => {
    const d = new Date();
    d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
  });
  await dialog.getByLabel('Date').fill(monday);
  await dialog.getByLabel('Repeat').selectOption('weekdays');
  await dialog.getByRole('button', { name: 'Add block' }).click();
  await expect(dialog).toBeHidden();
  await expect(page.locator('.block', { hasText: 'Piano practice' })).toHaveCount(5);
  const before = await positions(page, 'Piano practice');

  const tuesday = page.locator('.block', { hasText: 'Piano practice' }).nth(1);
  const box = (await tuesday.boundingBox())!;
  await drag(page, { x: box.x + 10, y: box.y + 8 }, { x: box.x + 10, y: box.y + 8 + 68 });
  const scope = page.getByRole('dialog', { name: 'Move a repeating block' });
  await expect(scope).toBeVisible();
  await scope.getByRole('button', { name: 'Only this one' }).click();
  await expect(scope).toBeHidden();
  await page.waitForResponse((r) => r.url().includes('schedule.listRange'));
  await page.reload();
  const after = await positions(page, 'Piano practice');
  expect(after).toHaveLength(5);
  expect(after.filter((p, i) => p !== before[i])).toHaveLength(1);
});
