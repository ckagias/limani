// Where everything in the three menu bar pictures stands, in the app's own pixels, as ../../../../src
// lays it out at 100%. render.mjs draws the glass from the same numbers the components use.
// Each picture is a 420x640 piece of a 1920x1080 screen: the menu at its left, the others at its right.

export const W = 420;
export const H = 640;
export const RIGHT = 1500; // where the right-hand pieces start on the screen
export const BAR = 28;

// Text as the app sets it: DirectWrite centres a line in a box 1.45 times the size tall
export const LINE = { 10: 11.6, 11: 12.55, 12: 14, 12.5: 14.7, 13: 14.9, 24: 27.4, 30: 34.4 };

// The system menu (menu.rs): rows 22 tall, rules 9, 5 of room around
export const MENU = { x: 9, y: 28, w: 262, pad: 5, r: 10 };
const items = [
  ['computer', 'About This PC'],
  null,
  ['gear', 'System Settings…', 'Win+I'],
  ['store', 'Microsoft Store'],
  ['anchor', 'Limani Settings…'],
  ['activity', 'Task Manager…', 'Ctrl+Shift+Esc'],
  null,
  ['clock', 'Recent Items', null, true],
  null,
  ['quit', 'Force Quit…', 'Ctrl+Alt+Esc'],
  null,
  ['moon', 'Sleep'],
  ['restart', 'Restart…'],
  ['power', 'Shut Down…'],
  null,
  ['lock', 'Lock Screen', 'Win+L'],
  ['person', 'Log Out Alex Morgan…'],
];
let top = MENU.y + MENU.pad;
export const rows = items.map((item) => {
  const row = { item, y: top, h: item ? 22 : 9 };
  top += row.h;
  return row;
});
MENU.h = top + MENU.pad - MENU.y;

// Control Center (control.rs): a grid of round buttons 64 across, 12 apart, sliders 62 tall
const col = (i) => 112 + i * 76;
const row = (i) => 45 + i * 76;
const tile = (id, c, r, w = 64, h = 64, radius = 32) => ({ id, x: col(c), y: row(r), w, h, r: radius });
const slider = (id, i) => ({ id, x: col(0), y: 349 + i * 74, w: 292, h: 62, r: 22 });
export const editWidth = (words) => words + 22;
export const cc = (editText) => {
  const narrow = editWidth(editText);
  const edit = (id, y) => ({ id, x: 80 + Math.round(20 + (316 - narrow) / 2), y, w: narrow, h: 23, r: 11.5 });
  return [
    tile('wifi', 0, 0, 140),
    tile('music', 2, 0, 140, 140, 22),
    tile('bluetooth', 0, 1, 140),
    tile('nearby', 0, 2, 140),
    tile('task', 2, 2),
    tile('mirror', 3, 2),
    tile('dark', 0, 3),
    tile('shot', 1, 3),
    tile('focus', 2, 3, 140),
    slider('left', 0),
    slider('main', 1),
    slider('sound', 2),
    edit('edit', 571),
    // As it opens, before the screens' brightness has been read
    slider('soundEarly', 0),
    edit('editEarly', 423),
  ];
};

// Notification Center (notifications.rs): cards 173 square, 10 apart
export const nc = (editText) => {
  const narrow = editWidth(editText);
  const card = (id, i, j) => ({ id, x: 56 + i * 183, y: 36 + j * 183, w: 173, h: 173, r: 18 });
  return [
    card('system', 0, 0),
    card('storage', 1, 0),
    card('calendar', 0, 1),
    card('clockCard', 1, 1),
    { id: 'widgets', x: 32 + Math.round(24 + (356 - narrow) / 2), y: 402, w: narrow, h: 23, r: 11.5 },
  ];
};
