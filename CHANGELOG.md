# Changes

## Unreleased

- Zooming keeps the window's size. It goes only as far as everything
  still fits in the window; a larger window zooms in further.
- The design's Automatic is now called "Follow the system".
- With "Follow the system" and a dark Plasma colour scheme such as Breeze
  Dark, the headings in the navigation (Overview Pages, Quick View, Data
  Log and the rest) stand out from the column again.
- Ctrl with 0, + and - on the numeric keypad zooms too.
- The zoom level shows at the bottom left, and the notice is wide enough
  for its heading.
- The copper tray icon is in colour again and shows the active profile's
  dot, as black and white do.
- In charts the line follows the edge of the coloured area again. It was
  squeezed slightly towards the chart's middle, by up to several pixels at
  the ends, which showed at quick changes. The wires between blocks under
  Automation meet their connection points exactly as well.

## 0.2.0 (beta, 2026-12-02)

The support for more devices comes from three other projects, aqdctl,
open-aqua and aquacontrol, and is not yet tested on real hardware; see
`TESTED.md` and `CREDITS.md`.

- `coldplatectl` has commands for more devices: `quadro`, `highflow` (high
  flow NEXT) and `farbwerk360` read and change settings; `d5next` only
  reads; `aquaero` switches an output between PWM and DC. Each says before a
  write that it is not yet tested, and asks for `--force` where a change
  could stop a pump or cut the computer's power.
- OCTO: a fan's controller can follow the flow sensor. More settings for the
  scanner, laser, wave, rain, snowfall and stardust effects. Adding a limit
  to a colour gradient works as the Windows software does it.
- Before the computer sleeps, settings not yet saved are saved. After it
  wakes, alert actions wait 15 seconds (set on the Service page), so a slow
  pump does not raise false alarms.
- `coldplatectl set`, `restore` and `override` ask for `--force` before
  changing a fan marked as a pump, or a fan the pump follows.
- When the device cannot be opened, an "Allow Access" button installs the
  udev rule with one password prompt, from the Flatpak too.
- Shorter texts in the Automation's data source block.
- Flatpak, getting ready for Flathub (the AppImage is unchanged):
  - "Start at login" goes through the desktop's background portal, and the
    black or white icon is given to the open window without writing files.
    The Flatpak no longer needs access to the autostart and icon folders.
    Entries an older Flatpak wrote in `~/.config/autostart` must be removed
    by hand.
  - Only the Flatpak from the GitHub release looks for new versions; one
    built elsewhere leaves updates to the software centre it came from.
  - Without permission to run programs outside the sandbox, "Allow Access"
    shows the commands to run in a terminal, with a Copy button, and
    systemd units, commands, the system log and rules for a running program
    say so where they are set up and in the event log.
- The software centre listing has a shorter summary, screenshots, brand
  colours, and says that the udev rule is needed once.
- The Flatpak needs no folder permissions any more. Screenshots go to
  Coldplate's own folder until you choose one in Settings. Automatic exports
  start in Coldplate's own folder; "Choose the Folder…" picks another
  through the file dialog. Drive space covers the home drive only. An
  export in `~/Documents/Coldplate` needs its folder chosen again.
- With both the AppImage and the Flatpak installed, Coldplate asks which
  one to use. The other one starts no service and leaves the device alone,
  and a second service never opens the OCTO while another one holds it.
  While it waits, it runs no automation and writes no exports, and its
  event log says why.
- The tray icon comes with the service, so it stays while the window is
  closed. Its menu starts with "Open Coldplate" and ends with "Quit
  Coldplate", which stops the service and closes the window. Closing the
  window now only closes the window. "Start hidden in the tray" and
  "Closing the window keeps Coldplate running in the tray" are gone; for
  the tray icon at login, switch on "Start the service when I log in".
  "Start Coldplate when I log in" is now "Open the window when I log in".
