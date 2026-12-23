// How often the setup and the zip have been downloaded, over all releases, asked of GitHub once while
// the site is built. In-app updates download the setup too, so they are counted. null when GitHub
// can't be reached or the total is still below SHOW_FROM: the page then shows no count.
import { repo } from './site';

const SHOW_FROM = 500;

async function count(): Promise<number | null> {
  try {
    let total = 0;
    for (let page = 1; ; page++) {
      const res = await fetch(`${repo.replace('https://github.com/', 'https://api.github.com/repos/')}/releases?per_page=100&page=${page}`, {
        headers: {
          Accept: 'application/vnd.github+json',
          'User-Agent': 'site-build',
          ...(process.env.GITHUB_TOKEN && { Authorization: `Bearer ${process.env.GITHUB_TOKEN}` }),
        },
        signal: AbortSignal.timeout(8000),
      });
      if (!res.ok) return null;
      const releases: { assets: { name: string; download_count: number }[] }[] = await res.json();
      for (const { assets } of releases)
        for (const a of assets) if (/^limani-.*(-setup\.exe|\.zip)$/.test(a.name)) total += a.download_count;
      if (releases.length < 100) return total >= SHOW_FROM ? total : null;
    }
  } catch {
    return null;
  }
}

let asked: Promise<number | null> | undefined;
export const downloads = () => (asked ??= count());
