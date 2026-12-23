/** What the Dock holds, in order. The last two sit past the divider. */
export const apps = [
  { id: 'files', name: 'File Explorer' },
  { id: 'notes', name: 'Notepad' },
  { id: 'photos', name: 'Photos' },
  { id: 'music', name: 'Media Player' },
  { id: 'terminal', name: 'Terminal' },
  { id: 'settings', name: 'Limani Settings' },
  { id: 'downloads', name: 'Downloads' },
  { id: 'bin', name: 'Recycle Bin' },
];
export const DIVIDER = 6;
export const nameOf = (id: string) => apps.find((a) => a.id === id)?.name ?? 'Desktop';