- Flatpak: the stop button of KDE Plasma's and GNOME's background apps
  stops the service cleanly: the OCTO keeps its settings, the event log
  says so, and the window closes. Before, the desktop killed it. The entry
  shows what the service is doing, such as "Controlling the fans and pump ·
  Profile: Normal".
- Where the desktop shows no tray icons, Settings says so, once also as a
  notice; on GNOME it names the extension that adds them.
- Coldplate follows the KDE guidelines, and KDE's where KDE and GNOME
  differ:
  - Buttons, headings, navigation, page titles and menu entries are in
    title case ("Export Settings to File", "Data Log"); sentences, notes,
    switches, choices and labels in front of a field stay as they were.
  - Noto Sans, Plasma's typeface, replaces Selawik everywhere, overview and
    desktop pages included. Font names in page files are kept but drawn in
    Noto Sans, and the page editor no longer offers a font name.
  - The window takes the desktop's font size: everything grows with it, so
    on a default Plasma (10 pt) the window is 11 % larger than before.
  - Zoom with Ctrl++, Ctrl+-, Ctrl+0 and Ctrl with the mouse wheel, also
    under Settings → Zoom.
  - Ctrl+Q quits the window, Ctrl+W closes it, F1 opens Help, Ctrl+Shift+,
    opens Settings; Settings → Keyboard Shortcuts changes them.
  - Automatic takes the Plasma colour scheme's colours, and elsewhere the
    desktop's accent colour. High contrast and reduced motion from the
    desktop apply.
  - Every control can be reached with Tab and used with the keyboard:
    Space or Return presses, arrow, Page and Home/End keys step sliders,
    number fields, choices and lists, and Esc closes pop-ups and dialogs.
    A focus ring shows where the keyboard is. Screen readers hear every
    control's role, name and value, and readings such as "Fan 1: 703 rpm,
    output 42 %". Alarm marks, met rules, the chosen mode and missing
    signals no longer rely on colour alone.
  - The tray icon is given to the desktop by name, says it reports on
    hardware, and asks for attention while a device alarm is active.
  - The window keeps its size between starts, and a second start brings
    it to the front.
  - Notifications belong to Coldplate in the desktop's notification
    settings. Folders and event logs open through the desktop's portal.
  - The desktop entry and the software centre listing are in German too,
    and the AppImage brings a one-colour icon.
- `coldplatectl aquaero set` refuses to write when the aquaero describes its
  settings report as other than 1025 bytes, as firmware 2009 does (#13).
- `TESTED.md` lists what has been tested on real hardware.
  `CONTRIBUTING.md` lets features from other projects be built before they
  are tested, and is easier to read.

## 0.1.2 (beta, 2026-12-01)

- The window is light when the desktop states no light or dark preference,
  unless its GTK theme is a dark one. Before, it was dark.
- The AppImage updates itself, much like T3 Code does: it looks on GitHub for
  a new version 15 seconds after it starts and every four hours, shows a
  button in the navigation when there is one, downloads it on a click, checks
  it against `SHA256SUMS` and, once you say so, replaces itself and restarts.
  Settings has a new Updates section with a switch for the automatic check.
  The Flatpak says when a new version is out.
- The AppImage carries update information, and each release has a `.zsync`
  file, so AppImageUpdate and similar tools can update it too.

## 0.1.1 (beta, 2026-12-01)

- The AppImage brings the libraries its window needs that not every system
  has: libxkbcommon, libxkbcommon-x11, libxcb-xkb, libXcursor, libXi,
  libXrender, libXfixes, libXext and libwayland-egl. It uses them only where
  the system has none of its own. Before, it quit at start on systems
  without libxkbcommon-x11.
- Aqua Computer devices are now found even when no Linux driver took them and
  Linux made no hidraw node for them. Before, `coldplatectl probe` said no
  device was found and the window did not list them. `probe` now lists them
  with their report descriptor, names the running kernel and says why the
  node is missing, and the window says the device's sensors cannot be read.
  This is what happens to some aquaero units since Linux 7.3.5 (#1).

## 0.1.0 (beta, 2026-11-28)

First release.
