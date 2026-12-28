# Designing and reviewing the interface

These rules cover the window, the web page and the device collector. The
[Windows software and KDE come first](../CONTRIBUTING.md#looks-words-and-keys): the
rules decide what those leave open. None removes a value, control or hint that the
Windows page shows.

## Keep on the page

Keep a warning or status visible, never only in a tooltip, while it concerns:

- a pump, an alarm, fallback power, USB current or an output that can get 0 %
- a lost connection or a shutdown
- why a fan or pump runs at its present speed
- settings or data that will be lost
- a change that failed or is unconfirmed, and what to do next
- a write untested on real hardware or a value of uncertain meaning
- passwords, open ports or data that leaves the computer

Keep review and confirmation steps. On the web page, the question before the first
untested write is enough.

## Clear to read and click

- Give one thing one name everywhere. Name the action on a button: "Export Settings",
  not "OK".
- Label every field. Show no raw values unless the user needs them.
- Put each control beside what it changes. Use the free width before you wrap or
  shorten a text.
- Nothing moves on hover, selection or loading. Never open a dialog from a dialog.
- Draw measured lines straight between readings, mark a lone reading and break the line
  at a gap unless the chart's setting joins it.
- List pages Coldplate still lacks in grey.
- On the web page, keep the open view in the address.
- Reuse the parts in [`widgets.slint`](../crates/coldplate-ui/ui/widgets.slint). Make
  the same change on every device page that shares the pattern.

## Reviewing a window change

Choose a task someone does on that device. Compare it in the Windows software, on `main`
and in the change: how the page opens, the kind of control, when a change applies and
saves, cancel, undo and restart, and a lost reading or connection. Check each device that
shares the control, both themes, keyboard, zoom, longer German labels and scrolling. If
you cannot see the reference, ask a maintainer and leave unknown details open.

In the pull request, say what someone now sees and when a setting takes effect. Then fill
in the template's three lines:

- **Reference:** what you compared with, such as a page on a virtual OCTO.
- **Remaining differences:** what still differs, and why.
- **Missing evidence:** what nobody could see in the Windows software.

An independent reviewer repeats the task on the final diff and names the Linux
requirement, safeguard or added feature behind each difference. A new unexplained one goes
back.
