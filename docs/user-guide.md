# Coldplate user guide

What Coldplate does, its background service and its command-line tool. For
installing and first steps, see the [README](../README.md).

## Everything it does

For the OCTO:

**The device**

- Fans: live readings and history; power preset, target temperature and
  curve modes; "use settings of" another fan; curves by dragged points,
  table or generator; your own controller speeds or factors; minimum,
  maximum and fallback power; start boost; names. Each mode shows only its
  own settings, and a warning when a fan has power but no speed.
- Controller override: input offset, output offset and output scale, fixed
  or following any value.
- Sensors: names, temperature offsets, flow calibration, and the computer
  value behind each software sensor.
- Alarms for temperature, flow and fan speed, current or earlier.
- The four profiles, with names.
- RGBpx: twelve LED controllers dragged into place on their strips, each
  with effect, colours and data source; a brightness per strip.
- Export and import of all settings; device backup files are read.

What each setting does is measured in [octo-behaviour.md](devices/octo-behaviour.md).

**The computer**

- A service (`coldplated`) that measures temperatures, processor load and
  frequency, graphics cards, memory, drives, network, fans and power (AMD,
  Intel and NVIDIA), and feeds chosen values to the device's software
  sensors. Parts can be switched off. In the Flatpak drive space is read only
  for the drive that holds the home folder.
- Data logs: any number, each with its own values, interval and time to
  keep, as CSV files.
- Automatic exports: any number of XML, JSON or CSV files, on disk or in
  shared memory. In the Flatpak they go to Coldplate's own data folder or to
  a folder chosen in the file dialog.

**Automation**

- Input values: numbers set by hand with sliders, dials, numeric inputs,
  buttons and actions, on overview pages and in the tray menu. Buttons and
  actions set, step, step round the range, or reset.
- Virtual sensors and output actions, built in a block editor from 47 kinds
  of block.
- Output actions: sound, message, notification, event log, system log,
  load a global profile, set an input value, run a command, start a systemd
  unit, shut down or suspend, e-mail, MQTT. Each can be delayed, limited
  and repeated. After three shutdowns in a row, actions rest in a
  maintenance mode.
- Global profiles: four or more, each with a colour and actions run on
  load (load a device profile, run an input value's action, put a page on
  the desktop or take it away, bring a page up). Switched by hand, hotkey,
  or rules (a running program, time of day, a value against a number);
  each rule shows whether it is met.
- Hotkeys: a name, a key with Super, Alt, Shift and Ctrl, and actions (load
  a global profile, run an input value's action, show or hide a desktop
  page).

**The window**

- Overview pages of values (headline, text, bar, chart, gauge), saved log
  charts, input controls, images, texts and shapes; each element has
  settings and can be duplicated, restacked, exported and imported. A first
  start gets a starter page.
- Page files (`.page`) are imported, layout code included.
- Desktop mode: the monitor symbol shows a page on the desktop behind other
  windows (kept there on KDE Plasma; a frameless window elsewhere).
- Quick view: every value at a glance.
- Analysis chart of the data log: zoom, pan, lines, notes, saved by name;
  exports CSV, XML or a picture.
- Tray icon (copper, black or white): it comes with the service, so it
  stays while the window is closed. Its menu opens the window, switches
  global profiles, sets input values and quits Coldplate (the service and
  the window). It asks for attention while a device alarm is active.
  Closing the window closes only the window. GNOME shows no
  tray icons without the extension "AppIndicator and KStatusNotifierItem
  Support"; there, and on other desktops without tray icons, Settings says
  so, and Coldplate is opened from the application menu.
- The black or white icon also goes to the task bar and the application
  menu. In the Flatpak it goes to the open window's icon in the task bar
  instead, where the desktop lets programs choose it (KDE Plasma does); the
  application menu keeps the copper icon. A copy an older Flatpak put into
  `~/.local/share/icons/hicolor/scalable/apps` stays until removed by hand.
- °C or °F; l/h, l/min or gal/h; navigation order; event logs.
- Light, dark, or "Follow the system", the desktop's design. On KDE
  Plasma, "Follow the system" takes the colours of the colour scheme; elsewhere it is the
  light or dark design with the desktop's accent colour. With no
  preference from the desktop, the window is light unless the GTK theme is
  a dark one. High contrast and reduced motion from the desktop apply in
  every design.
- Noto Sans, Plasma's typeface, at the size of the desktop's font:
  everything in the window grows with it, so Plasma's default of 10 pt
  draws the window 11 % larger than 12 px text would.
- Zoom: Ctrl++, Ctrl+- and Ctrl with the mouse wheel make everything in
  the window larger or smaller in steps of 10 %. The window keeps its
  size, so the zoom goes only as far as everything still fits in it; Ctrl+0 goes back to 100 %. Settings → Zoom has the
  same, and the level is kept.
