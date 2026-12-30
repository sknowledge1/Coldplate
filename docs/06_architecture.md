# How Coldplate is put together

The window `coldplate`, web page and Home Assistant reach devices through
the service `coldplated`. `coldplatectl` can also read directly and write
where no service is needed.

## Which part does what

| Folder in `crates/` | What it holds |
|---|---|
| `coldplate-proto` | Each device's reports as bytes, checksums and write limits. `definitions/` feeds `src/generated/` through `tools/regenerate.py`. |
| `coldplate-device` | USB: hidraw, usbfs, locks, spacing and every raw write |
| `coldplate-ipc` | Shared by service and clients: messages, value IDs, automation blocks, edit checks, folders, settings files |
| `coldplate-engine` | The service |
| `coldplate-ui` | The window: pages in `ui/`, behaviour in `src/controller/`, made-up devices in `src/demo/` |
| `coldplate-view-parts`, `coldplate-views` | Compile one generated window in two parts for full debug builds. Preview and release builds stay together. |
| `coldplate-i18n` | Looks up the texts in `lang/` |
| `coldplatectl` | The command line |

| To change | Start in |
|---|---|
| A device's bytes or write limits | `coldplate-proto/src/<device>` and its page in [`devices/`](devices) |
| Whether an edit is allowed or asks first | `coldplate-ipc/src/<device>.rs`, `pumps.rs`; aquaero 4: `coldplate-engine/src/aquaero4/names.rs` |
| An OCTO edit, save, profile or export | `coldplate-engine/src/session/` |
| Another device's reads or changes | `coldplate-engine/src/<device>.rs`, `reviews.rs`, `usb_readings.rs` |
| Restart and alarm recovery | `coldplate-engine/src/guard.rs`, `session/recovery.rs`, `session/alarms.rs` |
| An automation block | `coldplate-ipc/src/graph/kind.rs` (block), `graph/runner.rs` (calculation), `coldplate-ui/src/controller/play.rs` (settings), `src/pages/sensor_import.rs` (files of the Windows software) |
| Rules and actions | `coldplate-engine/src/play.rs`, `effects.rs` |
| Logs | `coldplate-engine/src/datalog.rs`, `logwrite.rs`, `logread.rs` |
| Web page, Home Assistant | `coldplate-engine/src/web.rs`, `web/devices/`, `web/page.js`; `web/api.rs` |
| Tray, hotkeys, screen, sound | `coldplate-engine/src/tray.rs`, `hotkeys.rs`, `capture.rs`, `audio.rs` |
| Updates, telemetry, collector download | `coldplate-engine/src/update/`, `telemetry.rs`, `collector.rs` |
| Folders, settings files, package choice | `coldplate-ipc/src/folders.rs`, `settings.rs`, `package.rs` |

## The service owns the device

- Each OCTO has its own thread and queue. An edit finishes its read-back
  before the next starts. Sleep and stop come next. Other controllers have
  their own workers and queues.
- A disconnect, a new selection or a successful open cancels edits received
  earlier from anywhere, even if serial and reports match.
- Before claiming an OCTO, check the serial on HID interface 1, listen
  read-only for a full running status, then check again on the writable handle.
- Suspend edits and saves at once on an invalid status. Stop sending after
  2.5 s of silence.
- Changing the OCTO in use saves the choice, sends neutral overrides and
  reports whether they arrived. An unconfirmed reset still switches. A pending
  or held save refuses the change. `--octo` is never replaced.
- Additional OCTOs keep a full folder each under `octos/SERIAL/`. Its
  `enabled` file starts them again.

## Reports travel whole

Each JSON message is one line on a Unix socket, reports in hexadecimal. A setting uses its `coldplatectl get` name and raw integer.

- Check `hello` against the operation's `*_SINCE` constant in
  [the messages](../crates/coldplate-ipc/src/lib.rs) before offering it.
- Every request except `subscribe` gets one `done` or `failed`. An accepted
  background read can deliver later. A lost reply leaves a change unconfirmed.
