# How Coldplate is put together

```mermaid
flowchart LR
    octo["OCTO"] <-->|USB| service["coldplated<br/>(the service)"]
    service <-->|JSON lines,<br/>Unix socket| window["coldplate<br/>(the window)"]
    ctl["coldplatectl"] <-->|USB: reads, and writes<br/>without the service| octo
    ctl -->|writes, while<br/>the service runs| service
    service -->|HTTPS, when enabled| worker["Telemetry<br/>Cloudflare Worker"]
    browser["a browser in<br/>the same network"] <-->|HTTP, when<br/>switched on| service
    ha["Home Assistant in<br/>the same network"] <-->|signed HTTP,<br/>when switched on| service
```

## The service owns the device

Only `coldplated` keeps the device open. One thread in `server.rs`
orders requests to the OCTO. It uses `session.rs` through the `Port`
trait so tests and the demo can use a stand-in.

Separate threads handle data logs, listen to the aquaero and handle
its settings. The settings worker takes the same exclusive lock as
the command line before writing. If a thread cannot start, only its
task fails. So Clippy refuses `std::thread::spawn` in this crate.

Each second the service samples the newest status report and the computer's
sensors. It feeds software sensors, runs automation, logs and exports.
Clients get fifteen minutes of history.

| Queued work | Service order |
|---|---|
| Device edits | Check for a report after 100 ms or when the next sample is due. Finish each request with its read-back. A single slow request can still delay a sample. |
| Several reports ready | Check each for identity and running firmware. Only the newest accepted report drives a sample. |
| Full queue | Socket readers wait for space. The web page gets a busy reply. |
| Sleep or stop | Go ahead of queued edits after the current request. After the sleep save, work waits for the wake signal, at most five seconds of running time. On quit the connection closes. An unanswered edit has no confirmation. |