- Keys: Ctrl+Q quits the window, Ctrl+W closes it, F1 opens Help and
  Ctrl+Shift+, opens Settings. Settings → Keyboard Shortcuts changes them.
- Keyboard and screen reader: Tab reaches every control, Space or Return
  presses it, arrow, Page and Home/End keys step values and move through
  choices and lists, Esc closes pop-ups and dialogs. Screen readers such as
  Orca hear each control's role, name and value.
- The window keeps its size between starts (and its place on X11). A
  second start brings the open window to the front.
- Updates: the AppImage looks on GitHub for a new version 15 seconds after it
  starts and then every four hours, including betas. A new version shows as a
  button in the navigation and under Settings → Updates. Download, then
  Restart and Install: the download is checked against the release's
  `SHA256SUMS`, replaces the AppImage file in place, and Coldplate starts
  again from it, service included. Nothing is downloaded or installed
  without a click. The Flatpak from the GitHub release only says a new
  version is out. A Flatpak built any other way, as by a software centre's
  repository, does not look on GitHub at all: its updates come through the
  software centre, and Settings → Updates says so. The automatic check can
  be switched off in Settings; `COLDPLATE_DISABLE_AUTO_UPDATE=1` turns off
  looking for updates altogether.
- English, German, or the system's language
  ([translating.md](translating.md) to add more).
- Audio analysis, off by default: what the computer plays in 24 bands, as
  values to show, log and use. No sound is kept.
- A camera button that saves a picture of the window. In the Flatpak the
  pictures go to Coldplate's own data folder until another folder is chosen
  in Settings.
- Drawn at the display's refresh rate: 240 frames a second at 3840×2160 in
  the project's frame-time test.

**Not there yet**

