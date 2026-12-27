# Arranging overview pages

Turn the mouse wheel to scroll down. If a page is wider than the window,
drag the bottom scrollbar or hold Shift and turn the mouse wheel. With
the scrollbar focused, use Left and Right to scroll or Home and End to
reach either edge.

## The lock

Unlock the padlock beside a page to edit it. Choose **Done** to lock it
and use its controls. Blank pages start unlocked. Device pages start locked.

**There is no undo.** Before deleting or replacing anything, choose
**Copy Page** and paste into a new blank page, or export the page.

Use the side panel to add an element and choose its value. Set the grid
there or override it under **Place** for one element. The grid starts at 5 pixels. Turn off
snapping for single pixels.

| Task | Mouse or keyboard |
|---|---|
| Select | Click or use Tab then Space or Return. Drag a frame from empty space to select everything it touches. Click empty space to clear. |
| Change a selection | Hold Ctrl or Shift to toggle one element or add a frame. The panel shows the last selection. |
| Move | Drag the group or tap an arrow for one step. The element under the pointer snaps and the rest keep their spacing. |
| Resize | Drag an edge or corner. Shift+arrow resizes the focused element from its top left. |
| Copy | Ctrl+C, then Ctrl+V on any page. Each paste shifts the copies 5 pixels right and down. Ctrl+D duplicates one step away. |
| Stack | Right-click or use Menu or Shift+F10. Move one layer or all the way forward or back. Esc closes the menu. |
| Delete | Delete removes the selection without asking. |

If focus is outside the selection, an arrow, Shift+arrow or Delete
first selects only the focused element. Zoom out with Ctrl+mouse wheel.

Choose **Open this page at start** for one page. Otherwise the window
forgets the last page. Under **Settings → Edit menu order**, move pages
and devices within their sections. Each move saves immediately.

## The device's starting page

| Device | First page | Add another |
|---|---|---|
| OCTO | First connection with no saved pages. Follows the OCTO in this window. | Settings |
| QUADRO | First USB readings per controller | System |
| aquaero 5 or 6 | First local reading per controller. Several pages can update together. | System on each reporting controller |
| D5 NEXT, aquaero 4, both aquastream models, poweradjust 3, AMPINEL, farbwerk USB, high flow USB, mps flow and LEAKSHIELD | First USB readings per device | System |
| high flow NEXT and farbwerk 360 | Once per serial. Live Linux readings take priority, otherwise USB. Saved pages keep their source. | System. **Add Overview Page** uses USB readings, or Linux if there are none. With both, **Add Linux Overview Page** adds the other. |
| Generic MPS flow meter or meter without a serial | By hand only. Check Linux supplies flow and both temperature inputs. | System |

Match the short code under **This computer**. For an aquaero Fan card,
choose a fan or aquabus pump speed from that controller’s coded folder.
The pump card shows available current and voltage. Cards follow the serial
number or, without one, the USB port. For a farbwerk 360 without a serial,
add a Linux page by hand. A dash means no reading. Deleting a starting page
prevents automatic recreation.

## Page files

**Import Page replaces** the elements, name and grid. **Import Items**
adds elements in their saved positions. **Export Selected** keeps those
positions.

If you switch or edit pages while choosing a file, Coldplate cancels
the import. Select the page you want and import the file again.

Check the import notice and each source. Input values and virtual sensors
can have different IDs elsewhere. Coldplate tries names before IDs.
XML strips invalid characters from names, which can leave only the ID.

- A `.page` file includes a `ColdplateElement` for each item. Other
  software may ignore it. Without it, choose saved charts again and
  expect fans and drawings as simple labels and readings. A bar and a
  chart's area then take only the first colour of the list, blue without
  one. Axis numbers take the axis colour, not the font colour.
- Coldplate limits numbers to supported ranges. Drawings lose levels
  beyond 32, including in older `.coldplate-page.json` files.
  Unsupported layout code, recursive templates and missing sources
  appear in the count. One unit is one logical pixel. Desktop scaling
  changes the apparent size.

## The page on the desktop

Toggle the monitor symbol to show or remove a locked page. It stays live
while the main window is hidden and returns next start. Quitting closes it.

**Clicks can activate hidden icons**, including right-clicks. The page
passes clicks through where supported. On Plasma, it covers the wallpaper.
KWin keeps it below windows and panels on every virtual desktop.
It moves temporarily if the screen goes off. Elsewhere the desktop
places a frameless window.
