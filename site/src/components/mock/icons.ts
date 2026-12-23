// Built-in Windows apps' own icons, 256 px. The ones the demo already has come from its folder.
import explorer from '../demo/icons/explorer.webp';
import notepad from '../demo/icons/notepad.webp';
import photos from '../demo/icons/photos.webp';
import media from '../demo/icons/media-player.webp';
import terminal from '../demo/icons/terminal.webp';
import settings from '../demo/icons/windows-settings.webp';
import downloads from '../demo/icons/downloads.webp';
import bin from '../demo/icons/recycle-bin.webp';
import calculator from './icons/calculator.webp';
import camera from './icons/camera.webp';
import charmap from './icons/character-map.webp';
import cmd from './icons/command-prompt.webp';
import services from './icons/component-services.webp';
import management from './icons/computer-management.webp';
import control from './icons/control-panel.webp';
import defragment from './icons/defragment.webp';
import cleanup from './icons/disk-cleanup.webp';
import edge from './icons/edge.webp';
import events from './icons/event-viewer.webp';
import paint from './icons/paint.webp';
import store from './icons/store.webp';

export const icons = {
  explorer,
  notepad,
  photos,
  media,
  terminal,
  settings,
  downloads,
  bin,
  calculator,
  camera,
  charmap,
  cmd,
  services,
  management,
  control,
  defragment,
  cleanup,
  edge,
  events,
  paint,
  store,
};
export type IconName = keyof typeof icons;
