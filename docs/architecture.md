# How Coldplate is put together

```mermaid
flowchart LR
    octo["OCTO"] <-->|USB| service["coldplated<br/>(the service)"]
    service <-->|JSON lines,<br/>Unix socket| window["coldplate<br/>(the window)"]
    ctl["coldplatectl"] <-->|USB: reads, and writes<br/>without the service| octo
    ctl -->|writes, while<br/>the service runs| service
```

## The service owns the device

`coldplated` is the only long-running process that talks to the device. One
thread owns it (`crates/coldplate-engine/src/server.rs`) and does everything
in order, so requests never interleave on the wire. What it does with the
device is in `session.rs`, written against the `Port` trait so it can run
against a stand-in, in tests and in the demo. Reading the data logs back is
the one thing that thread hands on (below), so a long read never keeps it
from sampling.

Once a second the service takes a *sample*: the device's status report plus
one value per sensor of the computer. It keeps fifteen minutes of samples for
clients that connect later, feeds the device's software sensors, runs the
automation, and writes the data logs and exports.

## Data logs and exports

The service writes these, so they go on while the window is closed. A row goes
to disk when it is taken (`crates/coldplate-engine/src/datalog.rs`).

- A log is a folder of CSV files, one row per interval (a second to an hour),
  a new file every hour. Every row has every column; an unreadable value is an
  empty field, so a stretch without rows is a time the service was not
  running.
- One value's readings over a stretch can be deleted, leaving `-` in their
  fields. A query gives each value the steps in which it was written, so the
  deleted stretch is a gap of that value alone. The delete runs on the
  device's thread, in order with the rows being written, and holds up
  sampling while it rewrites its files.
- A query (`query-log`) and a value's first and last reading and count
  (`describe-log-value`) are read by one thread of their own, one after
  another (`crates/coldplate-engine/src/logread.rs`). The request is answered
  at once; `log-data` or `log-value` follows to the client that asked. A read
  is given up between two files when its client left, when a query names it
  in `replaces` (the window does so when it reads a series again), or, for a
  value's description, when the same client asks for another. A reader takes
  whole lines only, so a row still being written waits for the next read.
- Readings can be written to a file the window names, as CSV or as XML in the
  analysis chart's file layout (`crates/coldplate-ipc/src/logfile.rs`). The
  service writes it from the log on its own thread, so nothing large crosses
  the socket and sampling goes on. The request is answered at once; a
  `log-exported` event follows, and the window says where the file went or
  why it was not written. Inside the Flatpak the file is one the file
  dialog's portal opened to the application; that the service reaches it is
  untested.
- A log keeps everything, or a span from an hour to a thousand days. Every
  three minutes, and when the logs are set up anew, older rows are deleted:
  files holding only such rows go whole, the oldest file still needed is
  rewritten and named after its new first row. The oldest row can be up to
  three minutes older than the span.
- An export writes to a full path and does not make a missing folder; it is
  tried again at each of its times. The event log notes once when it stops
  and once when it works again; the exports event carries the reason to the
  window.
- In the Flatpak a new export's path is in `exports` in the data folder, made
  by the window. "Choose the Folder…" picks a folder through the file chooser
  portal (`rfd`); the folder is a persistent document of the document portal,
  so the service, which has the same application ID, writes into it at its
  `/run/user/<uid>/doc/` path, temporary file and rename included. The window
  shows the path on the computer from the attribute
  `user.document-portal.host-path` (`screenshot::shown`).

## The analysis chart and the log chart element

A chart of logged data (`crates/coldplate-ui/src/logchart.rs`) is a list of
series, each one value of a log over its own stretch (the last so many
seconds, all of the log, or between two times), plus a title, a legend in one
of sixteen places, the time axis and one value axis per kind of unit (first
on the left, others on the right; all temperatures share one, and all flows).
`figure` lays it out for a size in pixels. The analysis page paints the pieces
on its own canvas with the dragged frame, pointer and notes on top; the log
chart element paints the same pieces in its own colours.