- Match client, serial, connection and query before using a reply.
- `open-octo` must be the first message on a new socket (protocol 60). Wait
  for `done` before subscribing.
- Each open and disconnect changes the connection number. A socket keeps its
  first live OCTO. To accept another, send `use-octo` with the `connection`
  from the `device` event and the exact serial, or a null serial while offline
  (protocol 48).
- A request over 4 MiB closes the socket. Clients disconnect on events over
  64 MiB.

## Writes to the device

| Operation | Interval or retry |
|---|---|
| Feature reads, writes, saves | At least 200 ms apart. Read back after 200 ms, or 500 ms on QUADRO and high flow NEXT. |
| Refused read | Once more for EPIPE, EIO or EAGAIN after 200 ms, or 1 s on QUADRO |
| Refused feature write | The same report once more for EPIPE or EAGAIN after that pause. Never after a timeout, for an output write or an aquaero edit. |

The delays follow [other projects](../CREDITS.md#facts-taken-without-code).

**Between programs.** The device file's modification time in devtmpfs is the
shared clock. Each control report stamps it before and after, under one of
four gates (open file description locks with random lengths). A live holder
locks its end stamp. Wait until 210 ms after a marked stamp. For an unmarked
stamp under 6.2 s old, wait 210 ms from acquiring the gate. Skip holders
stuck for 6 s. If no gate opens within 7 s or the clock fails, send nothing.
Without write access, `/proc` or permission to stamp, a handle warns once and
keeps 200 ms on its own. Other programs cannot see those requests.

**After doubt.** A changed start count or unexpected checksum pauses periodic
reads. Refuse edits, saves, switches and software sensor packets until both
reports, settings and names, are known. After about 15 s without a value the
device uses its fallback. Overrides persist: keep them, except that a missing
linked input returns its offset to zero or its scale to one. The third refresh
failure in a row loses the device.

In the service and `coldplatectl`, Clippy refuses each write listed in
`clippy.toml` outside places marked `#[expect]`. A new write function needs an
entry there. Raw writes are private to `coldplate-device`.

### Who may write when

Kernel locks on the device file. A crash frees them, conflicts fail at once.

| Lock | Holder | Effect |
|---|---|---|
| Write lock (`flock`) | Each writing handle, for its whole change. Also a `coldplatectl` status request to an aquastream XT, high flow USB or poweradjust 3. | A second writer is refused. |
| Shared reservation (open file description lock, byte 0) | The service's readers, feeds and write jobs | A direct write is refused. |
| Exclusive reservation, same byte | A direct `coldplatectl` write, from before it reads pump marks to its last check | The service neither reads, feeds nor writes that device. It retries every 5 s. |

The OCTO listener, direct reads, feature status workers and old versions take
no reservation. A hanging direct write keeps its own: that device then has no
software sensor feed. A direct write refuses a device file outside devtmpfs,
such as a container's own `/dev`.

### OCTO edits, profiles and backups

- **Pumps.** Marks in `engine.toml` follow serial and output. An unmarked name
  with “pump” counts as one. A rename that would end this marks it
  first or is refused. Protection extends to the fan a pump follows.
- **Answers.** The service checks each answer a client sends against the
  device, both reports, names, marks and current risks. The questions are in
  [`asks.rs`](../crates/coldplate-engine/src/session/asks.rs). An immediate
  signal output risk always needs its own answer. An override that could slow a pump
  is refused without `confirmed`. Imports, restores and
  profile loads have own checks.
- **Imports.** Refuse wrong formats, missing data and bad checksums. Another
  serial or firmware only warns. Count a curve
  without minimum hold as zero at startup. Write settings, then names once,
  keeping slot 25 and unknown bytes. Read back each write.
- **Copies.** Before each write the service copies the old report to
  `before-write/`, 20 per report and group. A failed copy blocks a requested
  write. Automatic writes and global profiles go ahead and log it.
- **Records.** A synced record precedes each write. A later start uses it to
  recover or to ask, even if the save arrived.
- **Saves** follow 3.8 s after the last settings edit, sooner on sleep or stop.
  Read both reports first and save only if both match the write. If a report
  differs or a transfer is uncertain, hold the save for **Retry Save** and
  refuse unrelated edits. A restart of the OCTO drops saves pending from
  before it. Only settings have a status checksum, and it can lag.
- **Profiles.** Only saving and copying fans change one. Selecting the active
  writes nothing, repeats a withdrawn question. A switch keeps unsaved
  settings in `octo-<serial>.replaced` for **Undo**.
- **Last settings.** `octo-<serial>.last` holds the report after each accepted
  write. A restart question freezes it. It needs `last_kept` in the state, which
  older versions drop. An answer fits only the serial, settings and names read.

### Other controllers

A review belongs to one client and one fresh report. Check identity and that
report under the device lock. Keep the original bytes. Verify before saving.
Never replay a write on reconnect. Offer undo only if firmware and the whole
report match and the change reverses exactly. A synced
`.pending` pair precedes the write, verification promotes it. After a write a
save goes on without its window. LEAKSHIELD is only fed: nothing persists.
Each [device page](devices) has its own rules.

## The device is watched for restarts

[The guard](../crates/coldplate-engine/src/guard.rs) tracks starts, uptime and
checksums per serial. A restart or unexpected settings need two consistent
reports. Then read settings and names together, resend overrides and software
values, and compare with the last settings, else the active profile. Copy
them to `found/` first if they differ. Ask, restore or do nothing as set. Always
ask after three restores in ten minutes, before lowering a pump, or if the
profile may be old. A service restart keeps the question.

### Alarm and state recovery

**Forget** switches one alarm off for a moment. First record serial, alarm and
expected settings. Hold saves, and check again when it
clears, after five seconds, before another write, on sleep, stop and
reconnect. Record each attempt to re-enable before it. Never repeat an
uncertain attempt unasked. Edits, profiles, saves and switching OCTOs wait
until two matching reads show the alarm on or the user decides.

Only a missing state file means first start. Damage or lost access holds
writes, saves and profile loads until the user decides. A reset keeps the
damaged bytes.

## What the computer measures

Linux and direct USB readings stay separate.
[Value IDs](../crates/coldplate-ipc/src/values.rs) bind pages, logs, exports and
automation to them. Prefer a unique device identity: a name cannot identify a
chip. Drive monitoring can keep disks awake. The kernel driver reads
temperatures below 0 °C unsigned, so 650.36 °C is −5 °C
([issue 116](https://github.com/aleksamagicka/aquacomputer_d5next-hwmon/issues/116)).
Coldplate corrects it.

`host/aquaero-usb/<id>/` follows one aquaero serial. `host/aquaero/` and edits
follow the chosen unit. Never remap history between units.

OCTO feeds scale and offset a value, move it 1e-6 of a sent unit away from
zero and [cut toward zero](devices/octo-protocol.md#software-sensors-selector-0x04).
Held readings keep the unit reported with them.

## Automation is graphs of blocks

[The runner](../crates/coldplate-engine/src/play.rs) evaluates once per second
in wiring order. Cycles use the preceding sample. `done` on a `run-action`
means accepted: the action can still fail later. Log and export queues hold 256
jobs or 8 MiB. Overflow and a crash lose queued work, sampling goes on. In CSV,
empty means unavailable and `-` deleted.

A hotkey gets a fresh random portal ID when its keys change, so an old shortcut
cannot run a new action. No hotkey may gain, move or copy a direct device
profile action. Screen sharing starts only by hand. A missing audio source must
never select the microphone.

## The window shows changes before they are confirmed

A refusal restores the confirmed value and shows the reason. A new OCTO
connection discards edits and rebuilds editors, so a focused field cannot
submit an old draft. Requests for an old socket stay off the new one.

- `SMALLEST_WINDOW` and `PREFERRED_IN_APP_SLINT` copy sizes in `ui/app.slint`.
  Change both together.
- Slint keeps the logical size on a scale change, so zoom resends the size. It draws a
  stroked path in a box shrunk by the stroke width, which `PlotPath` undoes. An arc cannot
  close on itself, so `RingElement` stops at 359.9°.
- KWin on Wayland learns a size only once drawn. So a window larger than the
  screen is fitted first and maximised 300 ms later.
- `coldplate --demo` runs the real session on a
  [firmware model](../crates/coldplate-ui/src/firmware.rs). `--demo-config`
  starts from a settings file without its exports.
- All pages share one root window and its globals. Several roots would each
  have their own state. Shared controls (`controller-*.slint`,
  `workflow-*.slint`) return edits to the page, which holds the device's
  warnings and requests.

### Device collector

The [collector](https://github.com/sknowledge1/Coldplate_collector) is its own
program. It shares the 200 ms spacing. Its tests claim the device, so neither
the service nor the kernel driver sees it.

Coldplate downloads it only on request: the newest full release, never older
than the copy on disk. [The release key](../packaging/release-key.pub) must
have signed the checksums, with a comment naming the collector and version. The
checksum is checked again before every start. Old files stay until `--status`
reports no unfinished test and no collector runs from them.

Login starts from 0.9.0 and earlier call `coldplate --collect` or
`coldplatectl collect` with `COLDPLATE_COLLECT_RESTORE` to put settings back.
Both must keep working. `COLDPLATE_COLLECTOR=/path` opens that program without
download or check.

## Network access

The web page and the [Home Assistant API](04_home-assistant.md) share a port and
32 connections, but have separate keys and sessions. Neither encrypts. To find its
LAN address, the service connects a UDP socket towards 192.0.2.1, which sends nothing. The web
password stays in the URL fragment. Requests carry HMAC-SHA256 over session,
count, method, path and body. A count within the last 64 is accepted once.
Page changes pass the same service checks as the window's. Each question has a
token, and a change is written only when every token comes back. **Undo** and
the **Quieter** and **Cooler** offset live in memory only.

Only the service sends [telemetry](05_telemetry.md). An unreadable choice
prevents collection.

**Updates.** A replaced service switches once no client is connected and
nothing only it remembers is active. The old AppImage stays as
`.<name>.previous`. The new one first runs its service as a child, which must
answer within 8 s, stay connected for 5 s and answer again. Otherwise the old
AppImage and settings return and `.<name>.refused` blocks that version. The
Flatpak's supervisor starts the old service again and notes the version in
`update-refused`. Global profile, rule timers and inputs pass over in
`state.json` within the same boot, without running actions and without the
start delay, because feeds expire after 15 s.

## Where things are kept

`Coldplate` under Documents, or `COLDPLATE_FOLDER`. Missing access to an
established folder blocks startup.

| Location | Contents |
|---|---|
| `settings/` | `engine.toml`, `automation.json`, private `accounts.json`, pages, charts, machine mark |
| `state/` | Lock, `crash.txt`, `state.json` (inputs, profile, recovery questions, shutdown guards), `telemetry/` |
| `profiles/`, `baselines/` | Per-device profiles, first reports per firmware |
| `found/`, `before-write/` | Unexpected settings; copies before writes and undo records |
| `octos/` | One full folder per additional OCTO |
| `logs/`, `events/`, `exports/` | Review before sharing. The service log can hold the last three serial digits. |
| `kept/`, `settings/newer-settings/` | Displaced settings; copies from newer versions |

`~/.var/app/io.github.sknowledge1.Coldplate/config/coldplate/` holds
`package.toml` (which installation runs) and `telemetry/off`, because both must
work without access to Documents.

- The AppImage and native service run as the transient user unit
  `coldplated-app`. `KillMode=process` leaves windows and started programs
  alone. A safe-mode start gets no automatic restart. A service that hands over
  to the other installation sends READY=1 before it exits, or systemd would
  restart it.
- The Flatpak supervises its own service, because a host unit's stop and
  watchdog cannot reach into its scope.
- [Settings](../crates/coldplate-ipc/src/settings.rs) are staged and synced in
  `.coldplate-stage`, then renamed to `.coldplate-pending`. Pending recovery
  blocks readers. `automation.json` holds the settings version and is replaced
  first. Migration verifies a full copy before removing sources.
