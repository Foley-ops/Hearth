import { copyFileSync, mkdtempSync, readFileSync, readdirSync } from 'node:fs';
import { createServer, type Server } from 'node:http';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { api, expect, root, signInDemo, startServer, stopServer, test } from './fixtures';

const feeds = path.join(root, 'fixtures', 'feeds');

/** A local static server for the program feed; `use(name)` swaps which fixture is published. */
function feedServer() {
  const dir = mkdtempSync(path.join(tmpdir(), 'hearth-feed-'));
  const use = (name: string, sig = name) => {
    copyFileSync(path.join(feeds, name), path.join(dir, 'us-tx.json'));
    copyFileSync(path.join(feeds, `${sig}.sig`), path.join(dir, 'us-tx.json.sig'));
  };
  const server: Server = createServer((req, res) => {
    const file = path.basename(req.url ?? '/');
    if (!readdirSync(dir).includes(file)) {
      res.writeHead(404).end();
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' }).end(readFileSync(path.join(dir, file)));
  });
  return new Promise<{ url: string; use: typeof use; close: () => void }>((resolve) =>
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address() as { port: number };
      resolve({
        url: `http://127.0.0.1:${addr.port}`,
        use,
        close: () => server.close(),
      });
    }),
  );
}

test('announced → follow → open → tampered keeps the last good state', async ({ page }) => {
  const feed = await feedServer();
  feed.use('us-tx.announced.json');
  const server = await startServer({
    demo: true,
    env: {
      HEARTH_FEEDS_URL: feed.url,
      HEARTH_FEEDS_PUBLIC_KEY: readFileSync(path.join(feeds, 'test.pub'), 'utf8').trim(),
    },
  });
  try {
    await signInDemo(page, server);
    await page.goto(`${server.url}/compliance`);
    const card = page.getByRole('region', {
      name: /Texas Education Freedom Accounts · 2027–28 application/,
    });
    await card.getByRole('button', { name: 'Check sources now' }).click();
    await expect(card.getByText('Announced', { exact: true })).toBeVisible();
    await expect(
      card.getByText('Opens Wed, Feb 3, 2027, 9:00 a.m. CT · closes Tue, Mar 30, 11:59 p.m. CT'),
    ).toBeVisible();
    await expect(card.getByTestId('window-band')).toHaveClass(/official/);
    await expect(card.getByText('Program feed us-tx/tefa · signature verified')).toBeVisible();

    // Follow: the opening is on the calendar (together lane, program source).
    await card.getByRole('button', { name: 'Add projected window to calendar' }).click();
    await expect(card.getByRole('button', { name: 'On your calendar' })).toHaveAttribute('aria-pressed', 'true');
    await expect(card.getByText('Opening and closing are on your calendar with reminders.')).toBeVisible();
    const blocks = await api<{ title: string; source: string; together: boolean }[]>(page, 'schedule.listRange', {
      from: '2027-02-01T00:00:00Z',
      to: '2027-02-08T00:00:00Z',
    });
    const opening = blocks.find((b) => b.title === 'Texas Education Freedom Accounts opens');
    expect(opening?.source).toBe('program');
    expect(opening?.together).toBe(true);

    // The window opens: the countdown shows.
    feed.use('us-tx.open.json');
    await card.getByRole('button', { name: 'Check sources now' }).click();
    await expect(card.getByText('Open now', { exact: true })).toBeVisible();
    await expect(card.getByText(/Applications are open · closes in \d+ days/)).toBeVisible();

    // A tampered file is refused: the open state stays and the error is shown with the sources.
    feed.use('us-tx.tampered.json', 'us-tx.valid.json');
    await card.getByRole('button', { name: 'Check sources now' }).click();
    await expect(card.getByText(/Last check failed: The feed signature does not match/)).toBeVisible();
    await expect(card.getByText('Open now', { exact: true })).toBeVisible();
  } finally {
    stopServer(server);
    feed.close();
  }
});