| The device shows | The service |
|---|---|
| a hidraw node | opens it read-only and only listens. It claims the bulk interface, sends the query and reads settings and names after a status report with firmware 1000 or more |
| firmware 1, another number below 1000, or a status report shorter than 327 bytes, three times in a row | sends nothing and goes on listening. The window names the state; the event log and a desktop notification say it once per node |
| no status report for 2.5 s | the same, as "sends no status reports". The event log and the notification wait for 7.5 s of silence |
| firmware 1000 or more in the status report, but not in the query's answer | sends nothing more and goes on listening. It opens again when the node comes back after going away, when the status report shows another firmware number, or after 1 minute. Each refusal in a row doubles that wait, up to 15 minutes |
| one or two such reports while open | nothing is sent until a report shows firmware 1000 or more: no sample, save or settings read, and the window's changes are refused. The third lets the device go |
| no hidraw node, but a device of the vendor without a HID interface | the window names its USB ID |
| firmware below 1017 | no override packets; the event log says so once per connect |
| another firmware number than the one kept for its serial number | an event log line; a settings notice from the same start names it. The choice on the Service page holds as set |
| a firmware number neither tested nor known from other projects (`coldplate-proto/src/versions.rs`) | The service logs the new number when it changes. The System page names the tested version. In `coldplatectl`, `status` lists known versions for OCTO, QUADRO, D5 NEXT, high flow NEXT, farbwerk, farbwerk 360, poweradjust 3, high flow USB, mps flow and both aquastream models. The aquaero's `get` does the same. An unknown version alone does not block a read. |
| a bulk interface that cannot be claimed, or a query with no answer | the window's reason names the bulk USB interface and the system's error. "Busy", a missing permission, a missing device and an odd answer keep their own words |
| firmware below 1019 | an event log line once per service start: the maker's firmware changelog lists a fix for USB connection issues in 1018 and 1019. Nothing else changes |
| an aquaero on USB too | an event log line once while both are connected; again only after the aquaero has gone and come back ([user guide](user-guide.md#running-alongside-other-fan-programs)). Nothing is refused |
| a loss within 30 s of opening, three times in a row | one event log line says that it keeps dropping out. Its "connected" and "lost" lines are left out until it stays for a minute; then the "connected" line follows. It is tried again every 3 s |
| no device for more than 30 s after such a line | the loss is still logged, with its age and reason |

## Data logs and exports

The service logs even with the window closed. It takes the time, columns
and readings together. A crash can lose queued rows and exports.

| Part | How |
|---|---|
| Order | One writer handles rows, pruning, deletion and log changes in turn. Later rows survive a deletion even at the same time. Reusing a log ID starts a new log |
| Backlog | Each writer accepts up to 256 jobs or 8 MiB. The service refuses changes that will not fit. It keeps sampling and notes the first loss and the count of missed rows on recovery |
| Replies | A change holds later requests from that client until the writer replies. Even a partial deletion gives a fresh list and says how much went |
| Sleep | The device save comes first. A flush runs without holding up sleep. The service reports work pending on wake and flushes taking over 250 ms |
| Stop | Both writers and historical exports share five seconds to drain and flush. The service reports unconfirmed work |
| Files | a folder of CSV files per log, one row per interval (a second to an hour). A file is named after its first second and holds rows of the hour that follows. A new file starts every hour, when the logged values change, and when the clock goes back to a time no file's hour holds. Two files' hours can overlap |
| Rows | every row has every column; an unreadable value is an empty field. A gap can mean the service was off or storage fell behind |
| Keeping | everything, or a span from an hour to a thousand days |
| Pruning | every three minutes, after the clock goes back, and when the logs are set up anew. Files whose hour is all older go whole; a file whose hour reaches into the span is rewritten and named after its earliest kept row. So the oldest row can be up to three minutes older than the span |
| Deleting one value's readings over a stretch | leaves `-` in its fields, including both ends of the stretch |
| Automatic exports | A separate writer receives the time, values, names and units together. It resolves portal paths, writes each file and syncs its data. It replaces a waiting snapshot only for the same settings and path, never across another write to that path or a flush |
| Shared destination | Automatic exports run in order. If a historical export is already writing the same path, the automatic export misses that turn. A historical export to a path already in use is refused |
| Exports in the Flatpak | a new export's path is in `exports` of the folder Coldplate uses, made by the window, as outside the Flatpak. "Choose the Folder…" picks a folder through the file chooser portal (`rfd`), a persistent document of the document portal. The service has the same application ID, so it writes there at its `/run/user/<uid>/doc/` path, temporary file and rename included. The window shows the path on the computer from the attribute `user.document-portal.host-path`. So do the notice, the problem and the event log line of an "Export Data" file. A service outside the Flatpak writes to that path instead (`portal.rs`) |

A query gives each value the steps in which it was written, so a deleted
stretch is a gap of that value alone.

**Reading back.** Queries (`query-log`) and value descriptions
(`describe-log-value`: first and last reading, and count) run in turn on a
thread of their own (`crates/coldplate-engine/src/logread.rs`). The request
is answered at once; `log-data` or `log-value` follows to the client that
asked. A read is given up between two files when:

- its client left;
- a query names it in `replaces`, as the window does when it reads a series
  again;
- for a value's description, the same client asks for another.

Reads and file exports wait for earlier writes to that log. They can also
see later rows. A reader takes only whole lines.

**Writing readings to a file** the window names, as CSV or as XML in the
analysis chart's layout (`crates/coldplate-ipc/src/logfile.rs`). The
service writes it from the log on its own thread, so nothing large crosses
the socket and sampling goes on. At most two run at once, each to a
different path. A `log-exported` event then tells the
window where the file went or why it was not written. In the Flatpak the file is one the file dialog's
portal opened to the application; that the service reaches it is untested.

## The analysis chart and the log chart element

A chart of logged data (`crates/coldplate-ui/src/logchart.rs`) has:

- series, each one value of a log over its own stretch: the last so many
  seconds, all of the log, or between two times;
- a title, and a legend in one of sixteen places;
- the time axis, and one value axis per kind of unit: the first on the
  left, others on the right. All temperatures share one, as do all flows.

`figure` lays it out for a size in pixels. The analysis page paints the
pieces on its own canvas, with the dragged frame, pointer and notes on top.
The log chart element paints them in its own colours.

- A chart is read when a series is added, on reload and when a saved chart
  is loaded. It shows that until read again. The time axis runs from the
  first step with a value to the end of the last.
- A line crosses a value missing while the log went on. Where the value was
  not written for over two and a half intervals, it crosses or breaks as
  its series is set (`runs` in `logchart.rs`).
- Saved charts are kept in `charts.json` with series, setup, lines and
  notes. One that names a log and a span instead of series is read as every
  visible value of that log over that span.
- An element shows a saved chart by name and follows changes to it at once.
  It rereads it at its own interval, two minutes to a day.

## Event logs

Three text files in the `events` folder, each with its own switch
(`crates/coldplate-engine/src/events.rs`):

| Log | Written by | What | File |
|---|---|---|---|
| The window | the window | the problems it showed | `events-window.log` |
| The service | the service | starting and stopping, devices coming and going, what it did and what went wrong | `events.log` |
| Output Actions | the service | each run of an action set to note its runs (category, name, message), and the lines of event log actions | `events-outputs.log` |

The window's switch is in `ui.json`, the service's two in `engine.toml`.
Settings shows a log, newest at the bottom, updated with every sample. It
opens the file with `xdg-open`; in the Flatpak that is the runtime's,
which asks the OpenURI portal. A log with no file yet is neither shown nor
opened. "Empty All Three Logs"
deletes the files.

The service log includes the last three digits of a device’s serial number.
Review log excerpts before sharing.

## Device reports for GitHub

The [standalone collector](../collect_devices/README.md) reads USB directly.
It starts no service and writes no settings.

| Stage | How |
|---|---|
| Discovery | The [Linux](../collect_devices/source/Linux) and [Windows](../collect_devices/source/Windows) readers group interfaces by device. The report uses temporary letters. |
| Readings | [Collection](../collect_devices/source/collect.rs) requires one matching interface. [Layout checks](../collect_devices/source/layout.rs) limit decoding and settings reads to recognised reports. Basic details can still help when readings are missing. |
| Review | The window and `--cli` use the [same report format](../collect_devices/source/lib.rs). The window lets the owner exclude devices. It opens [#68](https://github.com/sknowledge1/Coldplate/issues/68) on request without sending report data. |
| Backups | The optional [outline](../collect_devices/source/backup.rs) includes the product, firmware, data version, lengths of known items and a count of other items. |

## Automation is graphs of blocks

A virtual sensor and an output action are each a graph
(`crates/coldplate-ipc/src/graph.rs`). Block inputs take a number or
another block's output. One output block gives the result. `Runner` works a
graph out once a second in wiring order. A circle uses the value of the
second before.

| What | Where |
|---|---|
| An input value's user controls; what a press or an action does to it | `InputControl`, `InputValue::pressed` in `crates/coldplate-ipc/src/play.rs` |
| The list of `Deed`s of a hotkey or global profile, carried out in order | `Session::do_deeds`. The two that concern overview pages go to the window as a `show-page` event |
| Running the graphs, input values and the rules that switch global profiles | `crates/coldplate-engine/src/play.rs` |
| Effects on the system; a stand-in replaces it in tests and the demo | the `Doer` trait in `effects.rs` |
| E-mail and MQTT: the service's own clients over `rustls` | `mail.rs`, `mqtt.rs` |

Each send runs on its own thread, so a slow server never holds up a device.
Results come with the next sample (`Doer::delivered`). A `test-account`
request is answered as `account-test`. A failed send of an output action
goes to the output actions' event log.

Values the service works out rather than reads, such as the active profile,
travel like computer sensors with IDs starting `state/`. What was measured
and what is sent is in `docs/automation-behaviour.md`.

## The desktop is asked, not assumed

| Part | Code | How |
|---|---|---|
| Screen lighting | `capture.rs` | X11 reads the root window. Wayland asks the ScreenCast portal for one monitor each time. PipeWire supplies memory buffers. The worker keeps only the latest frame |
| Hotkeys | `crates/coldplate-engine/src/hotkeys.rs` | the GlobalShortcuts portal; the desktop confirms with the user and remembers |
| Tray icon | `crates/coldplate-engine/src/tray.rs` | a StatusNotifierItem of the service's process, there while the service runs, with or without the window. The window has none |
| The desktop's stop button | `crates/coldplate-engine/src/desktop.rs` | the bus name `io.github.sknowledge1.Coldplate` (below) |
| Desktop mode | `crates/coldplate-ui/src/desktop.rs` | the page as its own process with an empty input region, so clicks reach the desktop. A KWin script keeps it below other windows and over the whole screen. See `docs/page-editing.md` |
| A second start of the window | `instance.rs` | handed to the first through a socket, which the first opens before it looks at the settings; the open window is shown |
| A stop that also ends the AppImage's mount: the login entry's, a logout, a shutdown | `package::leave_mount` in `crates/coldplate-ipc/src/package.rs` | `coldplated run` copies itself to a folder of its own in `$XDG_RUNTIME_DIR/coldplate/`, runs the copy and deletes both. From the mount it would die of a bus error before it had finished. Where the copy cannot run, it says so and stays on the mount |
| Minimise to tray | none | Wayland does not tell a program its window was minimised. Closing the window quits the window; the service and its tray icon go on |
| The clipboard | `crates/coldplate-ui/src/clipboard.rs` | on Wayland, the data device and primary selection of the window's own connection. They work in the Flatpak too, where KWin hides the data-control protocol that Slint's own clipboard needs. On X11, Slint's own clipboard. It wraps Slint's winit backend, so `slint`, `slint-build`, `i-slint-core` and `i-slint-backend-winit` are pinned to one exact version and move together |

**The tray menu.** The service builds it from the automation it holds and
acts on a choice itself, as on the window's request. A menu cannot hold
sliders or knobs, so each control marked for the tray is an entry. "Open
Coldplate", or a click on the icon, starts the window with the click's
activation token as `XDG_ACTIVATION_TOKEN`. In the Flatpak that is
`/app/bin/coldplate` through `flatpak-spawn`; from an AppImage, the
AppImage file. Otherwise it is the `coldplate` beside `coldplated`.

**No tray.** A `tray` event tells the window whether the desktop has a
`org.kde.StatusNotifierWatcher`, at subscription and on every change.
Without one, Settings says so and a notice says so once. Where
`XDG_CURRENT_DESKTOP` names GNOME, it names the GNOME extension to install.
GNOME lists only the Flatpak as a background app, so only the Flatpak's
text points there; the others point to Stop on the Service page.

**The stop button.** GNOME lists a Flatpak without an open window as a
background app, with a stop button. KDE Plasma does so only while the
service shows no tray icon. In the Flatpak the tray item owns no
well-known name, so Plasma finds it by the process and hides its own entry.
"Quit Coldplate" in the tray menu then stops the service. A stop button
first calls `org.freedesktop.Application` on the bus name of the
application ID, then kills the app. The service owns that name, or goes
on without it when another process does. At
`/io/github/sknowledge1/Coldplate` it serves:

| Method | Does |
|---|---|
| `Activate`, `Open` | open the window as the tray does |
| `ActivateAction` | takes `quit`, `activate` and `open-window` |
| `quit` | quits; KDE Plasma calls this method, named in small letters |

A quit, like "Quit Coldplate" in the tray menu, notes in the event log who
asked. It sends `stopping` to the windows, which close. The service's loop
then ends the way SIGTERM ends it: an owed save is sent to the device at
once (`Session::finish`).

**The status line.** In the Flatpak the service tells the Background portal
(`SetStatus`) what it is doing, at most 96 characters, whenever that
changes. That is controlling the fans with the active global profile,
waiting for the device, or holding back for another Coldplate. GNOME shows
it under the app in its background apps.

**Autostart.** A login entry (`~/.config/autostart`) starts the service,
the window, or both. The service answers its socket at once. Until its
start delay ends it opens no device, reads no sensors and runs no
automation. The delay is 5 seconds by default, at most ten minutes, set on
the Service page and counted from every start. Then the service looks for
the computer's sensors anew. A window wait of 0 to 300 seconds makes
its entry run `sh -c 'sleep N; exec …'`. With `--demo` the window keeps its
login entries in a folder under the temporary folder.

The Flatpak writes no entries itself. The background portal keeps one per
application, so both switches share it
(`crates/coldplate-ui/src/background.rs`). The window keeps the two choices
in `ui.json` (`login-service`, `login-window`). Whenever the first is
switched on or the last switched off, it calls `RequestBackground` with
`autostart` and the command `coldplate --login`. `--login` reads `ui.json`:

- the service alone becomes `coldplated run`;
- with the window, it starts the service through `flatpak-spawn` as the
  window does, whatever the service's switch says. Then it waits the
  window's wait and opens the window like any other start.

The portal cannot be asked what it holds, so the switches show what
`ui.json` says. If its answer says no entry was made, both go off. The wait
is read at login, so changing it asks the portal nothing.

| After a switch between the AppImage and the Flatpak | How the start at login follows |
|---|---|
| `ui.json` | holds both switches, and in `login-by` who set them up last: `files` or `portal` |
| The AppImage's window, alone or chosen, at its start | after the Flatpak it writes a login entry for each switch that is on. Then it sets the switches to the entries that exist. It removes no entry |
| The Flatpak's window, alone or chosen, at its start | after the AppImage it asks the portal for what the switches say |
| `--login` of an installation that is not chosen | starts nothing |

**The icon's finish.** The tray icon is drawn from the 64 pixel PNG of the
chosen finish. The finish is the window's setting (`icon` in `ui.json`).
The service reads it when it starts; the window sends `set-icon` when it
changes.

| Where | How |
|---|---|
| Outside the Flatpak | black or white is also written as `~/.local/share/icons/hicolor/scalable/apps/io.github.sknowledge1.Coldplate.svg`, which the task bar and the application menu find first. KDE is told to look again (`crates/coldplate-ui/src/icon.rs`) |
| The Flatpak | writes nothing. It ships `io.github.sknowledge1.Coldplate-black` and `-white` beside the copper icon. It gives the open window its icon over Wayland with `xdg-toplevel-icon-v1`, by that name and as pixels (`crates/coldplate-ui/src/taskbar.rs`). Each new window gets it again, as hiding a window on Wayland destroys it. KWin shows it in its window switcher. Plasma's task manager shows the copper icon of the matching `.desktop` file instead. Desktops without the protocol keep the copper icon |
| The Flatpak on X11 | the window's icon is set as pixels |

**Starting and stopping.** The window starts the service once if none
answers. The Service page stops it with a `quit` request. The window then
leaves it stopped until Start is pressed or the window starts anew
(`crates/coldplate-ui/src/client.rs`). "Start in Safe Mode" runs
`coldplated run --safe-mode`. That switches the hardware monitor, the
automation and the audio and video analysis off in `engine.toml`, and notes
`safe-mode = true`. They stay off across starts until switched on one by
one; ending safe mode only removes the note.

## Writes to the device

Coldplate reads back each settings and names write. The OCTO gets a save
3.8 seconds after the last settings change, sooner at sleep or stop.
After a names write it gets one at the next control interval, covering
pending settings too. The status checksum covers only settings.
See [Names and power loss](devices/octo-protocol.md#names-and-power-loss).

**Pacing.** `Hidraw` (`crates/coldplate-device/src/hidraw.rs`) paces the
control reports of every device:

| What | Coldplate | Source |
|---|---|---|
| Two control reports (feature reads, feature writes, saves) on one handle | at least 200 ms apart, one at a time; status reports, software sensor values, sound and screen colours are not held back | the kernel's `aquacomputer_d5next` (`CTRL_REPORT_DELAY`, for the aquaero, D5 NEXT, OCTO and QUADRO); liquidctl issue 766 (read errors when writes came quickly); aquapx (overlapping reads stalled a device) |
| Read-back after a write | 200 ms; QUADRO and high flow NEXT 500 ms | acm-quadro (a QUADRO refused a read 2 ms after a write); rgb-studio (a high flow NEXT is busy about 300 ms after one) |
| A refused read (EPIPE, EIO, EAGAIN) | tried once more after 200 ms, QUADRO 1 s; a read that timed out is not asked again | acm-quadro (one retry after 1 s; a device that did not answer in time is not asked twice) |
| A refused feature report write (EPIPE, EAGAIN) | the same report sent once more after that pause, then read back as always; output reports and a write that timed out are not sent again | acm-quadro (a write that hung 5 s left a QUADRO refusing everything) |
| After any refusal | the next control report waits the same pause | acm-quadro |

The service writes on its own account only in four cases the user sets up:

| Case | When |
|---|---|
| A global profile that loads a device profile | Only when the device is in another profile. An absent OCTO's serial waits in memory until a sample settles the restart watch, alarm recovery and the current rule. An empty serial matches the first ready OCTO. See [waiting for an OCTO](automation-behaviour.md#waiting-for-an-octo) |
| A controller override or a strip brightness override | Always, as the device does not keep them |
| Putting the active profile back | When the device has other settings, if chosen over being asked |
| Switching a forgotten alarm back on | Below |

| Forgetting an alarm raised earlier | How |
|---|---|
| Which | One alarm at a time that is switched on, marked as raised earlier and not raised now. Asked about first: a pump's speed alarm, the flow alarm, a signal output that pulses, and a switch that would act on the signal output at once |
| Off | First sync the serial, alarm and expected settings to disk. Then switch the alarm off without saving. Hold any save owed for the same settings and names |
| Back on | Read the settings when the mark goes, after 5 s, before another write, at stop or sleep and on reconnect. Switch the alarm back on only if the settings still match. Check a lost reply by reading again |
| Unconfirmed | Record the attempt before writing. Never repeat it on a timer or reconnect. Keep feeding sensors but hold saves, writes to settings and names, and profile changes until a read shows the alarm on or the user decides |
| Decision | The window and `coldplatectl alarm-recovery` offer to switch the alarm back on or leave it off. Check the serial, alarm and reports again before acting. Sync the cleared record before releasing a matching save |

For the OCTO, `coldplatectl` reads the device itself. For writes it looks for a service
at the plain socket or the Flatpak's (`coldplate_ipc::socket_paths`):

| Command | While a service answers | Without one |
|---|---|---|
| `set`, `name`, `restore --apply` | send `set-settings` for individual settings and `apply-octo` for names or a settings restore. The service and its restart watch see the write. `--no-save` is refused | check the serial for an unfinished alarm change before writing or saving |
| `state-recovery` | retry a read or confirm a state or alarm decision (protocol 5) | refused |
| `alarm-recovery` | review the alarm or confirm a decision with `resolve-alarm` (protocol 4) | refused |
| `profile N`, `input ID=VALUE`, `hotkey` | send the window's requests (`switch-global-profile`, `set-input`, `press-hotkey`). They do what the automation is set up to do | refused |
| `profile`, `input ID`, `values`, `service` | subscribe and print what the events say, also while the service has no device open | `service` exits with 2, the others are refused |
| `screen` | show sharing and areas, start, stop or set an area through protocol 21 | refused |
| `sound` | OCTO inputs from protocol 17, extra inputs from 22 | refused |
| `homeassistant on`, `off`, `new-key`, `other-networks` | send the window's requests (`set-home-assistant`, `new-home-assistant-key`), to a service whose `hello` names protocol 3 or later (`HOME_ASSISTANT_SINCE`). They need no device | refused |
| `homeassistant pairing`, `status` | ask for the pairing string, or print the `home-assistant` event; neither needs a device. `status` prints no key | `status` exits with 2, `pairing` is refused |
| `override` | needs the bulk interface free | drop queued reports and check the starting values twice. Restore them only if the same OCTO still holds the requested overrides. A restart or a drop in uptime stops all writes |

**Pumps.** Unless given `--force`, `set`, `restore --apply` and `override`
leave alone pumps and any fan whose settings a pump uses. The marks are in
`pump_outputs` of `engine.toml`, by serial number. They are read from the
one in `Documents/Coldplate` and from each older folder's, plain and
Flatpak, also while older files wait to be moved. A fan is a pump if one
of them marks it or leaves it unmarked while its name holds "pump".
Without a service, `name` keeps "pump" in an unmarked pump's name.

| Mark | Set by |
|---|---|
| pump | the fan page's switch; or the service, for an unmarked output whose name holds "pump", when it reads the names at opening, after a start, at a change from elsewhere and after a rename. One whose names were lost before the service saw them gets no mark |
| not a pump | the fan page's switch turned off. The service never changes it |
| none | a pump while its name holds "pump". The window takes a mark away when its switch agrees with the name; the service then marks a named pump again |

## The service keeps its state across restarts

| State operation | Rule |
|---|---|
| Read | The service and direct OCTO commands share a reader. Only a missing file means a first start. Damage or lost access holds settings, names, saves and automatic profile loads. Sensor feeds continue |
| Save | A worker syncs a private file after five seconds, replaces the old file and syncs its directory. Boot IDs, temporary alarms and guarded shutdowns wait for the worker and save synchronously |
| Read again | Restore saved inputs, profile selection and pending questions |
| Reset | Check the reviewed file and keep its bytes before replacing it. Hold saves across restarts until the user accepts the connected OCTO's live alarm switches |

## Display ranges for fan and pump speeds

| Part | Rule |
|---|---|
| Protocol 16 | `speed-scales` maps speed IDs to modes, peaks, rounded tops and output keys. `set-speed-scale` accepts a current key. The OCTO, QUADRO and aquaero keys include a hash of the serial. Linux readings keep their chip and channel IDs. |
| Service state | Each output keeps its mode and the peak for this week and last. A week counts 604800 valid samples. The service never writes learned ranges to hardware. |
| Sustained peak | The highest minimum of ten consecutive fresh readings. A stop, gap, missing signal or OCTO start boost breaks the run. A cached report counts once. |

## The device is watched for restarts

A computer switched off or suspended may cut the device's power, and the
device can come up with much older settings. The status report gives the
start count, the time since the last start and the checksum of the held
settings. The service keeps these per serial number in its state
(`guard.rs` compares, `Session::watch_device` acts).

- **After a start** settings and names are read again, and overrides and
  software sensor values resent, in the same second. A device that
  restarted while open is reopened, so no handle from before its USB reset
  is used. The service keeps pending saves by serial number.
  A save resumes only when settings and names still match.
- The remembered status is updated only after the settings were reread. If
  that fails, the device is lost, reopened, and the restart seen then.
- **Changed settings**, after a start or without a write of Coldplate's,
  are compared with the stored profile the device names as active.
  Coldplate knows its own writes by checksum. Once the device shows one,
  earlier checksums are dropped, so other settings sharing one are not
  taken for Coldplate's.
- **If they differ**, the event log says so. Then, as set on the Service
  page, the user is asked, the profile is written back, or nothing more is
  done. Asking means a desktop notification and a notice with "Put profile
  N back" and "Keep". The question waits in the state until answered.
- **At most three write-backs in ten minutes**; then the user is asked, so
  Coldplate does not fight another program over the device. Nothing is
  written back while the question waits, also across service restarts.
  While it waits, choosing the profile named as active writes it back
  whole. At other times that choice keeps what the device holds.
- **Pumps.** The notice names every pump output whose lowest possible power
  under the device's settings is below the profile's minimum. It tells
  pumps by the service's marks and names.
- **Sleep.** The service follows logind's `PrepareForSleep` signal on the
  system bus (`sleep.rs`), holding a delay lock while the computer is
  awake. Before sleep, an owed save is sent at once and the lock let go.
  So settings written in the last 3.8 seconds survive a suspend that cuts
  the device's power. After waking, the checks above compare all settings,
  RGBpx included, with the profile. Alerting
  output actions wait for a while after waking and after a service start;
  see `docs/automation-behaviour.md`.

| What the watch counts | When |
|---|---|
| A start or other settings | only when two status reports in a row show it: a start with the same start count, other settings with checksums Coldplate did not write. A real start is handled a second later. A higher uptime is kept only when the next report follows it |
| Other settings while those in force are Coldplate's own | nothing. The status checksum can show the settings from before a write; see the `0x0F` row in `docs/devices/octo-protocol.md` |
| Other settings again while the question waits, or with "Do nothing" | the question is updated. The event log says it once, until Coldplate writes, its own settings are back, the question is answered or the device starts again. A pump that could run lower than first said is said again |
| A failed read of settings and names, every 5 s | the next is tried 5 s later; the third failure in a row loses the device. Neither is taken unless both reads succeed |
| Other settings than the active profile's | first a copy of them in `found/`, unless the newest copy there is the same; then the notice or the put-back. A copy that cannot be written is one event log line and holds nothing back |
| A save of settings that the status checksum does not show within 5 s | a warning in the event log, once per save; nothing is written again. A later write, a lost device or sleep ends the watch. Saves at sleep and at a stop, and of names alone, are not watched |
| Software sensor values the device does not show | 20 status reports in a row with no value in a slot that was sent one the second before: a warning in the event log and a notification, once per connection. Nothing else is done |

## How Coldplate handles the OCTO's features

The device facts behind these are in `docs/devices/octo-protocol.md`.

**Software sensors.** The packet is filled by the unit table for
temperatures, percentages, rpm, flow and watts. Scale and offset apply in
the source's own unit, before converting. They must be finite, or
`engine.toml` does not load. A result that is no number is sent as no value.
Sources are offered only in the
units of that table, K, mbar and plain numbers. K is sent as 0.01 °C, unit
3, as °F is. Other units, also from an older configuration, are sent whole,
with unit 0.

A sensor that is the source of a fan's controller, in any mode, is sent
`0x7FFF` while fed anything but a temperature or a percentage. Else the
controller would read 45 W as 0.45 °C. Once its last value runs out, the
fan gets its fallback power.

**Profiles.** All four are filled from the device when it is first met, so
a switch always puts defined settings on it. Coldplate's own changes,
imports too, go into the active profile while the device holds it, so a
restart is compared with the last change. Choosing the profile the device
reports as active writes nothing; the window goes on showing what the
device holds.

| Switch | Sends |
|---|---|
| From the Profiles page | the device query, then reads the names, whether it writes or not |
| From the Profiles page, to a profile that would act on the signal output at once | nothing. The window asks, and sends the switch again after "Switch Anyway" |
| A global profile's "load device profile" that writes | the query alone, as measured for a profile loaded by a hotkey |
| A device profile that a global profile loads, that is put back, or that is switched to with "Switch Anyway", and acts on the signal output at once | the profile all the same; the event log and a notification name the alarms |

Coldplate goes by the settings it holds, not by the query's answer, and
keeps its names. It switches all the same when the query or the read fails.

**Backup files** are read, and written with an empty hash. An
import shows the file's facts and writes nothing until the user confirms.
The window waits for outstanding edits before showing the offer.

| File | Import |
|---|---|
| Confirmed changes | One `apply-octo` request carries the reviewed device and both reports. The service reads both again. It checks the limits, lower powers, alarm risks and names before writing. A stale offer needs review again |
| Settings and optional names | Write changed settings first. On success merge names into the live report, keeping slot 25 and unknown bytes. Write at most one names report. Skip unchanged reports |
| An uncertain transfer | Read both reports again. If a change was made or is uncertain, hold further writes and saves for this serial across reconnects. After review, Retry Save sends only the save. The hold lasts while this service runs |
| from another device | noted, not refused |
| made on another firmware than the device runs | both numbers named, not refused |
| not an OCTO backup, or with reports missing or failing their checksums | refused with a message |
| settings changed and given a fitting checksum | taken, as without the hash it cannot be told |
| would give a fan less power than now: a lower minimum or fallback power, a power preset below what the fan gets at least now, or a curve without "hold minimum power", which Coldplate counts as 0 % after power-on | a second confirmation naming those fans |
| in a signal mode other than the speed signal, would act on the signal output at once: a new alarm the readings of now raise, new settings for a fan at rest whose speed alarm is on, a change to a mode that acts on an alarm raised now, any change to "On all the time, off while an alarm is raised", or, in that mode, clearing the last raised alarm | a second confirmation naming those alarms |

**Flow sensor.** No choice of sensor, coolant or fittings is kept. The
window shows the choice that gives the device's pulses, or "Other" with the
pulses to type in. The fittings row is left out for the Digmesa sensors.
The fittings last chosen come back with a high flow sensor. The pulses are
written only when a list or the pulses change, so pulses set some other way
survive a change of the correction factor.

## Reports travel whole

Messages (`crates/coldplate-ipc`) carry device reports as hexadecimal text,
decoded on each side by `coldplate-proto`, so every layout has one
definition. The service turns USB readings into computer values such as
`host/aquaero/flow5`. See the device list below. A setting change names the setting as
`coldplatectl get` prints it and gives the device's integer, so nothing
is rounded. Every request
except `subscribe` gets exactly one `done` or `failed`, after the events it
caused. Each message is one line of JSON:

| Line | Longest | Past that |
|---|---|---|
| A request | 4 MiB (`MOST_REQUEST_LINE`) | the service answers `failed` and closes the connection |
| An event | 64 MiB (`MOST_EVENT_LINE`) | the client drops the connection |

## Values have one naming scheme

Everything that can be shown, charted or logged has an ID:
`octo/fan3/speed`, `octo/sensor1`, `host/hwmon/k10temp@…/temp1`,
`host/virtual/hottest`. Pages, logs, exports, virtual sensors and output
actions all use these IDs. `coldplate_ipc::values` lists them and reads
them from a sample.

## What the computer measures

`crates/coldplate-engine/src/host.rs`, in eight groups switched on the
Service page, taking effect at once:

| Group | Values |
|---|---|
| Processor | load (total, per core, busiest core); clocks; power from the kernel's energy counter, else `zenergy` or `amd_energy`; its sensor chips, with per-core power |
| Graphics cards | their sensors; for NVIDIA also clocks and memory in use |
| Memory | RAM alone and with swap: share used, GiB used and available; each module's temperature |
| Mainboard | sensor chips, including Aqua Computer devices the kernel driver reads, plus USB status from D5 NEXT, LEAKSHIELD, farbwerk, farbwerk 360, poweradjust 3, high flow NEXT, high flow USB, mps flow and both aquastream models |
| Drives (off by default) | file system fill; temperatures, read every second like every chip. Such a read can keep some hard disks from going to sleep (the kernel's `Documentation/hwmon/drivetemp.rst`) |
| Network (off by default) | per interface: speed and data each way since up, link utilization, card chip temperature |
| Power supplies (off by default) | chips such as `corsairpsu`, batteries |
| aquaero and QUADRO (separate switches, each follows Mainboard in older settings) | temperatures, flows and fans read over USB |
| Always there | local and UTC time, Unix time, uptime, and the active global profile (-1 for none). Under Coldplate: seconds since the service started (`coldplate/running`) and since the computer woke, else since the start (`coldplate/awake`); 1 while the OCTO is open, else 0 (`coldplate/device`) |

| Topic | How |
|---|---|
| hwmon chips | temperatures, fans, power, energy counters (as power), voltages and currents |
| Kernel readings that are no fan speed | the kernel gives them as `fanN`. Flow of a QUADRO, OCTO, aquaero, high flow NEXT, LEAKSHIELD, aquastream ULTIMATE, high flow USB or MPS Flow (chip `highflow`), D5 NEXT or poweradjust 3 (chips `d5next` and `poweradjust3` with the out-of-tree driver) comes in tenths of l/h under a `[dL/h]` label; a second value `…/flowN` gives it in l/h. A `[dL/h]` input that reads 32767 (`0x7FFF`, the devices' code for none, which the driver passes on for some flows) gives no reading in either value. A LEAKSHIELD's pressure comes in µbar, and `…/pressure1` gives it in mbar. Its reservoir volume and fill come in ml; `…/volume4` and `…/filled5` give them as plain numbers. The aquastream ULTIMATE gives pressure in mbar. On high flow NEXT, `…/quality2` converts hundredths of a percent to percent. `…/conductivity3` gives µS/cm from [tenths of µS/cm](devices/highflow-protocol.md), despite the driver’s nS/cm label. These conversions depend on the exact labels. The device page shows each input once. `…/fanN` keeps the kernel's number. It stays listed for conductivity, which has no software sensor unit, and where a software sensor, a log, an export, the automation or an overview page uses it. The event log names each such use once per start, with the value to choose. The service reads no page file. A page use counts once a window has sent it (`set-page-values`, on connecting and after a change, to a service whose `hello` names protocol 1 or later and is not older). It counts while that window stays connected |
| Error numbers | a raw value in the top 4095 of the 32-bit range is a driver's negative error number read as unsigned: no reading. A high flow NEXT gives one for its power without the external sensor |
| Temperatures below 0 °C | the mainline kernel driver reads them unsigned, so −5 °C arrives as 650.36 °C (aquacomputer_d5next-hwmon issue 116). This holds for chips on USB vendor `0c70` named `d5next`, `farbwerk`, `farbwerk360`, `octo`, `quadro`, `highflownext`, `leakshield`, `aquaero` or `aquastreamultimate`. On their `tempN` inputs, ±327.68 °C (word 0x8000) is no reading. Then 327.69 to 655.35 °C is read as the value less 655.36 °C. The out-of-tree driver gives them signed already. `aquastreamxt`, `poweradjust3` and `highflow` stay as read. Fans stay as read: a value over 32767 is real |
| IDs of USB chips | `name@usb-VID:PID-sn` and a short hash of the HID serial (`HID_UNIQ`), else `…-port` and the USB port, else the kernel's HID name. That name's counter changes with each plug-in (fan2go issue 273); CoolerControl keys hwmon devices by serial, then path, too |
| IDs of the older form | in the settings and on overview pages, moved to the new form when exactly one chip of that name and vendor:product is there |
| Reading | on a thread of its own, chip by chip, checking each chip's `name` first. Drive fill (`statvfs`) is read there too, each drive counting as a chip. When the drives are found, each is asked once on a short thread of its own; after 0.5 s in all, one without an answer is listed anyway. A sample waits at most 0.1 s for it, so software sensors are sent on time. A chip taking over 0.5 s is left out for 10 s, doubling up to 10 minutes, and the event log says so. A reading older than 10 s counts as missing, and so does a chip still stuck in a read from before the chips were found again. A data source block then gives its fallback after its fallback time |
| NVIDIA cards | through NVIDIA's library `libnvidia-ml.so.1` (`nvidia.rs`), on a thread of its own. It loads the library, keeps the cards' handles and reads what each sample asks for. Without the library there are no NVIDIA values, and nothing else waits. Without cards, the library is let go and loaded again when the cards are next found. A reading once found for a card stays listed. Finding the cards waits at most 0.5 s, and at most 10 s at the service's start and for `coldplated sensors`; cards found later are listed then. A sample waits for the readings as for the chips. A card taking over 0.5 s, in a reading or while found, is left out like a chip. Waking from sleep drops the stored values. With the Graphics group off, the library is let go |
| Chips coming and going | `/sys/class/hwmon` is compared every 5 s. A change that holds for 5 s, a renamed chip, or waking from sleep finds the chips again |
| OCTOs | the readings of the OCTO Coldplate has open are left out, matched by its `hidraw` node; another OCTO's show |
| Device pages for Linux sensors | The service matches the HID directory under each chip’s `device` link against the interfaces of one USB device. A unique chip gives `SeenDevice.hwmon.chip`, the sensor ID up to the last slash. Two chips or a serial number on two ports give no match. Two chips of one model use the same codes in the sidebar and under Mainboard. Without a serial number, the sidebar follows the port even while Mainboard is off. The window reads the matching values from its existing samples. Older services omit `hwmon`. OCTO, QUADRO and aquaero keep their own pages. |
| An aquaero's own readings | A thread in `aquaero.rs` listens on USB interface 2. It opens the node read-only, takes no lock and sends nothing. It chooses the lowest serial number among aquaeros with a node on interface 2. A blank or duplicate serial on that controller stops the listener. The service checks the same choice again after opening. Only [report `0x01`](devices/aquaero-protocol.md#status-report-0x01) of 871 or 903 bytes with structure 1200 is decoded. The kernel driver's readings stay separate. |
| aquaero values | Under `host/aquaero/`, `temp1` to `temp8` are local inputs and `temp9` to `temp16` are expansion sensors. Software sensors use `soft1` to `soft8`, calculated temperatures `virtual1` to `virtual4` and aquabus sensors `aquabus1` to `aquabus16`. A slot joins “aquaero, read by Coldplate” on its first value and stays listed until disconnect. Empty slots and readings older than 10 s give no value. Waking from sleep clears the last report. |
| aquaero readings by serial | Each USB reading also has a `host/aquaero-usb/<id>/` ID with the same serial hash as QUADRO. These columns copy the same sample before the QUADRO values. Both IDs share one speed history per fan. The window prefers the selected controller’s values. With an older service it can fill missing columns from that controller’s shared readings. |
| Changing sensor lists | The service matches the latest sample and history to the new columns by ID. New columns start empty. The window clears the old columns until the matching history arrives. |
| aquaero identity | The optional `SeenDevice.aquaero` carries hardware, firmware and structure versions while the selected aquaero has a fresh report. `Model::from_hardware` maps hardware 5600 to aquaero 5 and 6000 to aquaero 6. Other hardware keeps the generic name. |
| Direct aquaero commands | The CLI checks the [selected interface](devices/aquaero-protocol.md#interfaces) after opening it and after each report. The firmware check and settings read share one handle. `get` and `dump` reuse the status report from that check. `dump` masks the selected serial in both reports. Direct changes check the selection again before sending. |
| aquaero settings | From protocol 30 the window sends `read-aquaero-settings` with a serial and query number. Outputs and Controllers share one read until the user leaves both pages or chooses Read Again. A worker checks the selected node, descriptor and fresh status on a read-only handle. It asks once for [report `0x0B`](devices/aquaero-protocol.md#settings-report-0x0b). A break in the status stream, a different unit or sleep invalidates a pending read. |
| aquaero reply | Only the requesting client receives `aquaero-settings` with the decoded settings or a reason. The service and `coldplatectl aquaero controllers` use the same decoder. The optional `controllers.aquabus` lists eight assignments for slots 5 to 12. Older services can omit these or the whole `controllers` field. The window labels partial results and offers an update hint. |
| aquaero fan mode | Protocol 31 adds `set-aquaero-mode`. It names the unit, earlier query, output, new mode and fan confirmation. The worker keeps the full report private. A review belongs to one client and one live connection. Sleep, disconnection or a competing change cancels it. The [write](devices/aquaero-protocol.md#settings-report-0x0b) returns a fresh `aquaero-settings` reply. |
| aquaero preset | Protocol 32 adds `set-aquaero-preset`. The request names the reviewed preset, local fan and new power in hundredths of a percent. |
| aquaero PID target | Protocol 33 adds `set-aquaero-target` with the PID number, local fan and target in hundredths of a degree Celsius. The settings reply includes the eight local `temperatures` and an optional `previous_target` for undo. Older services can omit both. |
| aquaero curve point power | Protocol 34 adds `set-aquaero-point` with the curve number, point number, local fan and controller output in hundredths of a percent. Only power changes use `previous_point` for undo. |
| aquaero curve point temperature | Protocol 35 adds `set-aquaero-point-temperature` with the same numbers and a temperature in hundredths of a degree Celsius. Its undo uses `previous_point_temperature`. Both undo fields are optional. |
| aquaero shared preset | Protocol 36 adds `set-aquaero-shared-preset`. Four flags identify the two to four local fans in the review. The request names the preset and power in hundredths of a percent. It needs `fans-only`. The optional `previous_shared_preset` uses the same history as `previous_preset`. Only the matching kind is offered. |
| aquaero shared PID target | Protocol 37 adds `set-aquaero-shared-target`. It carries the PID number, target in hundredths of a degree Celsius, four fan flags and `fans-only`. The last PID change sets either `previous_shared_target` or `previous_target` when the entire report still matches. |
| aquaero shared curve point | Protocol 38 adds `set-aquaero-shared-point` and `set-aquaero-shared-point-temperature`. They use the same point numbers and units as the single-fan requests. Four fan flags and `fans-only` identify and confirm the group. Undo uses `previous_shared_point` or `previous_shared_point_temperature`. |
| aquaero last point | From protocol 39 both point temperature requests accept point 16 at 100 % output. They reuse the same undo fields. The window and CLI check the service version before offering a change or undo. Older clients reject point 16 when validating the change. |
| aquaero fan assignment | Protocol 40 adds `set-aquaero-assignment`. It carries the reviewed query, local output, current and destination preset numbers and `fan-only`. The output must be the sole user of the current preset. No fan slot may use the destination. The optional `previous_assignment` holds the reverse move. |
| aquaero shared fan assignment | Protocol 41 adds `set-aquaero-shared-assignment` for moving one fan when another local fan uses either preset. The edit includes the output, preset numbers, `fans-only` and two sets of four flags. Both `from-outputs` and `to-outputs` describe the groups before the move. The optional `previous_shared_assignment` shares one history with `previous_assignment`. Only the matching kind appears. |
| aquaero controller review | For assignments, presets, PID targets and curve points, the client and worker check all 12 fan assignments. Both require confirmation that only the listed fans use the controller. Only the shared requests accept two to four fans. The CLI preview code covers the command, serial, change, undo choice and settings. It excludes live temperatures. The `revision` hashes the whole report with a key local to the live connection. The worker still compares every byte under the lock. |
| aquaero undo | Under `before-write` the service keeps `original.bin` for each serial, hardware and firmware. Before sending, it syncs both reports to `mode.pending`, `assignment.pending`, `preset.pending`, `target.pending` or `point.pending`. After verification it renames the pair to `mode.bin`, `assignment.bin`, `preset.bin`, `target.bin` or `point.bin`. A fresh read checks each kind separately, pending pair first. The current report must match the proposed one exactly. Reversing the single change must reproduce every byte of the old report. |
| aquaero point history | Power and temperature share one undo across single-fan and shared curves. The service checks `point.bin` only if `point.pending` gives no valid undo. It compares points by curve and position. Exactly one power or temperature may differ. Only the matching undo field appears in the reply. |
| aquaero listener state | `SeenDevice.reading` carries `State::text` when monitoring is off, another aquaero is selected, the first report is pending or reports stop. It also gives the reason for a failed read. The service logs each problem once, including an unsupported report, an open error or a missing node. A failed listener retries after 5 s, doubling the wait up to 5 minutes. |
| D5 NEXT, LEAKSHIELD, high flow NEXT, farbwerk, farbwerk 360 and aquastream ULTIMATE | `usb_readings::Watch` polls each status interface without waiting. The first valid report matching a unique USB serial adds the device’s values. An invalid status report, wake or over 10 s of silence clears the readings. The optional `hwmon.usb-problem` names the cause. Unplugging removes the values. Linux readings keep separate IDs. |
| [aquastream XT](devices/aquastream-xt-protocol.md), [poweradjust 3](devices/poweradjust3-protocol.md) and [high flow USB and mps flow](devices/highflow-usb-protocol.md) | Each device has a worker with a read-only handle. It requests feature report `0x04` for the XT, `0x03` for the poweradjust 3 or `0x02` for an identified flow meter. The service schedules requests at least a second apart per worker. It never waits for a reply. Each HID interface can have only one worker, even if a read outlasts sleep or a change to monitoring. A new connection gets a separate reply channel. A failed read or a ten-second timeout clears the values. Replies older than ten seconds are discarded. Only decoded readings and firmware reach the window. |
| USB value IDs | D5 NEXT has 25 values under `host/d5next/<id>/` and LEAKSHIELD has 17 under `host/leakshield/<id>/`. Each [aquastream ULTIMATE](devices/aquastream-protocol.md) adds 12 readings and the firmware version under `host/aquastreamultimate/<id>/`. Each XT adds ten readings and firmware under `host/aquastreamxt/<id>/`. Only `pump/speed` feeds LEAKSHIELD. The maximum in `pump/max-speed` stays out of learned speed ranges. Each poweradjust 3 adds six readings and firmware under `host/poweradjust3/<id>/`. Each high flow USB or mps flow adds flow, two temperatures and firmware under `host/highflow-usb/<id>/`. The ID follows the same rule as QUADRO. |
| [high flow NEXT](devices/highflow-protocol.md) | The ten values under `host/highflow-next/<id>/` need a matching serial and running firmware. Flow at `0x51` is `flow` and `0x53` is `flow2`. Neither feeds LEAKSHIELD. The service and `highflow status` omit power without an external temperature. They treat −32768 for temperature, either signed limit for power and quality above 100% as missing. Settings reviews and the volume counter read the meter separately. |
| [farbwerk 360](devices/farbwerk360-protocol.md) | Each controller with running firmware supplies four local temperatures, 16 software slots and firmware under `host/farbwerk360/<id>/`. The software slots are excluded from direct OCTO and QUADRO feeds. Settings use a separate read. |
| [farbwerk USB](devices/farbwerk-usb-protocol.md) | Each controller provides four temperatures, twelve RGB levels and firmware under `host/farbwerk-usb/<id>/`. The input modes are unknown. The window, web page and service exclude these USB readings from direct OCTO and QUADRO software sensor feeds. Linux readings and virtual sensors keep their existing rules. |
| USB ID `0c70:f003` | Direct status needs a unique serial and an explicit meter name. If the USB name is MPS or a named meter lacks a serial number, the window can build a page on request from a single matched Linux chip. It checks for `flow1` in l/h and `temp1` and `temp2` in °C. It matches the chip ID to the serial number or, without one, to the USB port. Older services lack the name check and only offer the existing Linux readings. |
| D5 NEXT changes | Protocol 27 adds `calibrate-d5-next` for an absolute offset. Protocol 28 adds `set-d5-next-fan` for named fan fields and confirmation of the connector. Protocol 29 adds `set-d5-next-lighting` for the LED switch, brightness, effect and base colour. Each request refers to the same client's read. The service checks the pump, firmware, power-up count and whole report again. A reported alarm or missing coolant reading blocks all three. So does reaching the coolant limit when enabled. |
| D5 NEXT backup files | The window and CLI check the file against the serial, firmware and demo state. Both rebuild one page on the last read with the same edits as a manual change. They send the existing request for that page. Only a new review can use the next page. |
| D5 NEXT recovery | Under `before-write/d5next-SERIAL-FIRMWARE/`, `original.bin` holds the first report. The service keeps up to 20 dated copies. It records both sides in `last.pending` for calibration, `fan.pending` for the fan or `lighting.pending` for RGBpx. After read-back it changes the suffix to `.bin`. Undo checks both reports and the current settings. It preserves any intervening changes to the other two groups. No write resumes after a restart. |
| D5 NEXT settings | Protocol 26 adds `read-d5-next-settings` and the private reply `d5-next-settings`. The request names a serial and a query number. One worker per pump checks a fresh status report, the settings checksum and the USB identity. The window checks the reply against the selected pump and query. A change of pump or page clears the review. |
| [LEAKSHIELD pressure](devices/leakshield-protocol.md) | The four USB diagnostics use `raw-pressure1`, `raw-pressure2`, `pressure-average` and `pressure-correction`. None can feed a software sensor directly. The corrected value keeps its `pressure` ID. |
| LEAKSHIELD feeds | Protocol 25 adds `set-leakshield-feed` and optional `leak-feed` in `devices`. A request names the serial and the revision seen by the client. A new connection, a new choice of sources or a stop invalidates old requests. The service checks the input list again at start. Each input can include a model name. Changing the model, serial number or value ID of a selected source stops the feed. A worker holds the bulk interface between packets. Only a later status report can confirm a write. Nothing is saved. |
| LEAKSHIELD inputs | On each sample, USB readings from D5 NEXT, both aquastream models, high flow USB and mps flow need firmware of at least 1000 and a report at most 3 s old. For requested reports, age starts with the request. Linux readings have separate IDs and must still match the USB serial. |
| Each QUADRO | `quadro.rs` opens its hidraw file read-only. It polls for status without waiting. Report `0x01` must match a unique USB serial number. The first match adds the values under `host/quadro/<id>/`. The ID is the first eight bytes of the serial number's SHA-256 hash in hex. Invalid reports, wake and silence over 10 s clear the readings. Unplugging removes the values. The kernel driver's values stay separate |
| QUADRO fans | `fanN/controller` gives the requested power in percent when the status report includes the controller block. A missing block leaves the value empty. `fanN/output` gives the fan output. The window follows the selected controller through at most four fans to find its live input. |
| QUADRO software sensors | From protocol 11, `software-sensors` includes the saved sources. `set-quadro-feeds` checks the previous list. A new source needs a live controller. The service matches the serial number, firmware and profile when reported. A sample needs status at most 3 s old. The service releases the interface on silence, sleep or a failed send. |
| QUADRO values | Each local input is multiplied, then offset. The result is cut towards zero in hundredths of a degree. Missing and out-of-range inputs, Home Assistant sources and feedback from software sensors on a QUADRO give no value. The last lost input clears all slots. Removing the last assignment lets the packet expire. |
| QUADRO settings | From protocol 8, Fans, Sensors, RGBpx, Aquabus and System ask for report `0x03` by serial number. Clients share a read on the verified handle. Each gets `done` on acceptance, then its own `quadro-settings` reply with its query number. The window ignores late replies for another selection or query. |
| QUADRO names | From protocol 10, Names, Fans, Sensors and RGBpx ask for report `0x08` with `read-quadro-names`. The reply is `quadro-names`. The service tracks each client’s last read separately for each report. The other pages still work if names fail. Display names leave sensor IDs alone. |
| QUADRO changes | From protocol 9, `apply-quadro-settings` names the serial and that client's previous query. From protocol 10, `apply-quadro-names` does the same for names. Each returns `done` and the reply for that report. One worker per controller holds the device lock through backup, write, read-back and save. The report must still match the one shown. A change clears reviews for both reports across all clients. A lost connection, sleep, restart, new firmware or changed profile invalidates all reviews. No change is replayed on reconnect. |
| QUADRO aquabus | Protocol 45 adds `aquabus-review` to `apply-quadro-settings`. Its `from` and `to` addresses must match the current report and the single `aquabus.address` change. Only moves between 28 and 29 are allowed. JSON imports keep the current address. The Aquabus page can reverse a move if the last service copy differs only in the address and checksum. |
| QUADRO lighting | Protocol 12 adds RGBpx fields to `apply-quadro-settings`. The window can show the settings with an older service. It requires protocol 12 for changes, including a restore that affects RGBpx. |
| QUADRO backups | The window and CLI read the same JSON file. The serial number, firmware, profile and demo flag must match. The client compares report `0x03` with the current one and submits only known changes. Before writing, the service keeps a raw copy of the report it will change. Settings writes also keep the latest JSON copy per firmware and profile. Names stay out of this file. |
| farbwerk 360 | Protocol 23 adds `farbwerk360-settings` for lighting. Protocol 24 adds temperature offsets. A request changes one group at a time. The window sends named edits against its last read. A worker checks the serial, firmware and full report before writing and around the save. It keeps the original report and a pair of reports for Restore Previous. The current report must match the saved result. |
| farbwerk 360 backups | Device Details needs protocol 24. The window and `farbwerk360 dump` save the settings report in a Coldplate JSON file. Both clients check the serial, firmware, demo flag and checksum. They build one page of edits against the last read and check that undo restores every byte. RGBpx needs the same active controllers. |
| Settings workers | `reviews.rs` tracks work by serial and reads by client for the farbwerk 360 and high flow NEXT. A write clears other clients’ reviews for those settings. Sleep invalidates reviews. Disconnect drops replies. Shutdown waits for writes. |
| high flow NEXT settings | Sensors asks for `high-flow-settings` by serial number from protocol 13. Display can change settings from protocol 14. A worker reads status and settings over USB. Each edit covers one page and refers to the same client's last read. The service checks the connection, firmware, report and alarms before writing. It keeps the old report and checks every byte after the write, before the save and after it. Restore Previous opens on the last page saved. It needs the same meter, firmware and resulting report. |
| high flow NEXT alarms | Protocol 15 adds readings and alarm flags to the reply. The recovery file omits them. The service checks affected limits against the reviewed readings and a fresh USB report. Alarm edits require confirmation. A signal mode change, a power mode or stopping the signal requires confirmation that the cable is disconnected. The device cannot detect the wiring. |
| high flow NEXT USB current | Protocol 44 adds a separate USB Current page. The service checks the permission and limit together before accepting a change or undo. Both pairs must match the confirmation. Older services allow viewing only. JSON restore skips both settings. |
| high flow NEXT aquabus | Protocol 43 adds an address edit. The service requires the current and new addresses in the confirmation. It refuses other settings in the same edit. JSON restore leaves the address alone. |
| high flow NEXT standby | Protocol 42 adds a Standby page to settings edits and backup restore. Older services allow viewing only. Changing a trigger or pausing or resuming monitoring requires the same wiring check as an alarm edit. The service checks every enabled alarm at review and again on fresh USB input. Flow checks use both reported values. Changes to the display, LEDs or volume counting alone need no alarm readings. |
| high flow NEXT lighting | Protocol 18 adds RGBpx edits. The service checks each changed controller against its strip, effect, source and limits. The window shares the effect controls with the OCTO. The meter has its own [source numbers and strip sizes](devices/highflow-protocol.md#rgbpx). |
| high flow NEXT names | From protocol 19 the window asks for `with-names` in `high-flow-settings`. A names read can fail without blocking settings. A rename needs the same settings and [names report](devices/highflow-protocol.md#names-report-0x08) the window reviewed. Each changed name must round trip exactly. Names and settings share one worker per meter. Each report has its own recovery copy. |
| high flow NEXT volume | Protocol 20 adds `high-flow-volume`. Sensors reads the USB status about every five seconds. Readings have their own worker and leave the settings draft alone. A reset needs the same client, meter, firmware and reviewed counts. A fresh status must show no decrease. Writes take the same lock as settings. Both clients send the [reset command](devices/highflow-protocol.md#commands-output-report-0x02) once, without a save. They allow four seconds for a matching status with 0 l, under ten seconds elapsed and at least one lower count. |
| high flow NEXT backups | Device Details and `highflow dump` store the two reports in a Coldplate JSON file. The window needs protocol 19. The window and `highflow restore` check the serial number, firmware, demo flag and report checksums. They build one page of edits against the current reports and check the way back. The window uses its usual review and service write. The command line checks both reports before writing and on either side of the save. |
| Wi-Fi utilization | from the bit rate the kernel last sent with (`crates/coldplate-engine/src/wifi.rs`, nl80211, as `iw dev <if> link` shows it). An unplugged cable has no speed and no utilization |
| Power supplies in a configuration without that group | read with the mainboard's chips |
| Samples | hundredths of the unit as 64-bit numbers. Unix time in hundredths needs more than 32 bits. Lists show one decimal, none for counts, time and uptime. Direct USB readings of an aquaero or QUADRO show whole rpm and two decimals for volts, amps and watts |
| Bytes | sizes in powers of 1024, labelled GiB and MiB, as `df -h` and `free -h` give them; network speed in MB/s of 1,000,000 bytes |
| Folders | each value sits in the folders of its group and its hardware: the processor's model, a graphics card, a drive's model, a memory module (`DIMM #1`, by slot), a network interface, an Aqua Computer device the kernel driver reads (`QUADRO`) or the mainboard. Two drives of one model add the kernel's name, `(nvme0n1)` |
| Names | a chip measuring one piece of hardware names values by what they measure (`Core (Tctl/Tdie)`, `Temperature`). Mainboard chips share its folder, prefixed with the chip's name. IDs do not change with folders or names |
| A group switched off | its values leave every list at once; readers get their fallback, other groups keep their past |
| Drives in the Flatpak | those whose file systems the sandbox sees: the one holding the home folder, and the Flatpak installation. The Service page says so |

### Audio analysis

`crates/coldplate-engine/src/audio.rs`, off until switched on on the Audio
and video page.

| Step | What it does |
|---|---|
| Recording | the monitor of the default output, or a source named there, through `libpulse-simple` loaded at run time. PipeWire's PulseAudio server works too; the Flatpak's `--socket=pulseaudio` permission covers it |
| Watching | through `libpulse`, the default output and the named source on opening and every two seconds; a change reopens the stream |
| A missing source | not recorded, since the server would fall back to its default source, usually a microphone. The event log says so; it retries every five seconds |
| No server to ask | it opens `@DEFAULT_MONITOR@` or the name |
| Analysis | every 1411 samples at 44.1 kHz (32 ms), the last 4096 (Hann window, FFT) into 24 bands centred from 18 Hz to 4.7 kHz |
| Values | once a second, the mean since the last reading, in percent |
| Channel level | empty 60 dB below full scale |
| Band | empty 80 dB below; bin power divided by the window's spread of 1.5, so a sine reads its own level |
| Filter | its loudest band in a range; its sensitivity, 0 to 100, puts the bar's start 20 to 100 dB below full scale. A sensitivity that is no number counts as 70. Bands count from 0; in `engine.toml`, a band above 23 counts as 23, and a last band below the first as the first |
| IDs | ordinary values under "Audio"; filter IDs count from 10 and stay when a filter is renamed or removed |

### Screen lighting

| What | How |
|---|---|
| Start | `share-screen` on the local service socket. Protocol 21. A profile, import or restore can select AMBIENTpx but cannot start sharing |
| Controller | `set-screen-area` saves the edge, range, depth, direction and brightness by serial number and LED controller. Percentages are in tenths. `screen-lighting` reports areas, sharing and errors |
| Capture | A worker reduces each frame to 8 × 8 pixel blocks. No images in files or on the socket. The demo starts no worker |
| Stream | `session/screen.rs` estimates black bars, averages nonblack cells, applies colour and brightness curves fitted to recordings and smooths changes. It repeats [the latest colours](devices/octo-protocol.md#screen-selector-0x0b) every 32 ms. One transfer budget for the whole group |
| Stop | Stop sharing, sleep, standby, safe mode, disconnect, loss of the last AMBIENTpx effect, a capture or send error, or service exit. No closing packet. A lighting error leaves the device open |

### Sound effects

| What | How |
|---|---|
| Sender | `crates/coldplate-engine/src/session/sound.rs` sends an OCTO the levels its sound effects follow, in [packet `0x0A`](devices/octo-protocol.md#sound-selector-0x0a) |
| Which controllers | each with Sound flash, bars, slider or shift and a sound source other than none |
| Inputs | Per serial and controller in `led_sound`. First defaults to both channels, others to none. Shift uses Flash inputs 1 and 3. Only visible inputs stream. Profiles and backups leave sources alone |
| Level | Channel or mean peak over 45 dB, or filter percentage, scaled to 255 |
| Trigger | Approximate gain for volume, a 160 ms pulse for filter changes of at least 20 steps |
| Sound older than 250 ms | silence |
| Pace | every 32 ms; after 49 packets of zeros, every 620 ms until a level is above 0 again. The wait for a status report ends early when a packet is due |
| Nothing sent | with the audio analysis off, in safe mode, while the computer sleeps, or without such a controller |
| Letting go | one packet of zeros, if the last one held a level, when the last such controller goes, the analysis stops, the computer sleeps or the service stops |
| Requests | `set-sound-source` for input 1, `set-sound-input` by slot from protocol 22. Filters must exist |
| A failed send | Allow 32 ms per send. Log the first failure and retry in five seconds. Keep the OCTO open and save before sleep |

## The window shows changes before they are confirmed

`crates/coldplate-ui/src/controller.rs` holds what the service last said
and turns it into the pages. A change is shown at once and sent. One
settings request is under way at a time, and later changes are merged.
Settings from the service are held back meanwhile, so an older state cannot
flicker through. If the service refuses, the value goes back and the reason
is shown.

| What | Where and how |
|---|---|
| Pages | Slint files in `crates/coldplate-ui/ui`, reading from and calling into globals (`Octo`, `Pages`, `Data`, `Play`, `App`) in `state.slint` that Rust fills. Settings stay in the device's integer units into the controls |
| A typed number | `crates/coldplate-engine/src/typed.rs` (global `Numbers`): rounded to the field's decimals, refused outside its range |
| Colours | the global `Theme` in `theme.slint`: a dark and a light set, switched by `dark` from the design chosen in Settings |
| "Follow the system" | follows the desktop (`crates/coldplate-ui/src/appearance.rs`, settings portal `org.freedesktop.appearance` `color-scheme`). With no preference there, a dark GTK theme gives dark and anything else light |
| Colours the same in both designs | content colours (page elements, profiles, blocks, starter cards) and an overview page's dark ground (`Card` in `theme.slint`). Analysis chart lines without a colour of their own take one of the design's |
| `--snapshot`, `--bench` | dark unless `--design` says otherwise |
| A snapshot's `--size` | whole logical pixels from 1024x600, the window's least, to 4096x4096, so a scaled display stays within common GPU texture limits. Anything else is refused before the window opens. A picture not saved ends with exit status 1 |
| Charts | path commands made in Rust for the plot's exact pixel size, because Slint keeps a path's proportions when fitting it |
| An overview page's value element | `crates/coldplate-ui/src/pages/render.rs`. Its statistics and chart use the readings the window keeps (at most fifteen minutes, handed over on connect) and say how long a stretch they cover |
| Drawing | Vello on the GPU (Vulkan), falling back to FemtoVG (OpenGL) where Vello cannot start |
| The `all-renderers` feature of `coldplate-ui` | only for `tools/bench-renderers.sh`, never for a release build: it pulls in Skia and a second wgpu |

`coldplate --bench` measures frame times on a 240 Hz 4K display. The Fans
page holds 240 fps, and so does an overview page with the sample dashboard
twice. With it eight times, the page runs at 120 fps: each frame redraws all
in view. Resizing the Fans page runs at about 200 fps.

## Texts are English in the source, and translated from catalogues

Texts are written in English where used and marked: `@tr("...")` in the
window's files, `tr("...")` in Rust (`crates/coldplate-i18n`, also
`coldplate_ipc::i18n`). Catalogues in `lang/` are built into the programs;
an untranslated text shows in English. The window passes the chosen
language to the service. See `docs/translating.md`.

## The web page is served by the service

| Part | How |
|---|---|
| Server | `crates/coldplate-engine/src/web.rs`, on the standard library's sockets: a thread per connection, 32 at most. The page and Home Assistant share a port. While either is on, one thread accepts per local IPv4 address. The limit holds across all addresses |
| Home Assistant | `web/api.rs` checks the session and `web/near.rs` the network. `session/assistant.rs` checks each change on the service thread. `web/discovery.rs` answers local discovery queries on request. The contract is [home-assistant.md](home-assistant.md) |
| Page | `web/page.html`, `page.css` and `page.js` beside it, built into the service and sent as they are. No build step, no script from elsewhere |
| Fonts | the window's Noto Sans in two weights, cut down to Latin letters by `tools/web-fonts.py`: about 21 KB each. Other letters are drawn in the browser's font |
| Device logic | none in the page. Curves, controller speeds and follower settings are in the service's `curve.rs` and `fans.rs`, which the window uses too |
| Demo | `coldplate --demo` serves the page and the API for its made-up device, on port 3194 |

| Request | Answer |
|---|---|
| `GET /`, `/page.css`, `/page.js`, `/icon.svg`, `/NotoSans-*.woff2` | the page, without a password |
| `GET /icons` | the window's icons as SVG paths, read from `ui/icons.slint` |
| `GET /texts` | the page's texts in the service's language. They are found by reading `page.js` for `tr("...")`, `trf("...")` and `trc("...", "...")` |
| `POST /begin` | the name of a new session: 16 random bytes. No password is needed. 64 sessions are kept; the one unused longest goes |
| `GET /check` | 200 when signed with the right password, 401 otherwise |
| `GET /events` | what the service broadcasts, as server-sent events, one topic per page part. A new viewer first gets the last state of each topic and the history |
| `POST /ask` | one change as JSON (`Ask` in `session/asks.rs`). The answer says whether it was done, or carries the alarm question to confirm |
| `/api`, `/api/1/…` | Home Assistant's API, signed with its own key and sessions |

| Rule | How |
|---|---|
| Who may connect | Only loopback, private and link-local IPv4 addresses. The [API](home-assistant.md#who-is-near) has a narrower rule |
| Each switch | opens only its own routes. With the page off, its paths answer 404, whatever password is kept. With Home Assistant off, `/api…` answers 403 `switched-off` |
| Password | 16 characters from `/dev/urandom`. It is never sent: it is the key of an HMAC-SHA256 over session, count, method, path and body. The header is `Authorization: Coldplate <session>.<count>.<signature>`. The Home Assistant key is refused here, and the password on `/api…` |
| Replays | a session takes each count once, within the last 64. A wrong signature is answered after 300 ms. An unknown session is answered at once, and the page begins a new one |
| Signing in the page | `crypto.subtle` is missing on plain HTTP, so `page.js` carries its own SHA-256 |
| Firewall | `crates/coldplate-ui/src/firewall.rs`. The window asks firewalld, on the system bus, for the zone of the default route's interface and that zone's ports. "Open the Port" calls `addPort` for the kept and the running settings; polkit asks for the password. With ufw switched on it runs `pkexec ufw allow` |
| In the code | the address is `http://<address>:<port>/#<password>`. A browser sends no fragment, and the page takes it out of the address bar |
| What a change may be | an `Ask` becomes the `Request` the window would send, and takes the same path on the service's thread. Settings the four pages do not show are refused |
| Content | a `Content-Security-Policy` of `default-src 'self'`; nothing is framed, nothing loaded from elsewhere |

## Running without hardware

`coldplate --demo` replaces the device by a made-up OCTO
(`crates/coldplate-ui/src/demo.rs`). The service's own session code answers
it, so logs, the automation and profiles work as for real. Its fans follow
`crates/coldplate-ui/src/firmware.rs`, the device's control as measured.
That goes down to the 25 ms loop of the target temperature controller.

`coldplate --demo --import-page FILE` shows a page file over the current
page; add `--snapshot` for a picture. The protocol tests hold bytes
recorded from a real device.

## Telemetry

Only the main service starts the [telemetry](telemetry.md) thread.
It runs independently of sampling, settings and updates.

| Step | How |
|---|---|
| Choice | The service, window and CLI use `telemetry/off` beside `package.toml`. An earlier opt-out in the shared or private data folder takes precedence until explicitly cleared. An unreadable choice prevents collection. An explicit `COLDPLATE_FOLDER` uses only its own `state/telemetry/` |
| Schedule | `coldplate-ipc/src/telemetry.rs` checks at startup and every five minutes. It locks the directory and keeps the latest deadline in Unix seconds in `next-<computer mark>`, or `next` without a mark. The mark stays local |
| Delivery | Reserve six hours before collecting so a restart cannot cause a burst. Wait seven days after HTTP 204 or a format rejection (400, 413 or 415). A lost reply can lead to a second count |
| Report | `coldplate-engine/src/telemetry.rs` builds a separate record from known model names, system files and desktop properties. It checks the switch again before posting to the built-in HTTPS host, with a 15-second timeout and no redirects. The Flatpak uses `/run/host/os-release` and skips MATE's file in the runtime |
| Receiver | The [Worker](../tools/telemetry/worker.js) checks fields and values before counting each category separately in one D1 batch. [Setup and queries](telemetry-server.md) |

## Updates

`crates/coldplate-ui/src/update.rs` follows what T3 Code's updater does,
without Electron. Only the window takes part, and only when it runs from an
AppImage (`$APPIMAGE`, with the program inside `$APPDIR`) or the Flatpak.

| Step | How |
|---|---|
| Checking | a thread asks the GitHub releases API 15 seconds after the start and every four hours, or when asked from Settings. The newest release that is not a draft counts, beta or not. For the AppImage it must carry `Coldplate-x86_64.AppImage` and `SHA256SUMS` |
| States | off, idle, checking, up to date, available, downloading (in per cent), downloaded, restarting and failed (at the check, the download or the install, each with Try Again) |
| Showing | Settings → Updates shows the state with one button. The navigation shows a button while there is something to do; a note appears when a download is done |
| Downloading | only after a click. First `SHA256SUMS` and `SHA256SUMS.minisig`; without a valid signature the update is refused. Then the AppImage goes beside the old one and is compared with `SHA256SUMS` |
| Signing | `tools/sign-release.sh` signs `SHA256SUMS` with minisign. The public key, `packaging/release-key.pub`, is built into the program. The trusted comment must be `Coldplate <version>` of the release found, so an older signed `SHA256SUMS` cannot pass in a newer release. `SHA256SUMS` also lists the `.zsync` file and the Flatpak, though AppImageUpdate does not check the signature |
| Installing | only after the user confirms the restart: the download is renamed over the AppImage. A small `sh` waits for the window to exit and starts the new file, without the old mount's libraries in `LD_LIBRARY_PATH`. The new window finds the older service and asks it to quit, as at any start, and starts its own |
| Checking the swap | before it, `update-installed.json` notes the versions. If the next start is still the old version, Settings says the update did not take effect |
| The Flatpak | only reports a new version and opens its release page, and only as the bundle for GitHub releases. The repository's manifest sets `COLDPLATE_GITHUB_BUNDLE` while compiling, and `option_env!` keeps it in the program. A Flatpak compiled without it, as one from a software centre's repository, never looks on GitHub; Settings → Updates says its updates come through the software centre |
| Turning it off | `COLDPLATE_DISABLE_AUTO_UPDATE` |

The AppImage also carries update information for AppImageUpdate,
`gh-releases-zsync|sknowledge1|Coldplate|latest-all|Coldplate-x86_64.AppImage.zsync`.
`tools/build-appimage.sh` writes the `.zsync` file to go with each release.

## One installation at a time

`crates/coldplate-ipc/src/package.rs` decides whether an installation may
drive the device. The AppImage (`$APPIMAGE`, with the program inside
`$APPDIR`) finds an installed Flatpak by plain file checks:
`~/.local/share/flatpak/app/<id>/current/active` or
`/var/lib/flatpak/app/<id>/current/active`.

The Flatpak cannot see the host. So the AppImage, once it has found the
Flatpak, writes a record of itself (version, file, time) into the Flatpak's
own data folder. That is `~/.var/app/<id>/config/coldplate/package.toml`,
which the Flatpak reads without any permission. The Flatpak adds its own
record once the file exists. The file also holds the choice. It is written
whole and renamed into place.

| Other installation | Choice | This installation |
|---|---|---|
| not found | any | unchanged |
| found | none | the window asks first; a service started at login runs |
| found | this one | unchanged |
| found | the other | no service and no device; the window says so; `coldplatectl` refuses writes |

No file, a file that cannot be read, or a file that names only this
installation changes nothing.

The service looks at the file's modification time once a second. When the
file names the other installation, it stops as on SIGTERM. It tells the
device to keep what it wrote, finishes the exports and saves its state. The
window looks every two seconds and swaps to the notice.

**The locks.** Both are non-blocking exclusive `flock`s. Each file is the
same inode inside the sandbox.

| Lock | Taken | A second holder |
|---|---|---|
| The settings folder's, on `service.lock` (`Folders::hold`) | by a service once it has bound its socket, before it reads settings or state. It is held until the service has saved its state and ended | waits and reads nothing (`server::hold_back`). A window that subscribes is told "another Coldplate service is using the same settings", or the other installation by name. A `quit` request, a stop signal or a choice for the other installation ends the wait. Requests that came meanwhile are handled once it has the folder, and the event log says that it waited. A lock that cannot be taken for another reason is named on stderr, and the service goes on |
| The hidraw node's (`Octo::open_read_write`) | at every open for writing | gets `ResourceBusy` before anything is written. The error carries `HeldByColdplate`, so a service can tell another Coldplate from another program. It stands by (`Session::stand_by`): inputs, virtual sensors, output actions, global profiles, hotkeys and exports are held, as in maintenance mode. The event log says so once. The window names the other installation if one is known. The service takes over when it gets the device, and stops standing by when the reason changes (no OCTO, another error). `coldplatectl` refuses |

| Settings from another computer | How |
|---|---|
| The mark | `machine` in the settings folder holds a short hash of `/etc/machine-id`. A service writes it when it finds none (`Folders::mark_machine`) |
| Another mark | the service waits as for the folder's lock: it reads no settings and opens no device. It notifies once and tells a window why |
| The question | the window asks at its start, before it starts a service (`choice.rs`). "Use Them Here" writes this computer's mark, and the service goes on; the event log says so |
| A folder synced between two computers | asks at each start after the other one used it |
| Home Assistant | each mark has its own entry in `accounts.json`, off at first. The other computer's is left alone |

Claiming USB interface 0 for the bulk endpoint is exclusive too. Both go
when the OCTO starts again with new device nodes; for that moment only the
choice keeps a second service away.

## Where things are kept

`Coldplate` in the documents folder holds everything
(`crates/coldplate-ipc/src/folders.rs`). The documents folder is the one
`user-dirs.dirs` names, else `~/Documents`.

| What | Where in `Documents/Coldplate` |
|---|---|
| Service settings. Version 7 added `quadro_feeds`, 8 `led_sound`, 9 `led_screen`. Version 10 expands each sound source to four slots | `settings/engine.toml` |
| Automation (inputs, graphs, global profiles, hotkeys), with the settings version | `settings/automation.json` |
| E-mail and MQTT accounts, the web page's password, and Home Assistant's key and switches per computer's mark, readable by the user only | `settings/accounts.json` |
| An untouched copy of settings from a newer Coldplate | `settings/newer-settings/` |
| Overview pages, saved charts, the window's settings | `settings/pages.json`, `charts.json`, `ui.json` |
| The mark of the computer that last used the settings | `settings/machine` |
| Profiles, a folder per device serial number: a settings report, and a name file beside a named one | `profiles/` |
| The settings and names each device held at its first connection on each firmware, written once and never replaced; `coldplatectl restore` takes the settings file | `baselines/<serial>/firmware-<N>/feature-03.bin`, `feature-08.bin` |
| Settings a device held that differed from its profile, kept before any put-back, the newest 20 per device | `found/<serial>/<UTC time>-feature-03.bin` |
| Data logs, a folder of CSV per log | `logs/` |
| What `coldplatectl` read before a direct write, a folder per device, named by a short hash of its serial number, the newest 20 of each report, `<UTC time>-feature-<id>.bin` | `before-write/` |
| Event logs | `events/events-window.log`, `events.log`, `events-outputs.log` |
| Service state, including input values, the chosen global profile, pending alarms and restart questions, shutdown count and running boot ID | `state/state.json` |
| Damaged state kept before an explicit reset, up to three private copies | `state/state.json.damaged-1` through `-3` |
| The window's size and place | `state/window.json` |
| The lock a service holds from its start to its end | `state/service.lock` |
| A mark while an older set is being copied in, naming its settings folder and the computer; once the copy is whole, until what is left of it has gone, it says `copied` too | `taking` |
| An older set that found settings already there, whole | `kept/<UTC time>-<appimage, flatpak or source>/` |

| Outside that folder | Where |
|---|---|
| That the folder is in use, with its path and since when | `~/.config/coldplate/folder.toml` |
| A mark that the older set there was copied whole to `kept/` and what is left of it goes, holding that folder's path | `~/.config/coldplate/copied` |
| Sockets of the service and the window | `$XDG_RUNTIME_DIR/coldplate/engine.sock`, `window.sock` |
| A note of an update being installed, read once at the next start to tell whether it took effect | `~/.config/coldplate/update-installed.json` |
| An update being downloaded, beside the AppImage | `.Coldplate-x86_64.AppImage.download`, then `.new` |
| Which installation is chosen, and what the AppImage and the Flatpak last noted about themselves, for both | `~/.var/app/io.github.sknowledge1.Coldplate/config/coldplate/package.toml` |
| Screenshots, `coldplate_<version>_<date>_<time>.png` | `Coldplate` in the pictures folder from `user-dirs.dirs`, else `~/Pictures/Coldplate` |
| Everything of the first table, when `COLDPLATE_FOLDER` names a folder, as the test tools do | that folder |

| An older set (`taking.rs`) | How |
|---|---|
| Where it is | `~/.config/coldplate`, `~/.local/share/coldplate` and `~/.local/state/coldplate`, where versions before this folder kept their files |
| Who moves it | the service once it holds the folder's lock, or the window at its start when no service holds it, with the older folder's lock too. A start at login moves nothing: it reads its switches where the set is, and the service or window it starts moves the set. With the folder missing it starts the service alone. Only an installation that is alone or chosen moves its set |
| A service from before this folder still running, as after an update | holds no lock, so the window looks at the socket before it takes one (`taking::blocked`). A protocol number below 2 in the service's hello, or none, says it is from before (`FOLDER_SINCE`). On the same connection the window asks it to quit, and moves the set once the socket is silent. So the set holds what that service saved as it stopped. The window's client then finds no service and starts one |
| A service that knows the folder and holds neither lock | uses another folder, so the window moves the set beside it |
| Between that stop and the new service | no service runs; a fan that follows a computer value gets its fallback power meanwhile |
| That service still there after five seconds, or one that says no hello | a notice holds the window back. It starts no service, takes no lock and leaves the update note. It asks again every two seconds and starts again once nothing is in the way (`taking::in_the_way`). The notice names `kill` with the PID the socket gives (`SO_PEERCRED`), then `kill -KILL`; the Flatpak's names `flatpak kill`. A window nobody attends, as for a snapshot, asks for a minute, then ends with a message |
| A window that ends while such a service, asked to quit, has not gone | waits up to a minute out of sight. Its client starts the service once the socket is silent |
| A start at login or a starting service beside such a service | asks nobody. The service ends when another answers its socket, before it moves anything (`server::bind`). The older one goes on until a window starts |
| Until then | every program of that installation uses the older folders (`Folders::place`) |
| The AppImage and the Flatpak both there, none chosen | nothing is moved. The question says whose settings stay. After "Keep This …" the window starts again and moves its set |
| A window held back by a question or notice at its start | saves nothing: no `ui.json`, pages, charts, window size or event log line |
| `kept/` holding a set | Settings names the folder and has a button that opens it. Coldplate never empties it |
| The folder holds no settings yet | `taking` is written and flushed. Every file is copied with its time and mode, flushed and compared byte for byte. Then `taking` says `copied`, flushed. Only then the old files go, then `taking`. After that the caller writes `folder.toml`, and the event log says so. A folder that cannot be flushed does not stop the move |
| The folder holds settings | the old set goes to `kept/` the same way, and the folder's settings are used. Settings here are `engine.toml`, `automation.json`, `accounts.json`, `pages.json` or `charts.json`. `copied` in the older settings folder replaces `taking`; that folder is made first if it is gone. Baselines, `found` and `before-write` are also united with the folder's; of two baselines the older stays |
| A copy fails or is cut off | nothing is removed and `taking` stays. While it is there, the window and `coldplatectl` of either installation keep to their own older folders (`Folders::place`). A service with nothing to move stays on the folder, even beside the other installation's cut-off copy. Each start of the installation it names copies again. With that installation's older set gone, its start removes the mark. The event log and the window say so |
| `taking` saying `copied`, or `copied`, as after a crash or a file that cannot be removed | the copy is whole, so every program uses the folder. The next start of that installation removes what is left of the old set, then the mark, and copies nothing. If a file left there was written, moved in or otherwise changed after the mark was written, by a 0.3.1 after a trip back or by hand, all that is left is first copied to a new `kept/` folder, and the mark is written again. So a later start does not copy the same files twice. A removal that fails leaves the mark, and each start tries again. The event log names what cannot be removed; at the start that filled `kept/`, it names only that, not the `kept/` folder. The caller still writes `folder.toml` and uses the folder |
| The other installation's `taking` | a mark is this installation's only when it names its older settings folder by the same path text, and this computer. So a mark that came with a synced folder is the other's. An installation with nothing to move leaves the other's mark alone. While it says `copied`, this installation's set goes to `kept/`. With no settings in the folder the set is copied over that copy instead. A mark still copying is taken over: this set is copied, and the other set stays whole where it was. It goes to `kept/` at that installation's next move |
| `taking` holding only `appimage`, `flatpak` or `source`, from a development build before the mark named its set | that kind's next start copies its set again. If the folder holds settings and an item the set lacks, that build's removal had begun, and the set goes to `kept/`. With the older set gone the mark goes. The other kind's mark, or any other text in `taking`, counts as no mark when deciding. A copy replaces it; nothing else removes it. While it is there, `Folders::place` keeps the window and `coldplatectl` of an installation without its own `copied` on their older folders. `coldplatectl` still reads the pump marks of every folder |
| An export's path into an older `exports` folder that is gone, or whose set was copied whole | at each start the service reads it as the same file in `exports` of the folder in use (`Session::bring_exports`). It saves the settings and names the file in the event log. One notification says that programs reading the files need the new folder. So a set moved earlier, one from `kept/` and a copy put back follow too. The older folders of the AppImage and of the Flatpak both count. Shared memory, a path with `..` and every other path stay |
| `coldplated run --config` naming a settings file of the older folder | once the folder is in use, the service reads and saves the file of that name in its `settings/`, and says so on standard error. A file the move does not take, as `test.toml`, stays where it is |
| The folder is missing while `folder.toml` names it | the service waits as for the folder's lock and writes nothing; it notifies once. The window waits ten seconds, then says so, starts no service and saves nothing. `coldplatectl` refuses a write that needs the pump marks |

| Saving service settings (`settings.rs`) | What holds |
|---|---|
| A save or a move | Locks the settings directory exclusively. Readers such as the CLI checking pump marks take a shared lock. The service starts in the system language until it can read the settings. |
| A change to automation, the engine file or accounts | The service checks the whole set. It syncs changed files and private copies of their originals in `.coldplate-stage`. It renames that to `.coldplate-pending` and syncs the folder before replacing files, automation first. |
| Commit | Sync the destination, rename the pending directory back to the staging name and sync the parent. Cleanup can wait. A refresh of `newer-settings` has its own commit. |
| An error or a stop before commit | Restore the previous bytes and permissions or remove a file that was absent. Only the exclusive lock holder may do this. A pending directory bars reads until recovery, including before a folder move. |

The version in `automation.json` covers all three files. While it is
newer than this build knows, a save first refreshes `newer-settings`, or
fails. The window does the same for `pages.json` (`config.rs`).

| Settings a newer Coldplate left | How |
|---|---|
| The question which installation to keep or to switch to | says that this version keeps only what it knows, and where the newer ones stay |
| A build that knows the version in `newer-settings`, while the files in use have an older one | its window offers once to bring them back (`Config::offers_back`). Its client starts the service meanwhile, with the files in use |
| "Bring Them Back" | writes `settings/bring-back` and starts the window again. Under the folder's lock the files in use go to `kept/<UTC time>-older/`, the newer ones take their place, each compared, and `newer-settings` goes (`taking::bring_back`). A running service is asked to stop first. A service that starts with the mark there does the same |
| "Keep the Current Ones" | moves `newer-settings` to `kept/<UTC time>-newer/` |

`ui.json` counts up to five days the window ran (`star-days`,
`star-day`). It sets `star-asked` just before the star note shows, or at a
click on Open Project Page. A save of `ui.json` first merges these keys
from the file, so no second process writes back older values. It writes a
temporary file and renames it.

| The Flatpak | How |
|---|---|
| With `--filesystem=xdg-documents/Coldplate:create`, as its manifest asks | It uses the folder. `/.flatpak-info` says whether it may; nothing is written to find out (`sandbox.rs`). Flatpak mounts nothing for `xdg-documents` unless `user-dirs.dirs` names the documents folder, so without that name the folder counts as out of reach |
| Its older set | `~/.var/app/io.github.sknowledge1.Coldplate/config/coldplate` for the settings and `data/coldplate` beside it for the rest. It is moved like any older set, and `folder.toml` is written there |
| Without the permission | It keeps those folders. There the data logs are in `log`, and the event logs, state and lock lie beside the subfolders. Settings names the command that allows it |
| The permission taken away after it used the folder | As a missing folder: the service waits, and the window names the command |
| Sockets | `$XDG_RUNTIME_DIR/app/io.github.sknowledge1.Coldplate/`, the folder a Flatpak application's instances share |
| Screenshots | `screenshots` in the folder it uses, until a folder is chosen in Settings through the file chooser portal. That folder's document portal path is kept in `ui.json` as `screenshot-folder`. A picture that cannot be written there goes to `screenshots` |

## Screenshots

The camera in the title row saves the whole window, opaque, at its size in
pixels, without asking (`crates/coldplate-ui/src/screenshot.rs`). The name
holds the version and local time to the second, plus a number for a second
picture in the same second. The folder is made with the first picture.
After the picture is taken, a two-second notice at the top right says where
it went. A folder button then appears beside the camera.

Settings has buttons that open the settings, logs and screenshots folders
with `xdg-open`. In the Flatpak another chooses the screenshot folder. With
`--demo` screenshots go to a folder under the temporary folder and no
folder is opened.
