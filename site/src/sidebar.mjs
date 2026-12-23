// The docs in the order somebody needs them: get it running, use it, change it, check it.
const pages = (...slugs) => slugs.map((s) => `docs/${s}`);

export const sidebar = [
  { label: 'Start here', items: ['docs', ...pages('install', 'first-run', 'update-uninstall')] },
  {
    label: 'The desktop',
    items: pages('dock', 'menu-bar', 'control-center', 'notification-center', 'apps'),
  },
  { label: 'Finding things', items: pages('spotlight', 'clipboard-history', 'quick-look') },
  {
    label: 'Windows and the pointer',
    items: pages('app-switcher', 'screenshots', 'hot-corners', 'find-the-pointer'),
  },
  { label: 'Looks', items: pages('glass', 'buddy', 'seasons') },
  { label: 'Reference', items: pages('shortcuts', 'settings', 'known-limitations') },
  { label: 'Before you trust it', items: pages('questions', 'privacy', 'code-signing-policy', 'memory') },
  { label: 'Project', items: pages('building') },
];
