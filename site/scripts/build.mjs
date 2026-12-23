// astro build. On a Windows drive under WSL, reading the packages alone takes over half a minute,
// so there the build runs in a copy on the Linux disk and the result is copied back. Each OUT_DIR
// has its own copy, so several terminals can build at once.
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';

function run(cmd, args, cwd) {
  const { status } = spawnSync(cmd, args, { cwd, stdio: 'inherit' });
  if (status !== 0) process.exit(status ?? 1);
}

const here = process.cwd();
const out = process.env.OUT_DIR || 'dist';

if (process.platform !== 'linux' || !here.startsWith('/mnt/')) {
  run('npx', ['astro', 'build'], here);
} else {
  const copy = join(homedir(), '.cache/limani-site', out);
  const site = join(copy, 'site');
  mkdirSync(site, { recursive: true });
  run('rsync', ['-a', '--delete', '../docs', '../assets', '../Cargo.toml', '../CHANGELOG.md', copy], here);
  run('rsync', ['-a', '--delete', '--exclude=/node_modules', '--exclude=/dist*', '--exclude=/.astro', '--exclude=/shots', './', site], here);

  const lock = join(site, 'package-lock.json');
  const installed = join(site, 'node_modules/.installed-lock');
  if (!existsSync(installed) || !readFileSync(installed).equals(readFileSync(lock))) {
    run('npm', ['ci', '--prefer-offline', '--no-audit', '--no-fund'], site);
    copyFileSync(lock, installed);
  }

  run('npx', ['astro', 'build'], site);
  run('rsync', ['-a', '--delete', `${out}/`, join(here, out)], site);
}