- Settings pages for devices other than the OCTO; see
  [Supported devices](../README.md#supported-devices).
- RGBpx effects that follow sound or the screen (shown, not set up).
- Firmware updates and factory reset.
- Writing device backup files (they carry a hash of unknown derivation);
  reading them works.
- Languages beyond English and German.
- Keeping desktop-mode pages behind other windows outside KDE Plasma.

Online accounts and cloud services are left out on purpose. Settings stay
on the device in its own format, so other software still works with it.

## Access to the device

The device can only be opened once Coldplate's udev rule is installed. If
it is missing, the device pages say the device is not allowed to be opened
and offer "Allow Access". It installs the rule
(`packaging/udev/70-coldplate.rules`) to `/etc/udev/rules.d`, reloads the
rules and applies them to what is plugged in, asking once for an
administrator password through `pkexec`. The Flatpak runs `pkexec` outside
the sandbox through `flatpak-spawn --host`. A Flatpak that may not reach
outside its sandbox shows the commands to run in a terminal instead, with a
Copy button. If the device is still not found after a few seconds, unplug it
and plug it in again. The AppImage's `--install-udev-rule` does the same
from a terminal.

## The service

- The kernel's `aquacomputer_d5next` driver keeps working, so `sensors`
  still shows the readings.
- The window starts the service if none runs. To start it at login, use
  "Start the service when I log in" on the Service page, or
  `packaging/systemd/coldplated.service`. It brings the tray icon along.
  "Open the window when I log in" in Settings opens the window at login,
  which starts the service too.
- KDE Plasma and GNOME list the Flatpak as a background app while its
  service runs without a window. Their stop button stops the service as
  "Quit Coldplate" does: it tells the device to keep its settings, notes it
  in the event log and closes the window. The entry shows what the service
  is doing, such as "Controlling the fans and pump · Profile: Normal".
- In the Flatpak, "Start the service when I log in" and "Open the window
  when I log in" ask the desktop's background portal, which may ask you
  once. The desktop keeps one login entry for Coldplate, and Coldplate
  starts from it what is switched on. If the desktop says no or cannot be
  asked, the switch goes back off and a note says why. Older Flatpaks
  wrote their own entries into `~/.config/autostart`; the Flatpak can no
  longer see that folder, so remove `io.github.sknowledge1.Coldplate.desktop`
  and `io.github.sknowledge1.Coldplate.Service.desktop` there by hand, then
  switch on again what should start.
- Fans follow their curves on the device. The service is only needed for
  software sensors, data logs and output actions. If it stops, the device
  drops software sensor values after 15 seconds and fans that follow them
  go to fallback power.

Files:

- `~/.config/coldplate`: `engine.toml`, `automation.json`, `accounts.json`,
  and the window's pages, saved charts and settings.
- `~/.local/share/coldplate`: profiles, data logs, the event log.
- Flatpak: both under `~/.var/app/io.github.sknowledge1.Coldplate`.

E-mail and MQTT passwords are stored as typed in `accounts.json`. Only its
owner can read the file, so anyone who can read that user's files can too.

Hotkeys belong to the desktop: list them on the Hotkeys page, press "Ask
the desktop for these keys" and confirm once; change them later in the
desktop's shortcut settings. Where a desktop cannot be asked, bind
`coldplate --hotkey "NAME"` or `coldplate --switch-profile N` by hand (the
page shows the commands). Hotkeys that show desktop pages need the window
open.

In the Flatpak, "Run a command", "Start a systemd unit", rules for a
running program and "Allow Access" reach outside the sandbox through
`--talk-name=org.freedesktop.Flatpak`. A Flatpak without that permission
still runs, and says so where each is set up: a command runs only inside the
sandbox, a unit does not start, rules for a running program see only
Coldplate's own programs, and the event log notes each time one of them
cannot do its job. The permission can be given back with
`flatpak override --user --talk-name=org.freedesktop.Flatpak io.github.sknowledge1.Coldplate`.

When the computer goes to sleep, the service tells the device at once to
keep settings it has just written. After waking it checks the device's
settings as after any restart, and output actions that alert wait for a
while (15 s, the alert delay on the Service page); see
[automation-behaviour.md](automation-behaviour.md).

## The AppImage and the Flatpak together

Only one Coldplate may run the service and control the device. When both
the AppImage and the Flatpak are installed, the window asks once which one
to keep using. The answer is kept in
`~/.var/app/io.github.sknowledge1.Coldplate/config/coldplate/package.toml`,
where both can reach it.

- The AppImage sees an installed Flatpak by itself. The Flatpak cannot look
  outside its sandbox: it knows of the AppImage only once the AppImage has
  run, and shows when and from where it last ran.
- The one not chosen starts no service and leaves the device alone. Its
  window says which one is chosen and offers "Use this … instead"; its
  start at login ends quietly; its `coldplatectl` reads but refuses
  changes.
- On a switch, the other one's service stops within a few seconds, after
  telling the device to keep what it wrote, and this one's service takes
  the device over.
- A service never opens the OCTO while another one holds it, chosen or
  not. It says "Coldplate is already running as the AppImage" (or the
  Flatpak) and waits. While it waits, it runs none of the automation and
  writes no exports, so nothing happens twice; it takes over once it gets
  the device.
- To remove the Flatpak: `flatpak uninstall io.github.sknowledge1.Coldplate`.
  To remove the AppImage, delete its file; its window offers to stop
  starting it at login first.

With only one of them installed, or without that file, nothing of this
applies.

## The command line

`coldplatectl` reads the device directly. What it changes goes through the
service while that runs, and directly to the device otherwise:

```sh
coldplatectl status                       # live readings
coldplatectl get fan1.                    # settings whose name contains "fan1."
coldplatectl set fan8.mode=power-preset fan8.power=40
coldplatectl name fan8="Rear fan"
coldplatectl dump backup/                 # raw reports, for restore
coldplatectl restore backup/feature-03.bin          # lists what would change
coldplatectl restore backup/feature-03.bin --apply  # writes it
coldplatectl probe                        # what every connected device says about itself
coldplated sensors                        # what this computer can measure
```

Changes take effect at once; `set`, `name` and `restore` also keep them
across power loss unless `--no-save` is given. While the service runs it
writes and saves the changes, so the window shows them and `--no-save` is
refused: stop the service to try a change without saving it. `feed`,
`override` and `info` need the service stopped.

`set`, `restore --apply` and `override` leave the fans you marked as pumps
in Coldplate alone, and any fan whose settings such a pump uses, unless
`--force` is given. The marks are read from `engine.toml`, the Flatpak's
too. Without marks they change any fan.

The report of `probe` can be posted as it is: serial numbers are left out
of it unless `--with-serial` is given.

### Other devices

These commands were built from other projects' work and are not yet tested
on real hardware (see [TESTED.md](../TESTED.md)). Each prints a line saying
so before it writes anything.

```sh
coldplatectl quadro status|get|set|dump|restore
coldplatectl highflow status|get|set|name|dump|restore|reset-volume
coldplatectl farbwerk360 status|get|set|dump|restore
coldplatectl d5next status|get|dump          # only reads
coldplatectl aquaero get|set                 # PWM or DC per output
```

- **QUADRO:** any of its outputs may drive a pump, so `set` and `restore`
  refuse a minimum, maximum or fallback power, a power preset or a curve
  point below 20 %, and switching off "hold minimum power", unless
  `--force` is given.
- **high flow NEXT:** changing the signal output, a USB current above
  500 mA, or an alarm that would be raised at once needs `--force`.
- **D5 NEXT:** it drives a pump, so Coldplate only reads it for now.
- **aquaero:** switching an output to DC needs `--force`, since a pump or
  fan that needs PWM can stop.

The protocol notes are in `docs/devices/quadro-protocol.md`,
`docs/devices/highflow-protocol.md`, `docs/devices/farbwerk360-protocol.md`,
`docs/devices/d5next-protocol.md` and `docs/devices/aquaero-protocol.md`.
