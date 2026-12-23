// Headless screenshots of the built site at desktop and phone width, in light and dark.
//   npm run shots -- <outdir> [page ...]     pages default to the landing page and two docs pages
// Build first. OUT_DIR picks the build, as it does for `npm run build`.
import { existsSync, mkdirSync, readdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { chromium } from 'playwright';
import { serve } from './serve.mjs';

const [dir, ...asked] = process.argv.slice(2);
if (!dir) {
  console.error('usage: npm run shots -- <outdir> [page ...]');
  process.exit(1);
}
const pages = asked.length ? asked : ['', 'docs/', 'docs/dock/'];
const sizes = { desktop: { width: 1440, height: 900 }, phone: { width: 390, height: 844 } };
const { server, root } = await serve(process.env.OUT_DIR || 'dist');

// Playwright's own browser, or whichever headless one is already on the PC
function browserPath() {
  if (existsSync(chromium.executablePath())) return undefined;
  const cache = join(homedir(), '.cache/ms-playwright');
  const found = existsSync(cache) ? readdirSync(cache).filter((d) => d.startsWith('chromium_headless_shell-')).sort().reverse() : [];
  for (const d of found)
    for (const sub of readdirSync(join(cache, d)))
      for (const name of ['chrome-headless-shell', 'headless_shell']) {
        const exe = join(cache, d, sub, name);
        if (existsSync(exe)) return exe;
      }
}

mkdirSync(dir, { recursive: true });
const browser = await chromium.launch({ executablePath: browserPath() });
let failed = false;
try {
  for (const [name, viewport] of Object.entries(sizes))
    for (const colorScheme of ['light', 'dark']) {
      const context = await browser.newContext({ viewport, colorScheme, deviceScaleFactor: name === 'phone' ? 2 : 1 });
      // The site starts dark whatever the PC prefers, so light has to be picked
      await context.addInitScript((theme) => localStorage.setItem('starlight-theme', theme), colorScheme);
      const shoot = async (p) => {
        const page = await context.newPage();
        page.on('console', (m) => {
          if (m.type() !== 'error') return;
          failed = true;
          console.error(`${p || '/'} ${name} ${colorScheme}: ${m.text()}`);
        });
        page.on('pageerror', (e) => {
          failed = true;
          console.error(`${p || '/'} ${name} ${colorScheme}: ${e}`);
        });
        await page.goto(root + p, { waitUntil: 'networkidle' });
        const file = `${p.replace(/\/$/, '').replaceAll('/', '-') || 'home'}-${name}-${colorScheme}`;
        await page.screenshot({ path: join(dir, `${file}-top.png`) });
        // Pictures load as they're reached, so go through the page once before the full shot
        await page.evaluate(async () => {
          for (let y = 0; y < document.body.scrollHeight; y += 600) {
            scrollTo(0, y);
            await new Promise((r) => setTimeout(r, 60));
          }
          scrollTo(0, 0);
        });
        await page.waitForLoadState('networkidle');
        const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
        if (wide > 0) {
          failed = true;
          console.error(`${file}: ${wide}px wider than the screen`);
        }
        await page.screenshot({ path: join(dir, `${file}.png`), fullPage: true });
        await page.close();
      };
      // Three at a time is quick without loading the PC
      for (let i = 0; i < pages.length; i += 3) await Promise.all(pages.slice(i, i + 3).map(shoot));
      await context.close();
    }
} finally {
  await browser.close();
  server.close();
}
console.log(`Screenshots in ${dir}`);
process.exit(failed ? 1 : 0);
