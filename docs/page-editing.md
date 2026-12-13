# Arranging overview pages

How an overview page is arranged, kept, passed on and put on the desktop.

## The lock

Every page has a lock, the padlock next to its name in the navigation.

| State | The page |
| --- | --- |
| Locked | Is only looked at: its controls work, and a click on an element does nothing else |
| Unlocked | Shows its grid and a side panel; its elements are moved, sized, stacked, copied and removed instead of used |

Each page keeps its lock in `pages.json`. A new blank page starts unlocked.
Starting pages for devices open locked. Choose Done in the side panel to
lock a page. Pages on the desktop stay locked there.

## The grid

| Setting | Where | Effect |
| --- | --- | --- |
| The page's grid | Side panel; 5 pixels to begin with | A line is drawn every twenty steps. New elements take the page's grid; changing it changes every element that has it |
| An element's grid | "Place" in the element's settings | Its own; kept when the page's grid changes |
| "Snap to the grid" | "Place" in the element's settings | On: the element lands on its grid when moved, sized or placed in its settings. Off: it moves and sizes by whole pixels |

## Choosing elements

| How | What is selected |
| --- | --- |
| A click on an element | That element |
| Ctrl or Shift and a click | The element is added, or taken out again |
| A frame drawn on an empty spot | Every element the frame touches, partly covered ones too |
| Ctrl or Shift and a frame | Those elements are added |
| A click on an empty spot | Nothing |
| Tab | The next element takes the keyboard focus |
| Space or Return | The focused element |
| Ctrl or Shift and Space or Return | The focused element is added, or taken out again |

The settings panel shows the element chosen last. An arrow key, Shift and
an arrow key, or Delete on a focused element that is not selected first
selects it alone.

## Moving, sizing, copying and stacking

| How | What happens |
| --- | --- |
| Drag | All selected elements move; the one under the pointer lands on its grid, the others keep their distance to it. A drag of 53 by 137 pixels on a grid of 5 lands 55 by 135 further |
| Arrow keys | The selected elements move one grid step, 5 pixels to begin with, or one pixel where an element keeps to no grid |
| Drag an edge or corner of a selected element | It grows or shrinks on that side, the opposite edge staying; never smaller than it can be drawn, never past the page's top or left |
| Shift and an arrow key | The focused element is one grid step wider, narrower, taller or shorter, its top left staying |
| Delete | The selected elements are removed, without a question |
| Copy, Ctrl+C | The selected elements are copied |
| Copy Page | Every element of the page is copied |
| Paste, Ctrl+V | The copies go onto the page being looked at, any page, 5 pixels right of and below where they were, on top of everything, selected. Pasting again puts the next copies 5 pixels further on |
| Duplicate, Ctrl+D | The selected elements are copied on the same page, one grid step right and down |
| Bring to Front, Send to Back | The selected elements go above, or below, everything else |
| Up One Layer, Down One Layer | Each selected element moves one place, past one element that is not selected |

There is no undo. Copy Page and then Paste on an empty new page duplicates a
page.

| Right click on | Menu |
| --- | --- |
| An empty spot of an unlocked page | Paste, Copy Page, Export Page, Import Page, Import Items |
| An element | Copy, Paste, Duplicate, Bring to Front, Up One Layer, Down One Layer, Send to Back, Export Selected, Import Items, Delete |

The Menu key or Shift+F10 opens the focused element's menu, or the page's
when no element has the focus. Tab moves through it; Esc closes it.

## Adding elements

An element is added from the side panel: a kind, then a value. It goes to the
first free place, searched along rows of 110 pixels from the top left, so it
covers nothing. On a full page it goes to (10, 10).

| Kind | Size |
| --- | --- |
| Text tile | 210 by 100 |
| Chart | 430 by 210 |
| Ring | 190 by 190 |
| Log chart | 400 by 250 |

## Dials and rings

Angles are whole degrees; decimals are rounded.

| | Needle gauge | Ring |
| --- | --- | --- |
| Range | 60 to 180 degrees | 50 degrees to a full turn |
| The angle field | Refuses a number outside the range | Refuses less than 50; takes more than a full turn as a full turn |
| Read from a file | Brought into range | 0 degrees becomes 50; 720 a full turn, keeping its track all the way round |

## Chart axes

A chart's value axis spans at least 0.01, or a millionth of a millionth of
its values when they are larger. A narrower range, from a file or from
steady readings, is drawn that wide. The page keeps the range as written.

## The page itself

