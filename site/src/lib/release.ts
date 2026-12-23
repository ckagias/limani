// The latest release's files, asked of GitHub once while the site is built. null when GitHub can't
// be reached or its latest release isn't this version: the page then shows no size and no hash.
import { repo, version } from './site';

type File = { size: number; sha256: string | null };

export async function releaseFiles(): Promise<Record<string, File> | null> {
  try {
    const res = await fetch(`${repo.replace('https://github.com/', 'https://api.github.com/repos/')}/releases/latest`, {
      headers: {
        Accept: 'application/vnd.github+json',
        'User-Agent': 'site-build',
        ...(process.env.GITHUB_TOKEN && { Authorization: `Bearer ${process.env.GITHUB_TOKEN}` }),
      },
      signal: AbortSignal.timeout(8000),
    });
    if (!res.ok) return null;
    const { tag_name, assets } = await res.json();
    if (tag_name !== `v${version}`) return null;
    return Object.fromEntries(
      assets.map((a: { name: string; size: number; digest?: string }) => [
        a.name,
        { size: a.size, sha256: a.digest?.replace(/^sha256:/, '') ?? null },
      ]),
    );
  } catch {
    return null;
  }
}

export const megabytes = (bytes: number) => `${(bytes / 1e6).toFixed(1)} MB`;
