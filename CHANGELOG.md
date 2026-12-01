# Changes

## Not released yet

Most of this comes from three other projects, aqdctl, open-aqua and
aquacontrol, and is not yet tested on real hardware; see `TESTED.md` and
`CREDITS.md`.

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
- When the device cannot be opened, an "Allow access" button installs the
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
  - Without permission to run programs outside the sandbox, "Allow access"
    shows the commands to run in a terminal, with a Copy button, and
    systemd units, commands, the system log and rules for a running program
    say so where they are set up and in the event log.
- The software centre listing has a shorter summary, screenshots, brand
  colours, and says that the udev rule is needed once.
- The Flatpak needs no folder permissions any more. Screenshots go to
  Coldplate's own folder until you choose one in Settings. Automatic exports
  start in Coldplate's own folder; "Choose the folder…" picks another
  through the file dialog. Drive space covers the home drive only. An
  export in `~/Documents/Coldplate` needs its folder chosen again.
- With both the AppImage and the Flatpak installed, Coldplate asks which
  one to use. The other one starts no service and leaves the device alone,
  and a second service never opens the OCTO while another one holds it.
  While it waits, it runs no automation and writes no exports, and its
  event log says why.
- With "Start hidden in the tray" on, starting Coldplate from the
  application menu opens the window, and on Wayland the first click on the
  tray icon shows it. Before, the window stayed hidden until the tray icon
  was clicked two or three times.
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
