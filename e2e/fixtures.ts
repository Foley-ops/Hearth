// Each test gets its own hearth-server on a random port with a fresh data directory.
import { test as base, expect, type Page } from '@playwright/test';
import { spawn, spawnSync, type ChildProcess } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
export const root = path.resolve(here, '..');
const exe = process.platform === 'win32' ? '.exe' : '';
export const serverBin = path.join(root, 'target', 'debug', `hearth-server${exe}`);
export const cliBin = path.join(root, 'target', 'debug', `hearth-cli${exe}`);

export interface HearthServer {
  url: string;
  dataDir: string;
  env: Record<string, string>;
  proc: ChildProcess;
}

export async function startServer(opts: { demo?: boolean; env?: Record<string, string> } = {}): Promise<HearthServer> {
  const dataDir = mkdtempSync(path.join(tmpdir(), 'hearth-e2e-'));
  if (opts.demo) {
    const r = spawnSync(cliBin, ['seed', '--demo', '--data-dir', dataDir], { encoding: 'utf8' });
    if (r.status !== 0) throw new Error(`seed failed: ${r.stderr}`);
  }
  const env: Record<string, string> = {
    ...(process.env as Record<string, string>),
    HEARTH_STORAGE_DATA_DIR: dataDir,
    HEARTH_SERVER_BIND: '127.0.0.1',
    HEARTH_SERVER_PORT: '0',
    HEARTH_WEB_DIR: path.join(root, 'web', 'dist'),
    RUST_LOG: 'info',
    ...(opts.env ?? {}),
  };
  const proc = spawn(serverBin, [], { env, stdio: ['ignore', 'pipe', 'pipe'] });
  const url = await new Promise<string>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('server did not start')), 30_000);
    const onData = (buf: Buffer) => {
      const m = /listening on (http:\/\/[\d.:]+)/.exec(buf.toString());
      if (m) {
        clearTimeout(timer);
        resolve(m[1]);
      }
    };
    proc.stderr?.on('data', onData);
    proc.stdout?.on('data', onData);
    proc.on('exit', (code) => reject(new Error(`server exited early (${code})`)));
  });
  return { url, dataDir, env, proc };
}

export function stopServer(s: HearthServer) {
  s.proc.kill();
  try {
    rmSync(s.dataDir, { recursive: true, force: true });
  } catch {
    // Windows may still hold the database file briefly; the OS temp folder is cleaned anyway.
  }
}

type Fixtures = { server: HearthServer; demo: boolean; serverEnv: Record<string, string> };

export const test = base.extend<Fixtures>({
  demo: [false, { option: true }],
  serverEnv: [{}, { option: true }],
  server: async ({ demo, serverEnv }, use) => {
    const s = await startServer({ demo, env: serverEnv });
    await use(s);
    stopServer(s);
  },
});

export { expect };

/** Sign in as the demo guardian. */
export async function signInDemo(page: Page, server: HearthServer) {
  await page.goto(`${server.url}/login`);
  await page.getByLabel('Login').fill('demo');
  await page.getByLabel('Password').fill('demo-password');
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('navigation', { name: 'Main' })).toBeVisible();
}

/** Call a command from inside the signed-in page (uses the session cookie and CSRF token). */
export async function api<T = unknown>(page: Page, command: string, payload: unknown): Promise<T> {
  return page.evaluate(
    async ({ command, payload }) => {
      const st = await fetch('/api/auth.status', { method: 'POST', body: '{}', headers: { 'Content-Type': 'application/json' } }).then((r) => r.json());
      const r = await fetch('/api/' + command, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': st.me.csrfToken },
        body: JSON.stringify(payload),
      });
      if (!r.ok) throw new Error(command + ' failed: ' + (await r.text()));
      return r.json();
    },
    { command, payload },
  ) as Promise<T>;
}
