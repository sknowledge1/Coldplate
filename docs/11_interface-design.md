# Designing the interface

These rules cover the window, the web page and the device collector.
Apply them to what you add or change, without being asked.

The [Windows software and KDE come first](../CONTRIBUTING.md#looks-words-and-keys).
These rules decide what those two leave open. Texts are Coldplate's own, so
word them by these rules everywhere. No rule here removes a value, control
or hint that the Windows page shows, even a repeated one. Shorten the hint
instead.

## Keep on the page

Keep a warning or status visible while it applies if it concerns:

- a pump, an alarm, fallback power, USB current or an output that can get 0 %
- a lost connection or a shutdown
- why a fan or pump runs at its present speed, such as a start boost
- settings or data that will be lost
- a change that failed or is unconfirmed, and what to do next
- a write untested on real hardware or a value of uncertain meaning
- passwords, open ports or data that leaves the computer

Shorten it, but never move it into a tooltip. Keep review and confirmation
steps, which may repeat a warning. On the web page, the question before the
first untested write is enough.

## Text

- Delete what a user can act without. Move a fact worth keeping to the
  [user guide](01_user-guide.md).
- Put a helpful explanation in a tooltip: a `HelpButton` beside the label in
  the window, the label's `hint` on the web page. The collector has no
  tooltips, so keep a short line there.
- Say each thing once per page.
- Use one name for one thing in the window, web page and guide.
- Show no protocol terms or raw values, unless a value has no known meaning.
  Show a command only if the user must run it.
- Give a field one label. Add a line below it only for an error or a
  warning that must stay.
- Write plain, literal sentences. No slogans, and no "X, not Y".
- Name the action on a button: "Export Settings", not "OK". An icon button
  carries that name in its tooltip.
- No small heading above a title, no "01", no capitals for emphasis.
- Never join words with separators such as `·`, `|` or `•`. Give each its own
  place in the layout, or use a comma where there is only one line.

## Less on the page

- Leave out counts, times and totals nobody acts on.
- Hide a section that does not apply. Pages Coldplate still lacks stay
  listed in grey.
- Offer a button on an empty page only if it helps get what is missing.
  "Allow Access" and "Ask for This Page" do.
- Separate groups with space before you add a border. Add no border inside
  another.
- Use a badge only for an exception the user must notice.
- Use colour only for meaning, or to tell fans, sensors and profiles apart.
- No glows, pulsing dots, decorative gradients or icons, and no coloured
  bar on the left of a box.
- Pick an icon that shows what it stands for. Use the same one for the same
  thing.

## Layout and behaviour

- Put related things close together and each control beside what it changes.
- Align edges and give neighbouring controls the same size.
- Use the free width before you wrap or shorten a text.
- Nothing moves on hover, selection or loading. Never change the font weight
  to show a selection.
- Never open a dialog from a dialog.
- Reuse an existing part. The window's are in
  [`widgets.slint`](../crates/coldplate-ui/ui/widgets.slint).
- Make the same change on every device page that shares the pattern.
- Draw measured lines straight between readings and mark a lone reading.
  Break the line at a gap unless the chart's setting joins it.

On the web page:

- Keep the open view in the address.
- While it loads, show one placeholder with the final layout.
- Let one thing per view stand out.
- Fill a button only in a question or where it finishes a task.
