// The repository's star count, asked of GitHub once while the site is built, never from the
// visitor's browser. null when GitHub can't be reached or says no: the page then shows no count.
import { repo } from './site';

let asked: Promise<number | null> | undefined;

export const stars = () =>
  (asked ??= fetch(repo.replace('https://github.com/', 'https://api.github.com/repos/'), {
    headers: {
      Accept: 'application/vnd.github+json',
      'User-Agent': 'site-build',
      // the publishing workflow's own token, so shared runners aren't turned away by the rate limit
      ...(process.env.GITHUB_TOKEN && { Authorization: `Bearer ${process.env.GITHUB_TOKEN}` }),
    },
    signal: AbortSignal.timeout(8000),
  })
    .then(async (res) => (res.ok ? (await res.json()).stargazers_count : null))
    .then((n) => (Number.isInteger(n) && n > 0 ? n : null))
    .catch(() => null));

export const starsLabel = (n: number) => `${n.toLocaleString('en-US')} ${n === 1 ? 'star' : 'stars'}`;
