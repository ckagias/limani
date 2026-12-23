// Builds the site, then follows every internal link, picture and #anchor in it, the files its styles
// load, and links to files in this repository on GitHub.
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';

const out = process.env.OUT_DIR || 'dist';
const base = '/limani/';

const build = spawnSync('node', ['scripts/build.mjs'], { stdio: 'inherit' });
if (build.status !== 0) process.exit(build.status ?? 1);

const files = readdirSync(out, { recursive: true }).map(String).filter((f) => f.endsWith('.html'));
const read = (f) => readFileSync(join(out, f), 'utf8').replace(/<!--[\s\S]*?-->/g, '');
const pages = new Map(files.map((f) => [f.replaceAll('\\', '/'), read(f)]));
const ids = new Map([...pages].map(([f, html]) => [f, new Set([...html.matchAll(/\sid="?([^"\s>]+)/g)].map((m) => m[1]))]));

const problems = [];
let count = 0;
for (const [file, html] of pages) {
  const here = new URL(base + file.replace(/index\.html$/, ''), 'http://site');
  // A 404 page is served from any address, so the one it names for itself isn't a real page
  const body = file === '404.html' ? html.replace(/<link rel="canonical"[^>]*>/, '') : html;
  const links = [...body.matchAll(/\s(?:href|src|poster)=(?:"([^"]*)"|'([^']*)'|([^\s>]+))/g)].map((m) => m[1] ?? m[2] ?? m[3]);
  for (const m of body.matchAll(/\ssrcset="([^"]*)"/g)) links.push(...m[1].split(/,\s+/).map((s) => s.trim().split(/\s+/)[0]));
  for (const raw of new Set(links)) {
    const link = raw.replaceAll('&amp;', '&').replaceAll('&#38;', '&');
    if (/^(mailto|data|javascript|blob):/.test(link)) continue;
    const to = new URL(link, here);
    // A file in this repository, which should be in the folder above
    const inRepo = to.href.match(/^https:\/\/github\.com\/ckagias\/limani\/(?:blob|edit)\/main\/([^?#]+)/);
    if (inRepo) {
      count++;
      if (!existsSync(join('..', decodeURIComponent(inRepo[1])))) problems.push(`${file}: ${link} (no such file in the repository)`);
      continue;
    }
    // The site's own full address counts as internal too
    if (to.origin !== 'http://site' && to.origin !== 'https://ckagias.github.io') continue;
    count++;
    const bad = (why) => problems.push(`${file}: ${link} (${why})`);
    if (!to.pathname.startsWith(base)) {
      bad(`outside ${base}`);
      continue;
    }
    let target = decodeURIComponent(to.pathname.slice(base.length));
    if (target === '' || target.endsWith('/')) target += 'index.html';
    const path = join(out, target);
    if (!existsSync(path) || statSync(path).isDirectory()) bad('nothing there');
    else if (to.hash.length > 1 && ids.has(target) && !ids.get(target).has(decodeURIComponent(to.hash.slice(1)))) bad('no such heading');
  }
}

for (const file of readdirSync(out, { recursive: true }).map(String).filter((f) => /\.(css|html)$/.test(f)))
  for (const [, raw] of readFileSync(join(out, file), 'utf8').matchAll(/url\(["']?(\/[^)"']+)/g)) {
    count++;
    if (!raw.startsWith(base) || !existsSync(join(out, raw.slice(base.length).replace(/[?#].*/, '')))) problems.push(`${file}: ${raw} (nothing there)`);
  }

if (problems.length) {
  console.error(`\n${problems.length} broken links:\n  ${problems.join('\n  ')}`);
  process.exit(1);
}
console.log(`\n${pages.size} pages, ${count} internal links in ${relative('.', out)}, none broken`);
