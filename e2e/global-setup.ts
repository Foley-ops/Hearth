// Build the server, CLI and web UI once before the e2e run.
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { root } from './fixtures';

function run(cmd: string, args: string[], cwd = root) {
  const r = spawnSync(cmd, args, { cwd, stdio: 'inherit', shell: process.platform === 'win32' });
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')} failed`);
}

export default function globalSetup() {
  run('cargo', ['build', '-p', 'hearth-server', '-p', 'hearth-cli']);
  if (!existsSync(path.join(root, 'web', 'dist', 'index.html'))) run('npm', ['--prefix', 'web', 'run', 'build']);
}