- A chart is read when a series is added, on reload and when a saved chart is
  loaded, and shows that until read again. The time axis runs from the first
  step with a value to the end of the last.
- A line crosses a value missing while the log went on. Where nothing of the
  value was written for more than two and a half intervals, it crosses or
  breaks as its series is set (`runs` in `logchart.rs`).
- Saved charts are kept in `charts.json` with series, setup, lines and notes.
  One that names a log and a span instead of series is read as every visible
  value of that log over that span.
- An element shows a saved chart by name, rereads it at its own interval (two
  minutes to a day), and follows changes to it at once.

## Event logs

Three text files in the service's data folder, each with its own switch
(`crates/coldplate-engine/src/events.rs`):

| Log | Written by | What | File |
|---|---|---|---|
| The window | the window | the problems it showed | `events-window.log` |
| The service | the service | starting and stopping, devices coming and going, what it did and what went wrong | `events.log` |
| Output Actions | the service | each run of an action set to note its runs (category, name, message), and the lines of event log actions | `events-outputs.log` |

The window's switch is in `ui.json`, the service's two in `engine.toml`.
Settings shows a log, newest at the bottom, updated with every sample, and
opens its file with `xdg-open` (in the Flatpak through `flatpak-spawn --host`,
else the sandbox's `xdg-open` through a portal). A log with no file yet is
neither shown nor opened. "Empty All Three Logs" deletes the files. The
service's log names a device by the last three digits of its serial number,
as its lines are asked for in bug reports; `coldplatectl probe` leaves serial
numbers out of its report, in the text and in the reports' bytes, unless
`--with-serial` is given.

## Automation is graphs of blocks

A virtual sensor and an output action are each a graph
(`crates/coldplate-ipc/src/graph.rs`): blocks whose inputs take a number or
another block's output, and one output block. `Runner` works a graph out once
a second in wiring order; a circle uses the value of the second before.

- An input value has user controls (`InputControl` in
  `crates/coldplate-ipc/src/play.rs`); what a press or an action does to it is
  `InputValue::pressed`.
- Hotkeys and global profiles each carry a list of `Deed`s, carried out in
  order (`Session::do_deeds`). The two that concern overview pages go to the
  window as a `show-page` event.
- `crates/coldplate-engine/src/play.rs` runs the graphs, input values and the
  rules that switch global profiles. Effects on the system go through the
  `Doer` trait in `effects.rs`, which a stand-in replaces in tests and the
  demo.
- E-mail and MQTT use the service's own clients (`mail.rs`, `mqtt.rs`) over
  `rustls`, each send on its own thread so a slow server never holds up a
  device. Results come with the next sample (`Doer::delivered`): a
  `test-account` request is answered as `account-test`; a failed send of an
  output action goes to the output actions' event log.
- Values the service works out rather than reads, such as the active profile,
  travel like computer sensors with IDs starting `state/`.

`docs/automation-behaviour.md` says what was measured and what is sent.

## The desktop is asked, not assumed

- **Hotkeys** (`crates/coldplate-engine/src/hotkeys.rs`) go through the
  GlobalShortcuts portal; the desktop confirms with the user and remembers.
- **The tray icon** (`crates/coldplate-engine/src/tray.rs`) is a
  StatusNotifierItem of the service's process, there while the service runs,
  with or without the window. The window has none. The service builds the
  menu from the automation it holds and acts on a choice itself, as on the
  window's request. Its menu cannot hold sliders or knobs; each control
  marked for the tray is an entry. "Open Coldplate" (also a click on the
  icon) starts the window program with the click's activation token as
  `XDG_ACTIVATION_TOKEN`: in the Flatpak `/app/bin/coldplate` through
  `flatpak-spawn`, from an AppImage the AppImage file, otherwise the
  `coldplate` beside `coldplated`. A window already open takes the start
  over through `instance.rs` and is shown. Whether the desktop has a
  `org.kde.StatusNotifierWatcher` goes to the window as a `tray` event, at
  subscription and on every change; without one the window says so in
  Settings and once as a notice, with the GNOME extension to install where
  `XDG_CURRENT_DESKTOP` names GNOME. In the Flatpak the item owns no
  well-known name; KDE Plasma then finds it by the process and hides its own
  entry for the background app.
- **The desktop's stop button** (`crates/coldplate-engine/src/desktop.rs`).
  KDE Plasma and GNOME list a Flatpak without an open window as a
  background app and, to stop it, first call `org.freedesktop.Application`
  on the bus name of its application ID, then kill it. The service owns
  `io.github.sknowledge1.Coldplate` (or goes on without it when another
  process does) and serves at `/io/github/sknowledge1/Coldplate`:
  `Activate` and `Open` open the window as the tray does; `ActivateAction`
  takes `quit`, `activate` and `open-window`; `quit`, in small letters, is
  what KDE Plasma calls. A quit, like "Quit Coldplate" in the tray menu,
  notes in the event log who asked, sends `stopping` to the windows, which
  close, and ends the service's loop the way SIGTERM does: an owed save is
  sent to the device at once (`Session::finish`).
- **The status line.** In the Flatpak the service tells the Background
  portal (`SetStatus`) what it is doing, at most 96 characters, whenever
  that changes: controlling the fans with the active global profile,
  waiting for the device, or holding back for another Coldplate. GNOME shows
  it under the app in its background apps, KDE Plasma as the subtitle of its
  entry.
- **Desktop mode** (`crates/coldplate-ui/src/desktop.rs`) runs the page as its
  own process with an empty input region, so clicks reach the desktop, and
  gives KWin a script that keeps it below other windows and over the whole
  screen. A second start of the window is handed to the first through a
  socket (`instance.rs`). See `docs/page-editing.md`.
- **No minimise to tray**: Wayland does not tell a program its window was
  minimised. Closing the window quits the window; the service and its tray
  icon go on.

**Autostart.** A login entry (`~/.config/autostart`) starts the service, the
window, or both. The service answers its socket at once but starts work only
after its start delay (default 5 seconds, at most ten minutes, set on the
Service page, counted from every start): until then it opens no device, reads
no sensors and does not run the automation; then it looks for the computer's
sensors anew. A window wait of 0 to 300 seconds makes its entry run
`sh -c 'sleep N; exec …'`. With `--demo` the window keeps its login entries in
a folder under the temporary folder.

The Flatpak writes no entries itself. The background portal keeps one per
application, so both switches share it (`crates/coldplate-ui/src/background.rs`):
the window keeps the two choices in `ui.json` (`login-service`,
`login-window`) and calls `RequestBackground` with `autostart` and the command
`coldplate --login` whenever the first is switched on or the last switched
off. `--login` reads `ui.json`: the service alone becomes `coldplated run`;
with the window it starts the service through `flatpak-spawn` as the window
does, whether or not the service's switch is on, waits the window's wait and
opens the window, shown like any other start. The switches show what
`ui.json` says, as the portal cannot be asked what it holds; if its answer
says no entry was made, both go off. The wait is read at login, so changing
it asks the portal nothing.

**The icon's finish.** The tray icon is drawn from the 64 pixel PNG of the
chosen finish. The finish is the window's setting (`icon` in `ui.json`); the
service reads it there when it starts, and the window sends `set-icon` when
it is changed. Outside the Flatpak, black or white is also written as
`~/.local/share/icons/hicolor/scalable/apps/io.github.sknowledge1.Coldplate.svg`,
which the task bar and the application menu then find first, and KDE is told
to look again (`crates/coldplate-ui/src/icon.rs`). The Flatpak writes
nothing: it ships `io.github.sknowledge1.Coldplate-black` and `-white` beside
the copper icon and gives the open window its icon over the Wayland
connection with `xdg-toplevel-icon-v1`, by that name and as pixels
(`crates/coldplate-ui/src/taskbar.rs`). Each new window gets it again, as
hiding a window on Wayland destroys it. KDE Plasma uses that icon in its task
manager; desktops without the protocol keep the copper icon. Under X11 the
window's icon is set as pixels.

**Starting and stopping.** The window starts the service once if none
answers. The Service page stops it with a `quit` request; the window then
leaves it stopped until Start is pressed or the window starts anew
(`crates/coldplate-ui/src/client.rs`). "Start in Safe Mode" runs
`coldplated run --safe-mode`, which first switches the hardware monitor, the
automation and the audio and video analysis off in `engine.toml` and notes
`safe-mode = true`. They stay off across starts until switched on one by one;
ending safe mode only removes the note.

## Writes to the device

Every write is read back, and 3.8 seconds after the last write, or at once
when the service stops, the device is told to keep it; a names write is
followed by the save at once. Without that it forgets settings and names at
power loss; see `docs/devices/octo-protocol.md`. A write changes only the bytes meant,
so no other value drifts.

The service writes on its own account only in three cases the user sets up:

- a global profile that loads a device profile (by hand, rule, hotkey, output
  action or at start), only when the device is in another profile;
- a controller override or a strip brightness override, which the device does
  not keep;
- putting the active profile back when the device has other settings, if
  chosen over being asked.

`coldplatectl` reads the device itself. While a service answers, at the plain
socket or the Flatpak's (`coldplate_ipc::socket_paths`), `set`, `name` and
`restore --apply` take the settings or names from it and send the change as
the window's requests (`set-settings`, `set-name`, `write-settings`), so the
service's copy and its restart watch know the write; `--no-save` is refused.
Without a service it writes and saves the report itself. Before `set`,
`restore --apply` or `override` changes a fan, it reads `pump_outputs` from
`engine.toml` (the plain one and the Flatpak's) and refuses, unless given
`--force`, to touch a fan marked as a pump on that serial number or a fan
whose settings such a pump uses.

## The device is watched for restarts

A computer switched off or suspended may cut the device's power, and the
device can come up with much older settings. The status report gives the
start count, the time since the last start and the checksum of the held
settings; the service keeps these per serial number in its state (`guard.rs`
compares, `Session::watch_device` acts).

- After a start, settings and names are read again and overrides and software
  sensor values resent in the same second. A device that restarted while open
  is reopened, so no handle from before its USB reset is used; what Coldplate
  wrote and any owed save are kept. The remembered status is updated only
  after the settings were reread; if that fails, the device is lost, reopened,
  and the restart seen then.
- Changed settings, after a start or without a write of Coldplate's, are
  compared with the stored profile the device names as active. Coldplate knows
  its own writes by checksum; once the device shows one, earlier checksums are
  dropped, so other settings sharing one are not mistaken for Coldplate's.
- If they differ, the event log says so and, as set on the Service page, the
  user is asked (a desktop notification and a notice with "Put profile N back"
  and "Keep", waiting in the state until answered), the profile is written
  back, or nothing more is done.
- At most three write-backs in ten minutes; then the user is asked, so
  Coldplate does not fight another program over the device. Nothing is written
  back while the question waits, also across service restarts. While it waits,
  choosing the profile named as active writes it back whole; otherwise that
  choice keeps what the device holds.
- The notice names every pump output (by name or by the user's word on the fan
  page) whose lowest possible power under the device's settings is below the
  profile's minimum.
- **Sleep.** The service follows logind's `PrepareForSleep` signal on the
  system bus (`sleep.rs`), holding a delay lock while the computer is awake.
  When the computer is about to sleep, an owed save is sent at once and the
  lock let go, so settings written in the last 3.8 seconds survive a suspend
  that cuts the device's power. Nothing else is needed after waking: a device
  that lost power has started again, and the checks above compare all its
  settings, RGBpx included, with the profile. Alerting output actions wait for
  a while after waking; see `docs/automation-behaviour.md`.

## How Coldplate handles the OCTO's features

The device facts behind these are in `docs/devices/octo-protocol.md`.

**Software sensors.** The packet is filled by the unit table for
temperatures, percentages, rpm, flow and watts, with scale and offset applied
in the source's own unit before converting. Sources are offered only in the
units of that table and K; K is sent as 0.01 °C, unit 3, as °F is. A source
chosen before that rule, with another unit, is still sent whole with unit 0.
A sensor that a fan's controller has as its source, in any mode, is sent
`0x7FFF` while fed anything but a temperature or a percentage, as the
controller would read 45 W as 0.45 °C; once its last value runs out the fan
gets its fallback power.

**Profiles.** All four are filled from the device when it is first met, so a
switch always puts defined settings on it. Choosing the profile the device
reports as active writes nothing, and the window goes on showing what the
device holds. A switch from the Profiles page first sends the device query and
reads the names, whether it writes or not; a global profile's "load device
profile" that writes sends the query alone, as measured for a profile loaded
by a hotkey. Coldplate goes by the settings it holds, not by the query's
answer, keeps its names, and switches all the same when the query or the read
fails.

**Backup files** are read but not written, as the hash is unknown. An import
shows the file's facts and writes nothing until the user confirms. A file
from another device is noted, not refused; one that is not an OCTO backup, or
whose reports are missing or fail their checksums, is refused with a message.
Without the hash, a file whose settings were changed and given a fitting
checksum is taken. A file that would give a fan less power than it has now (a
lower minimum or fallback power, or a power preset below what the fan gets at
least now) needs a second confirmation naming those fans. The settings are
written first, then each name that differs.

**Flow sensor.** No choice of sensor, coolant or fittings is kept: the window
shows the choice that gives the device's pulses, or "Other" with the pulses
to type in. The fittings row is left out for the Digmesa sensors, and the
fittings last chosen come back with a high flow sensor. The pulses are written
only when a list or the pulses change, so pulses set some other way survive a
change of the correction factor.

## Reports travel whole

Messages (`crates/coldplate-ipc`) carry device reports as hexadecimal text,
decoded on each side by `coldplate-proto`, so every layout has one definition.
A setting change names the setting as `coldplatectl get` prints it and gives
the device's integer, so nothing is rounded. Every request except `subscribe`
gets exactly one `done` or `failed`, after the events it caused.

## Values have one naming scheme

Everything that can be shown, charted or logged has an ID: `octo/fan3/speed`,
`octo/sensor1`, `host/hwmon/k10temp@…/temp1`, `host/virtual/hottest`.
`coldplate_ipc::values` lists them and reads them from a sample; pages, logs,
exports, virtual sensors and output actions all use these IDs.

## What the computer measures

`crates/coldplate-engine/src/host.rs`, in seven groups switched on the Service
page, taking effect at once:

| Group | Values |
|---|---|
| Processor | load (total, per core, busiest core); clocks; power from the kernel's energy counter, else `zenergy` or `amd_energy`; its sensor chips, with per-core power |
| Graphics cards | their sensors; for NVIDIA also clocks and memory in use |
| Memory | RAM alone and with swap: share used, GB used and available; each module's temperature |
| Mainboard | its sensor chips |
| Drives (off by default) | file system fill; temperatures |
| Network (off by default) | per interface: speed and data each way since up, link utilization, card chip temperature |
| Power supplies (off by default) | chips such as `corsairpsu`, batteries |

- From hwmon chips: temperatures, fans, power, energy counters (as power),
  voltages and currents.
- Wi-Fi utilization uses the bit rate the kernel last sent with
  (`crates/coldplate-engine/src/wifi.rs`, nl80211, as `iw dev <if> link`
  shows it). An unplugged cable has no speed and no utilization.
- A configuration without a power supplies group reads them while it reads
  the mainboard's chips.
- Always there: local and UTC time, Unix time, uptime, and the active global
  profile (-1 for none).
- Samples carry hundredths of the unit as 64-bit numbers (Unix time in
  hundredths does not fit 32 bits). Lists show one decimal; counts, the time
  and the uptime none.
- Each value sits in the folders of its group and its hardware: the
  processor's model, a graphics card, a drive's model, a memory module
  (`DIMM #1`, by slot), a network interface or the mainboard. Two drives of
  one model add the kernel's name, `(nvme0n1)`. A chip measuring one piece of
  hardware names values by what they measure (`Core (Tctl/Tdie)`,
  `Temperature`); mainboard chips share its folder, prefixed with the chip's
  name. IDs do not change with folders or names.
- Switching a group off removes its values from every list at once; readers
  get their fallback, other groups keep their past. In the Flatpak the drives
  are those whose file systems the sandbox sees: the one holding the home
  folder and the Flatpak installation. The Service page says so.

### Audio analysis

`crates/coldplate-engine/src/audio.rs`, off until switched on on the Audio and
video page.

- Records the monitor of the default output, or a source named there, through
  `libpulse-simple` loaded at run time (PipeWire's PulseAudio server works
  too; the Flatpak's `--socket=pulseaudio` permission covers it).
- Through `libpulse` it checks the default output and the named source on
  opening and every two seconds; a change reopens the stream. A missing source
  is not recorded, since the server would fall back to its default source,
  usually a microphone; the event log says so and it retries every five
  seconds. Where the server cannot be asked, it opens `@DEFAULT_MONITOR@` or
  the name.
- Every 2048 samples at 44.1 kHz it analyses the last 4096 (Hann window, FFT)
  into 24 bands centred from 18 Hz to 4.7 kHz.
- Once a second the service reads the mean since the last reading, in
  percent: each channel's level (empty 60 dB below full scale), each band
  (empty 80 dB below; bin power divided by the window's spread of 1.5, so a
  sine reads its own level) and each filter. A filter shows its loudest band
  in a range; its sensitivity, 0 to 100, puts the bar's start 20 to 100 dB
  below full scale.
- They are ordinary values under "Audio". Filter IDs count from 10 and stay
  when a filter is renamed or removed.

## The window shows changes before they are confirmed

`crates/coldplate-ui/src/controller.rs` holds what the service last said and
turns it into the pages. A change is shown at once and sent; one settings
request is under way at a time, later changes are merged, and settings from
the service are held back meanwhile so an older state cannot flicker through.
If the service refuses, the value goes back and the reason is shown.

- Pages are Slint files in `crates/coldplate-ui/ui`, reading from and calling
  into globals (`Octo`, `Pages`, `Data`, `Play`, `App`) in `state.slint` that
  Rust fills. Settings stay in the device's integer units into the controls.
- A typed number is handled in `crates/coldplate-ui/src/typed.rs` (global
  `Numbers`): rounded to the field's decimals, refused outside its range.
- Colours come from the global `Theme` in `theme.slint`, a dark and a light
  set switched by `dark`, set from the design chosen in Settings. Automatic
  follows the desktop (`crates/coldplate-ui/src/appearance.rs`, settings portal
  `org.freedesktop.appearance` `color-scheme`); with no preference there, a
  dark GTK theme gives dark and anything else light. Content colours (page
  elements, profiles, blocks, starter cards) and an overview page's dark
  ground (`Card` in `theme.slint`) are the same in both; analysis chart lines
  without a colour of their own take one of the design's. `--snapshot` and `--bench` come out
  dark unless `--design` says otherwise.
- Charts are path commands made in Rust for the plot's exact pixel size,
  because Slint keeps a path's proportions when fitting it.
- An overview page's value element is laid out in
  `crates/coldplate-ui/src/pages/render.rs`. Its statistics and chart use the
  readings the window keeps (at most fifteen minutes, handed over on connect)
  and say how long a stretch they cover.
- The window draws with Vello on the GPU (Vulkan) and falls back to FemtoVG
  (OpenGL) where Vello cannot start. The frame-time test, `coldplate --bench`,
  holds 240 fps on a 240 Hz 4K display.

## Texts are English in the source, and translated from catalogues

Texts are written in English where used and marked: `@tr("...")` in the
window's files, `tr("...")` in Rust (`crates/coldplate-i18n`, also
`coldplate_ipc::i18n`). Catalogues in `lang/` are built into the programs; an
untranslated text shows in English. The window passes the chosen language to
the service. See `docs/translating.md`.

## Running without hardware

`coldplate --demo` replaces the device by a made-up OCTO
(`crates/coldplate-ui/src/demo.rs`) answered by the service's own session
code, so logs, the automation and profiles work as for real. Its fans follow
`crates/coldplate-ui/src/firmware.rs`, the device's control as measured, down
to the 25 ms loop of the target temperature controller.
`coldplate --demo --import-page FILE` shows a page file over the current page;
add `--snapshot` for a picture.

The protocol tests hold bytes recorded from a real device.

## Updates

`crates/coldplate-ui/src/update.rs` follows what T3 Code's updater does,
without Electron. Only the window takes part, and only when it runs from an
AppImage (`$APPIMAGE`, with the program inside `$APPDIR`) or the Flatpak.

- A thread asks the GitHub releases API 15 seconds after the start and every
  four hours, or when asked from Settings. The newest release that is not a
  draft counts, beta or not; for the AppImage it must carry
  `Coldplate-x86_64.AppImage` and `SHA256SUMS`.
- The states are off, idle, checking, up to date, available, downloading
  (in per cent), downloaded, restarting and failed (at the check, the
  download or the install, each with Try Again). Settings → Updates shows
  them with one button; the navigation shows a button while there is
  something to do; a note appears when a download is done.
- Nothing is downloaded or installed without a click. The download goes
  beside the AppImage, is compared with `SHA256SUMS`, and is renamed over
  the AppImage only after the user confirms the restart. Then a small
  `sh` waits for the window to exit and starts the new file, without the old
  mount's libraries in `LD_LIBRARY_PATH`. The new window finds the older
  service and asks it to quit, as at any start, and starts its own.
- Before the swap, `update-installed.json` notes the versions. If the next
  start is still the old version, Settings says the update did not take
  effect.
- The Flatpak only reports a new version and opens its release page, and
  only when it is the bundle for GitHub releases: the repository's manifest
  sets `COLDPLATE_GITHUB_BUNDLE` while compiling, and `option_env!` keeps it
  in the program. A Flatpak compiled without it, as one from a software
  centre's repository, never looks on GitHub; Settings → Updates says its
  updates come through the software centre.
  `COLDPLATE_DISABLE_AUTO_UPDATE` turns it all off.

The AppImage also carries update information for AppImageUpdate,
`gh-releases-zsync|sknowledge1|Coldplate|latest-all|Coldplate-x86_64.AppImage.zsync`.
`tools/build-appimage.sh` writes the `.zsync` file to go with each release.

## One installation at a time

`crates/coldplate-ipc/src/package.rs` decides whether an installation may
drive the device. The AppImage (`$APPIMAGE`, with the program inside
`$APPDIR`) finds an installed Flatpak by plain file checks:
`~/.local/share/flatpak/app/<id>/current/active` or
`/var/lib/flatpak/app/<id>/current/active`. The Flatpak cannot see the
host, so the AppImage, once it has found the Flatpak, writes a record of
itself (version, file, time) into the Flatpak's own data folder,
`~/.var/app/<id>/config/coldplate/package.toml`, which the Flatpak reads
without any permission. The Flatpak adds its own record once the file
exists. The file also holds the choice. It is written whole and renamed
into place.

| Other installation | Choice | This installation |
|---|---|---|
| not found | any | as before |
| found | none | the window asks first; a service started at login runs |
| found | this one | as before |
| found | the other | no service and no device; the window says so; `coldplatectl` refuses writes |

No file, a file that cannot be read, or a file that names only this
installation leaves everything as before.

The service looks at the file's modification time once a second. When the
file names the other installation, it stops as on SIGTERM: it tells the
device to keep what it wrote, finishes the exports and saves its state.
The window looks every two seconds and swaps to the notice.

`Octo::open_read_write` also takes a non-blocking exclusive `flock` on the
hidraw node. It is the same inode inside the sandbox (`--device=all`), so a
second holder, from either installation, gets `ResourceBusy` before
anything is written. The service then waits and names the other
installation if it knows of one ("Coldplate is already running as the
Flatpak", or "another Coldplate service" when the choice file is missing);
`coldplatectl` refuses. The lock's error carries `HeldByColdplate`, so a
service can tell another Coldplate from another program. While another
Coldplate holds the device, the service stands by (`Session::stand_by`):
inputs, virtual sensors, output actions, global profiles, hotkeys and
exports are held, as in maintenance mode, and the event log says so once.
It takes over when it gets the device, and stops standing by when the
reason changes (no OCTO, another error). Claiming USB interface 0 for the
bulk endpoint was exclusive before and still is. Both go when the OCTO starts again with new device
nodes; for that moment only the choice keeps a second service away.

## Where things are kept

| What | Where |
|---|---|
| Service configuration | `~/.config/coldplate/engine.toml` |
| Automation (inputs, graphs, global profiles, hotkeys), with the version of its rules; older files are updated when read | `~/.config/coldplate/automation.json` |
| E-mail and MQTT accounts, readable by the user only | `~/.config/coldplate/accounts.json` |
| Overview pages, saved charts, the window's settings | `~/.config/coldplate/pages.json`, `charts.json`, `ui.json` |
| Profiles, a folder per device serial number: a settings report, and a name file beside a named one | `~/.local/share/coldplate/profiles/` |
| Data logs, a folder of CSV per log | `~/.local/share/coldplate/log/` |
| Service state: input values, active global profile, last software sensor values, each device's last start and settings info | `~/.local/share/coldplate/state.json` |
| Event logs | `~/.local/share/coldplate/events-window.log`, `events.log`, `events-outputs.log` |
| Sockets of the service and the window | `$XDG_RUNTIME_DIR/coldplate/engine.sock`, `window.sock` |
| A note of an update being installed, read once at the next start to tell whether it took effect | `~/.config/coldplate/update-installed.json` |
| An update being downloaded, beside the AppImage | `.Coldplate-x86_64.AppImage.download`, then `.new` |
| Which installation is chosen, and what the AppImage and the Flatpak last noted about themselves, for both | `~/.var/app/io.github.sknowledge1.Coldplate/config/coldplate/package.toml` |
| Screenshots, `coldplate_<version>_<date>_<time>.png` | `Coldplate` in the pictures folder from `user-dirs.dirs`, else `~/Pictures/Coldplate` |

In the Flatpak the files are under `~/.var/app/io.github.sknowledge1.Coldplate/`
and the sockets in `$XDG_RUNTIME_DIR/app/io.github.sknowledge1.Coldplate/`,
the folder a Flatpak application's instances share. In the Flatpak screenshots
go to `screenshots` in the logs' folder until a folder is chosen in Settings
through the file chooser portal; that folder's document portal path is kept
in `ui.json` as `screenshot-folder`. A picture that cannot be written there
goes to the logs' folder.

## Screenshots

The camera in the title row saves the whole window, opaque, at its size in
pixels, without asking (`crates/coldplate-ui/src/screenshot.rs`). The name
holds the version and local time to the second, plus a number for a second
picture in the same second. The folder is made with the first picture. A
two-second notice at the top right, put up after the picture is taken, says
where it went; a folder button then appears beside the camera. Settings has
buttons that open the settings, logs and screenshots folders with `xdg-open`,
and in the Flatpak one that chooses the screenshot folder.
With `--demo` screenshots go to a folder under the temporary folder and no
folder is opened.
