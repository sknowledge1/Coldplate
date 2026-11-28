# Arranging overview pages

How an overview page is arranged, kept, passed on and put on the desktop.

## The lock

Every page has a lock, the padlock next to its name in the navigation. A
locked page is only looked at: its controls work, and a click on an element
does nothing else. An unlocked page shows its grid and a side panel, and its
elements are moved, sized, stacked, copied and removed instead of used.

The lock is kept per page in `pages.json`, so a page starts as it was left. A
new page starts unlocked; "Done" in the side panel locks it. The page on the
desktop is never unlocked there.

## The grid

A page's grid size, 5 pixels to begin with, is set in the side panel; a line
is drawn every twenty steps, and new elements take the page's grid. Each
element has a grid of its own and a "Snap to the grid" switch, both under
"Place" in its settings. Changing the page's grid changes every element that
had the page's grid; one with its own keeps it. A snapping element lands on
its grid when moved, sized or placed in its settings; any other moves and
sizes by whole pixels.

## Choosing elements

| How | What is selected |
| --- | --- |
| A click on an element | That element |
| Ctrl or Shift and a click | The element is added, or taken out again |
| A frame drawn on an empty spot | Every element the frame touches, partly covered ones too |
| Ctrl or Shift and a frame | Those elements are added |
| A click on an empty spot | Nothing |

The settings panel shows the element chosen last.

## Moving, sizing, copying and stacking

| How | What happens |
| --- | --- |
| Drag | All selected elements move; the one under the pointer lands on its grid, the others keep their distance to it. A drag of 53 by 137 pixels on a grid of 5 lands 55 by 135 further |
| Arrow keys | The selected elements move one grid step, 5 pixels to begin with, or one pixel where an element keeps to no grid |
| Drag an edge or corner of a selected element | It grows or shrinks on that side, the opposite edge staying; never smaller than it can be drawn, never past the page's top or left |
| Delete | The selected elements are removed, without a question |
| Copy, Ctrl+C | The selected elements are copied |
| Copy page | Every element of the page is copied |
| Paste, Ctrl+V | The copies go onto the page being looked at, any page, 5 pixels right of and below where they were, on top of everything, selected. Pasting again puts the next copies 5 pixels further on |
| Duplicate, Ctrl+D | The selected elements are copied on the same page, one grid step right and down |
| Bring to front, Send to back | The selected elements go above, or below, everything else |
| Up one layer, Down one layer | Each selected element moves one place, past one element that is not selected |

There is no undo. Copy page and then Paste on an empty new page duplicates a
page.

A right click on an empty spot of an unlocked page offers Paste, Copy page,
Export page, Import page and Import items; one on an element offers Copy,
Paste, Duplicate, Bring to front, Up one layer, Down one layer, Send to back,
Export selected, Import items and Delete.

## Adding elements

An element is added from the side panel: a kind, then a value. It goes to the
first free place, searched along rows of 110 pixels from the top left, so it
covers nothing; on a full page, to (10, 10). Its size depends on its kind:
text tile 210 by 100, chart 430 by 210, ring 190 by 190, log chart 400 by
250.

## Dials and rings

A needle gauge spans 60 to 180 degrees, a ring 50 degrees to a full turn, in
whole degrees; decimals are rounded. A needle gauge's angle field refuses a
number outside its range; a ring's refuses less than 50 and takes more than a
full turn as a full turn. An angle read from a page file or an older
`pages.json` is brought into range: a ring of 0 degrees becomes 50, one of
720 a full turn, keeping its track all the way round.

## The page itself

The side panel of an unlocked page has the page's name, "Delete page",
"Import…", "Export…", "Done", "Copy page", "Paste", the grid size and "Open
this page at start".

"Open this page at start" is on for at most one page, written to `pages.json`
at once, and the window opens on that page. Without it the window opens with
no page shown or chosen; the last page looked at is not remembered. The
starting page made for a new device and pages kept by older versions do not
have it, so a new installation opens blank until a page is chosen or given
the switch. The page on the desktop comes back by itself either way.

## The order of the pages

The navigation lists overview pages in their `pages.json` order. "Edit menu
order" in Settings puts it into a sort mode: an up and a down arrow stand
beside every overview page and every device instead of their buttons, and
the page explains this and has a "Done" button; choosing anything else in
the navigation ends the mode too. Pages move among pages, devices among
devices; the sections (overview pages, quick view, data log, the devices,
automation, Coldplate) keep their places. Every move is written at once,
pages to `pages.json`, devices to `ui.json`, where a device that is not
plugged in keeps its place behind those that are.

## The device's starting page

On the first start, with no pages yet, Coldplate adds a starting page for the
device as soon as it is connected. "Make the starting page for the device
again" in Settings adds one more at each press, at the end of the list,
without a question, leaving the others as they are. The first is named after
the device, later ones numbered ("OCTO 2"). The device need not be plugged in
if Coldplate has seen it: the name of the device last connected is kept in
`ui.json`. The elements show the device's values by IDs (`octo/...`) that
name the kind of device, not its serial number; Coldplate serves one OCTO.

## Page files

Pages are exported as page files (`.page`): XML with the page's
name, its grid size and one item per element, each with its place, size,
stacking order, opacity, grid, the value it shows and the settings of its
kind, under that format's names.

| Coldplate element | Item in the file |
| --- | --- |
| Value | Detailed data |
| Ring | Gauge |
| Number | Single value |
| Name | Name |
| Saved chart | Log data chart |
| Control | Input control |
| Fan, drawing | Layout code showing the value's name and reading (the format has no such kind) |

Every setting the format has a place for is written, so a page read back
without the `ColdplateElement` entry (below) looks the same, except that a
saved chart has to be chosen again.

- An input value or virtual sensor has an ID valid only on the computer it was
  made on, so its name goes along too (`FallbackName`); a name element shows
  it while the value is missing. On import such a value is found by the
  file's names, then by its ID; one found neither way is counted in the
  notice after the import.
- Every item also carries the whole element as Coldplate keeps it, in a
  `ColdplateElement` entry that is read first: a page exported here comes back
  exactly, its numbers brought into the ranges the window draws and edits.
  Other software that reads page files is expected to pass over that
  entry; this was not tried.
- "Export selected" writes only the selected elements, at their places on
  the page.
- "Import page" replaces the page's elements with the file's and takes the
  file's name and grid size. "Import items" adds the file's elements at their
  places in it and leaves the name alone.
- Older Coldplate exports (`.coldplate-page.json`) are still read.
- One unit of the file is one logical pixel of the page, which grows with
  the desktop's scale: a page made at 200 % looks half as large unscaled. The
  notice after an import says so.

## The page on the desktop

The monitor symbol next to a page puts it on the desktop, behind every
window, and takes it off again. It is a window of its own:

- It takes no input: its input region (on X11, input shape) is empty, so
  clicks, right clicks included, reach the desktop below. Where the window
  system refuses that, a line on standard error says so.
- On KDE Plasma a KWin script keeps it below other windows, out of the task
  bar and window switcher, on every virtual desktop, and over the whole
  screen, its top left corner the screen's at one pixel per unit; panels stay
  above it. Elsewhere it is a frameless window placed by the compositor's own
  rules.
- Its ground is the page's own and opaque: on KDE Plasma it covers the
  wallpaper and desktop icons, and a click on it reaches what lies hidden
  below, an icon included.
- It keeps showing live values while the main window is hidden and goes when
  Coldplate quits. Which page is on the desktop is kept, and it is put back
  at the next start.

While a page is on the desktop, the main window shows a notice in its place,
with a button that takes it off.
