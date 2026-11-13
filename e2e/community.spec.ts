// S223: a student session gets 403 on every community path (pages and commands).
import { expect, test } from './fixtures';

test.use({ demo: true });

const COMMANDS = [
  'community.status',
  'community.signIn',
  'community.signOut',
  'community.rooms',
  'community.messages',
  'community.send',
  'community.createGroup',
  'community.startDirect',
  'community.shareEvent',
  'community.addEvent',
  'community.sharePack',
  'community.shareLesson',
  'community.report',
  'community.block',
  'community.blocked',
  'community.myLevel',
  'community.setModerator',
  'community.removeMember',
  'community.takeDown',
];

test('students are refused the community everywhere', async ({ page, server }) => {
  await page.goto(`${server.url}/login?student=1`);
  await page.getByRole('group', { name: 'Pick your name' }).getByRole('button', { name: 'Eli' }).click();
  for (const d of '1111') await page.getByRole('button', { name: d, exact: true }).click();
  await page.getByRole('button', { name: 'Go' }).click();
  await page.waitForURL(/\/student\//);
  await expect(page.getByRole('link', { name: 'Community' })).toHaveCount(0);

  for (const path of ['/community', '/community/', '/community/rooms', '/community/x/y']) {
    const res = await page.goto(`${server.url}${path}`);
    expect(res?.status(), path).toBe(403);
  }
  await page.goto(`${server.url}/student/today`);
  const statuses = await page.evaluate(async (commands) => {
    const st = await fetch('/api/auth.status', { method: 'POST', body: '{}' }).then((r) => r.json());
    const out: Record<string, number> = {};
    for (const c of commands) {
      const r = await fetch(`/api/${c}`, {
        method: 'POST',
        body: JSON.stringify({ roomId: '!x:y', body: 'hi' }),
        headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': st.me?.csrfToken ?? '' },
      });
      out[c] = r.status;
    }
    return out;
  }, COMMANDS);
  for (const c of COMMANDS) expect(statuses[c], c).toBe(403);
});
