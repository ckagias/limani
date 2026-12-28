// The window in the genie loop, in the drawing's own pixels. Genie.astro draws it at rest, as text the
// browser renders sharply, and genie.ts draws the same onto a canvas to pour it.
export const [W, H] = [1200, 800];
export const [left, top, wide, tall] = [230, 60, 740, 470];
export const title = 'Itinerary.txt';
export const lines = ['Trip to the coast', '', 'Friday', 'Leave after lunch', 'Pick up the tickets', '', 'Saturday', 'Lighthouse walk in the morning', 'Fish by the harbour'];
/** Where line `i` of the text stands. */
export const lineAt = (i: number): [number, number] => [34, 90 + i * 42];
/** The minimize, maximize and close buttons. */
export const buttons = `M${wide - 118} 22h12M${wide - 72} 16h12v12h-12zM${wide - 28} 16l12 12M${wide - 16} 16l-12 12`;