An unlocked page's side panel has the page's name and grid size, and
"Open this page at start". Its buttons are "Delete Page", "Import…",
"Export…", "Done", "Copy Page" and "Paste".

"Open this page at start" is on for at most one page, written to
`pages.json` at once. The window opens on that page. Without it the window
opens with no page chosen; the last page looked at is not remembered. The
starting page made for a new device does not have it, and neither do pages
kept by older versions. A window with no page to open shows why no OCTO
can be used, as the OCTO pages do. It does so when no OCTO is connected
and no other device is found, or when access is refused. Otherwise it asks
to choose a page on the left. The page on the desktop comes back by itself
either way.

Each time Coldplate reads `pages.json`, it brings each page's grid size into
range. It reads the elements' numbers as in a `ColdplateElement` entry (see
[Page files](#page-files)), but a drawing there keeps all its levels.

## The order of the pages

Choose “Edit menu order” in Settings. Use the arrows to reorder overview
pages or devices within their sections. Choose “Done” or another section
to finish.

Each move saves the page order in `pages.json` or the device order in
`ui.json`. Disconnected devices keep their order after connected ones.
For high flow USB, mps and farbwerk, the key includes the product ID.
If two models share a serial, the other model takes the old serial-only place.

For aquaero 4, aquaduct, tubemeter and multiswitch the order follows the
USB port and product ID. Set any previous order again after upgrading.

## The device's starting page

| Device | When the page appears | How to make another |
| --- | --- | --- |
| OCTO | On the first start with no saved pages, once an OCTO connects | Settings → Add an OCTO Overview Page. An OCTO seen before can be unplugged. |
| aquaero 5 and 6 | Once per controller with a live local reading. The page shows four fan speeds, four output levels, two flows and eight temperature inputs. It shows dashes while another controller is in use. | On the controller being read, choose Device Details → Add Overview Page. |
| QUADRO | Once per controller when its USB readings arrive. Each page shows four temperatures, flow, supply voltage, the active profile and four fans. | On that QUADRO, choose System → Add Overview Page. |
| D5 NEXT | Once per pump when USB readings arrive. The page shows coolant temperature, flow, pump and fan speeds, both supplies, power-ups and the alarm word. | On that pump, choose Device Details → Add Overview Page. |
| aquastream ULTIMATE | Once per pump when USB readings arrive. The page shows coolant and external temperatures, flow, pressure, pump and fan speeds and firmware. | On that pump, choose Device Details → Add Overview Page. |
| aquastream XT | Once per pump when USB readings arrive. The page charts coolant and external temperatures and both speeds. It shows fan controller temperature, maximum pump speed and firmware below. | On that pump, choose Device Details → Add Overview Page. |
| poweradjust 3 | Once per controller when USB readings arrive. The page charts external temperature, flow and fan speed. It shows voltage, current, controller temperature and firmware. | On that controller, choose Device Details → Add Overview Page. |
| farbwerk USB | Once per controller when USB readings arrive. The page charts four temperatures. A row of red, green and blue bars shows each output. Firmware appears below. | Choose Device Details → Add Overview Page. |
| high flow USB and mps flow | Once per meter when USB readings arrive. The page charts flow and both temperatures. It shows firmware below. | On that meter, choose Device Details → Add Overview Page. |
| high flow NEXT | Once per serial number. Coldplate uses Linux if its readings are live, otherwise USB. Both pages chart flow and both temperatures. USB adds the second flow, both voltages and firmware. Water quality, conductivity and power appear below where available. | In Device Details choose Add USB Overview Page or Add Linux Overview Page. Saved pages keep their source. Without a serial number, add the Linux page by hand. |
| farbwerk 360 | Once per serial number. Coldplate uses Linux if a temperature is live, otherwise USB. Both pages chart four inputs. Disconnected probes leave gaps. USB adds firmware. | In Device Details choose Add USB Overview Page or Add Linux Overview Page. Saved pages keep their source. Without a serial number, add the Linux page by hand. |
| Linux readings for an MPS or a meter without a serial number | Only on request. The page charts the three Linux readings. | If you have a flow meter, choose Device Details → Add Linux Overview Page. |
| LEAKSHIELD | Once per device when USB readings arrive. The page shows pressure, limits, fill level, volumes, rates of change, both temperatures and the speed and flow received. | On that LEAKSHIELD, choose Device Details → Add Overview Page. |

A new copy goes at the end of the list. If the name is taken, Coldplate
adds a number. The page chosen to open at start stays the same.

The OCTO page uses `octo/…` values. Coldplate serves one OCTO.
For the other devices, match the short code on the page to the folder
under This computer. Cards follow the serial number or, without one, the USB port.
`pages.json` remembers which devices have had a starting page.
Deleting a page leaves it deleted.

On any page, choose Fan and then a fan speed from an OCTO, QUADRO,
poweradjust 3, D5 NEXT or either aquastream. On the pumps you can also choose pump
speed. The card shows speed history, current, voltage, power and output
percentage where available. The poweradjust 3 lacks power and output
percentage. The aquastream ULTIMATE lacks output percentage. The XT
reports it for the fan only. The XT estimates pump current and lacks fan
current and both power readings.
Unavailable values show dashes. If the page extends beyond the window,
zoom out with Ctrl and the mouse wheel.

## Page files

Pages are exported as page files (`.page`): XML with the page's name, its
grid size and one item per element. An item has the element's place, size,
stacking order, opacity, grid, value and its kind's settings, under that
format's names. The page's name and `FallbackName` lose the characters
XML cannot hold. Those are control characters other than tab and line
ends, and U+FFFE and U+FFFF. A value whose name held one is found only
by its ID.

| Coldplate element | Item in the file |
| --- | --- |
| Value | Detailed data |
| Ring | Gauge |
| Number | Single value |
| Name | Name |
| Saved chart | Log data chart |
| Control | Input control |
| Fan, drawing | Layout code showing the value's name and reading (the format has no such kind) |

Every setting the format has a place for is written. A page read back
without the `ColdplateElement` entry so looks the same, but a saved chart
has to be chosen again.

| Case | What happens |
| --- | --- |
| Input value or virtual sensor | Its ID is valid only on the computer it was made on, so its name goes along too (`FallbackName`). A name element shows that while the value is missing. On import the value is found by the file's names, then by its ID; the notice after the import counts those found neither way |
| `ColdplateElement` | Every item also carries the whole element as Coldplate keeps it, read first. A page exported here comes back exactly, its numbers brought into the ranges the window draws and edits. Other software that reads page files is expected to pass over it; this was not tried |
| "Export Selected" | Writes only the selected elements, at their places on the page |
| "Import Page" | Replaces the page's elements with the file's and takes the file's name and grid size |
| "Import Items" | Adds the file's elements at their places in it; the page's name stays |
| `.coldplate-page.json` | Older Coldplate exports, still read. Their numbers, a drawing's gradients and grid tracks included, are read as in a `ColdplateElement` entry |
| Layout code | Coldplate takes a value's decimals from the format in its binding, or from `ConverterParameter` of its `MultiBinding`: 0 to 6, more taken as 6. Decimals it cannot read, a `DataTrigger` value of NaN or infinity, a `ContentTemplate` that leads back to itself, lies more than 8 templates deep or comes after the first 256 in one element's layout code, a `MultiBinding` with a converter other than `UnitConverter`, and other parts Coldplate leaves out are counted in the notice |
| Depth | A drawing keeps at most 32 levels, and levels inside templates count. Deeper parts are left out and counted in the notice, from layout code, a `ColdplateElement` entry or a `.coldplate-page.json` |
| Scale | One unit of the file is one logical pixel of the page, which grows with the desktop's scale. A page made at 200 % looks half as large unscaled; the notice after an import says so |

## The page on the desktop

The monitor symbol next to a page puts it on the desktop, behind every
window, and takes it off again. It is a window of its own (see
[architecture.md](architecture.md#the-desktop-is-asked-not-assumed)):

| | The desktop page |
| --- | --- |
| Input | None: its input region (on X11, input shape) is empty, so clicks, right clicks included, reach the desktop below. Where the window system refuses that, a line on standard error says so |
| On KDE Plasma | A KWin script keeps it below other windows, out of the task bar and window switcher, on every virtual desktop. It covers the whole screen at one pixel per unit, its top left corner the screen's; panels stay above it. It follows that screen's resolution and scale. While that screen is off, it covers another one and goes back when the screen returns |
| Elsewhere | A frameless window placed by the compositor's own rules |
| Ground | The page's own, opaque. On KDE Plasma it covers the wallpaper and desktop icons, and a click on it reaches what lies hidden below, an icon included |
| Lifetime | It shows live values while the main window is hidden and goes when Coldplate quits. Which page is on the desktop is kept and put back at the next start |

While a page is on the desktop, the main window shows a notice in its place,
with a button that takes it off.
